//! Bringing back what was chosen from a backup, and the two things that
//! are left to do afterwards: picking device folders, and cloning
//! repositories.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use ferry_backup::{Secret, Setup};
use ferry_db::{
    AccountId, AccountState, ConnectionId, EntryKind, FirstIds, IdsWanted, LocationId,
    LocationSpec, RestoredAccount, RestoredExclusion, RestoredFavourite, RestoredLocation,
    RestoredSetup, RestoredSync, ShareAccess, ShareId, ShareKind, ShareSpec, Through, VaultId,
    VaultSpec, unpicked_root,
};
use ferry_engine::{Overlap, overlap_of_paths};
use serde::{Deserialize, Serialize};

use super::look::{CLIENT_IDS, Found, Look, account_spec, is_own_client};
use super::{
    BackupAsked, BackupItem, BackupItemKind, BackupRestored, BackupStanding, RestoredRepository,
};
use crate::convert::{joined, now_ms};
use crate::core::Shared;
use crate::drive::client_secret_name;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::git::{RepoCloneRequest, RepoCloneRun, RepoSignIn};
use crate::locations::{LocationRecord, check_device_folder};
use crate::registry::{account_secret, connection_secret, vault_secret};

/// The secrets that were being stored for a restore, in the database's own
/// values: what an attempt that was cut off left behind.
const NOTED: &str = "backup.secrets";
/// How long another process may take for its restore before its secrets
/// count as left behind.
const LEFT_BEHIND_MS: i64 = 10 * 60 * 1000;
/// The repositories that were not cloned yet, in the database's own values.
const REPOSITORIES: &str = "backup.repositories";

/// One restore that was begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    at_ms: i64,
    names: Vec<String>,
}

/// A repository that was not cloned yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Waiting {
    id: String,
    pub(super) name: String,
    pub(super) address: String,
    pub(super) branch: String,
    pub(super) account_id: Option<i64>,
    pub(super) user_name: Option<String>,
    /// It signs in with a token of its own.
    pub(super) own_token: bool,
    /// Which came with it.
    has_token: bool,
    pub(super) pinned_certificate: Option<String>,
}

impl Waiting {
    /// The secret-store name of its token, when there is one.
    pub(super) fn secret_name(&self) -> Option<String> {
        self.has_token
            .then(|| format!("backup.repository.{}.token", self.id))
    }
}

/// The secret-store name of a web share's password or link.
fn share_secret(id: i64) -> String {
    format!("share.{id}.secret")
}

fn unknown_repository() -> FerryError {
    FerryError::new(ErrorKind::NotFound, "backup.repository.unknown")
        .with_message("there is no such repository to clone")
}

fn lost(what: &str) -> FerryError {
    FerryError::internal("backup.restore", format!("{what} has no number"))
}

/// The numbers the chosen items get, by their numbers in the file.
#[derive(Debug, Default)]
struct Numbers {
    accounts: BTreeMap<u32, i64>,
    connections: BTreeMap<u32, i64>,
    locations: BTreeMap<u32, i64>,
    vaults: BTreeMap<u32, i64>,
    /// By place in the list.
    shares: BTreeMap<usize, i64>,
}

/// Gives each its number, in order.
fn numbered<K: Ord>(keys: impl IntoIterator<Item = K>, first: i64) -> BTreeMap<K, i64> {
    keys.into_iter().zip(first..).collect()
}

/// What is to be added: numbers of the file.
#[derive(Debug, Default)]
struct Chosen {
    accounts: BTreeSet<u32>,
    connections: BTreeSet<u32>,
    /// Those that go with something else too: the inside of a vault, the
    /// folder that is a side of a sync.
    locations: BTreeSet<u32>,
    vaults: BTreeSet<u32>,
    syncs: BTreeSet<u32>,
    favorites: BTreeSet<usize>,
    shares: BTreeSet<usize>,
    repositories: BTreeSet<usize>,
    clients: Vec<String>,
    settings: Vec<String>,
}

fn part<T: std::str::FromStr>(key: &str) -> Result<T, FerryError> {
    key.split_once(':')
        .and_then(|(_, rest)| rest.parse().ok())
        .ok_or_else(|| FerryError::internal("backup.item.key", key))
}

/// The chosen items and all they need, without those that are here.
fn with_needs<'a>(
    look: &'a Look,
    keys: &BTreeSet<String>,
) -> Result<BTreeMap<&'a str, &'a BackupItem>, FerryError> {
    let items: BTreeMap<&str, &BackupItem> = look
        .items
        .iter()
        .map(|item| (item.key.as_str(), item))
        .collect();
    let mut chosen = BTreeMap::new();
    let mut open: Vec<&str> = keys.iter().map(String::as_str).collect();
    while let Some(key) = open.pop() {
        let Some((key, item)) = items.get_key_value(key) else {
            return Err(FerryError::new(ErrorKind::NotFound, "backup.item.unknown")
                .with_message(format!("the backup has no item {key}")));
        };
        match &item.standing {
            BackupStanding::Unusable { code } => {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "backup.item.unusable")
                        .with_retryable(false)
                        .with_message(format!("{key} cannot be brought back: {code}")),
                );
            }
            BackupStanding::Here => {}
            BackupStanding::New | BackupStanding::Different => {
                if chosen.insert(*key, *item).is_none() {
                    open.extend(item.needs.iter().map(String::as_str));
                }
            }
        }
    }
    Ok(chosen)
}

fn choose(
    setup: &Setup,
    look: &Look,
    items: &BTreeMap<&str, &BackupItem>,
) -> Result<Chosen, FerryError> {
    let mut chosen = Chosen::default();
    for (key, item) in items {
        match item.kind {
            BackupItemKind::Account => {
                chosen.accounts.insert(part(key)?);
            }
            BackupItemKind::Connection => {
                chosen.connections.insert(part(key)?);
            }
            BackupItemKind::Location => {
                chosen.locations.insert(part(key)?);
            }
            BackupItemKind::Vault => {
                chosen.vaults.insert(part(key)?);
            }
            BackupItemKind::Sync => {
                chosen.syncs.insert(part(key)?);
            }
            BackupItemKind::Favorite => {
                chosen.favorites.insert(part(key)?);
            }
            BackupItemKind::Share => {
                chosen.shares.insert(part(key)?);
            }
            BackupItemKind::Repository => {
                chosen.repositories.insert(part(key)?);
            }
            BackupItemKind::GoogleClientId => chosen.clients.push(item.name.clone()),
            BackupItemKind::Setting => chosen.settings.push(item.name.clone()),
        }
    }
    // The places these use, when they are not in the list themselves.
    let mut used = BTreeSet::new();
    for sync in &setup.syncs {
        if chosen.syncs.contains(&sync.id) {
            used.insert(sync.hub);
            used.extend(sync.targets.iter().map(|target| target.location));
        }
    }
    used.extend(
        chosen
            .favorites
            .iter()
            .map(|at| setup.favorites[*at].location),
    );
    used.extend(chosen.shares.iter().map(|at| setup.shares[*at].location));
    let vaults = setup.vaults.iter();
    used.extend(
        vaults
            .filter(|vault| chosen.vaults.contains(&vault.id))
            .map(|vault| vault.location),
    );
    let insides = setup.locations.iter().filter(|location| {
        location.parent.is_none()
            && location
                .vault
                .is_some_and(|vault| chosen.vaults.contains(&vault))
    });
    used.extend(insides.map(|location| location.id));
    chosen.locations.extend(
        used.into_iter()
            .filter(|id| look.locations.get(id) == Some(&Found::New)),
    );
    Ok(chosen)
}

fn amount(count: usize) -> Result<u32, FerryError> {
    u32::try_from(count).map_err(|error| FerryError::internal("backup.count", error))
}

impl Numbers {
    fn wanted(chosen: &Chosen) -> Result<IdsWanted, FerryError> {
        Ok(IdsWanted {
            accounts: amount(chosen.accounts.len())?,
            connections: amount(chosen.connections.len())?,
            locations: amount(chosen.locations.len())?,
            vaults: amount(chosen.vaults.len())?,
            shares: amount(chosen.shares.len())?,
        })
    }

    fn new(chosen: &Chosen, first: FirstIds) -> Self {
        Self {
            accounts: numbered(chosen.accounts.iter().copied(), first.accounts.0),
            connections: numbered(chosen.connections.iter().copied(), first.connections.0),
            locations: numbered(chosen.locations.iter().copied(), first.locations.0),
            vaults: numbered(chosen.vaults.iter().copied(), first.vaults.0),
            shares: numbered(chosen.shares.iter().copied(), first.shares.0),
        }
    }
}

/// The number of something: a new one, or that of what is here already.
fn number_of(
    new: &BTreeMap<u32, i64>,
    found: &BTreeMap<u32, Found>,
    id: u32,
) -> Result<i64, FerryError> {
    match found.get(&id) {
        Some(Found::Here(known)) => Ok(*known),
        _ => new
            .get(&id)
            .copied()
            .ok_or_else(|| lost("something that is needed")),
    }
}

/// Builds what the database is given, and collects the secrets on the way.
struct Builder<'a> {
    setup: &'a Setup,
    look: &'a Look,
    chosen: &'a Chosen,
    numbers: &'a Numbers,
    /// The name each new item gets.
    names: BTreeMap<&'a str, &'a str>,
    /// What the secret store is to keep, by name.
    secrets: Vec<(String, &'a Secret)>,
    out: RestoredSetup,
}

impl<'a> Builder<'a> {
    fn name(&self, key: &str, own: &str) -> String {
        self.names
            .get(key)
            .copied()
            .unwrap_or(own)
            .trim()
            .to_owned()
    }

    /// Takes a secret for the store, and returns its name there.
    fn keep(&mut self, name: String, secret: Option<&'a Secret>) -> Option<String> {
        let secret = secret.filter(|secret| !secret.expose().is_empty())?;
        self.secrets.push((name.clone(), secret));
        Some(name)
    }

    fn location(&self, id: u32) -> Result<LocationId, FerryError> {
        number_of(&self.numbers.locations, &self.look.locations, id).map(LocationId)
    }

    fn accounts(&mut self) -> Result<(), FerryError> {
        let setup = self.setup;
        for account in &setup.accounts {
            let Some(id) = self.numbers.accounts.get(&account.id).copied() else {
                continue;
            };
            let mut spec = account_spec(account).ok_or_else(|| lost("an account"))?;
            spec.secret_ref = self.keep(account_secret(id), account.token.as_ref());
            if spec.secret_ref.is_some() {
                self.keep(client_secret_name(id), account.client.as_ref());
            }
            self.out.accounts.push(RestoredAccount {
                id: AccountId(id),
                state: if spec.secret_ref.is_some() {
                    AccountState::Ok
                } else {
                    AccountState::NeedsSignIn
                },
                spec,
                commit_email: account.commit_email.clone(),
            });
        }
        Ok(())
    }

    fn connections(&mut self) -> Result<(), FerryError> {
        let (setup, look) = (self.setup, self.look);
        for connection in &setup.connections {
            let Some(id) = self.numbers.connections.get(&connection.id).copied() else {
                continue;
            };
            let new = look
                .new_connections
                .get(&connection.id)
                .ok_or_else(|| lost("a connection"))?;
            let mut spec = new.spec.clone();
            spec.account_id = connection
                .account
                .map(|id| number_of(&self.numbers.accounts, &look.accounts, id))
                .transpose()?
                .map(AccountId);
            spec.secret_ref = self.keep(connection_secret(id), connection.secret.as_ref());
            self.out.connections.push((ConnectionId(id), spec));
        }
        Ok(())
    }

    /// The name a location gets, also when it is the one inside of a vault
    /// or a folder that is in another.
    fn location_name(&self, location: &ferry_backup::Location) -> String {
        match location.vault {
            Some(vault) => self.name(&format!("vault:{vault}"), &location.name),
            None => self.name(&format!("location:{}", location.id), &location.name),
        }
    }

    fn locations(&mut self) -> Result<(), FerryError> {
        let (setup, look) = (self.setup, self.look);
        let in_file: BTreeMap<u32, &ferry_backup::Location> =
            setup.locations.iter().map(|item| (item.id, item)).collect();
        for id in &look.order {
            let (Some(new), Some(location)) =
                (self.numbers.locations.get(id).copied(), in_file.get(id))
            else {
                continue;
            };
            let new = LocationId(new);
            let above = location.parent.and_then(|parent| in_file.get(&parent));
            let inner = location.parent_path.clone().unwrap_or_default();
            let name = above.map_or_else(
                || self.location_name(location),
                |above| format!("{}/{inner}", self.location_name(above)),
            );
            // The path on what it is on: that of its location, and its own.
            let top = above.unwrap_or(location);
            let path = [top.path.as_deref().unwrap_or_default(), &inner]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            let spec = match (location.connection, location.vault) {
                (Some(connection), _) => {
                    let connection =
                        number_of(&self.numbers.connections, &look.connections, connection)?;
                    LocationSpec::remote(name, ConnectionId(connection), path)
                }
                (_, Some(vault)) => {
                    let vault = number_of(&self.numbers.vaults, &look.vaults, vault)?;
                    let mut spec = LocationSpec::vault(name, VaultId(vault));
                    spec.root_path = path;
                    spec
                }
                _ => LocationSpec::device(name, String::new()),
            };
            let on_device = location.connection.is_none() && location.vault.is_none();
            let inside = location
                .parent
                .map(|parent| self.location(parent))
                .transpose()?
                .map(|parent| (parent, inner));
            self.out.locations.push(RestoredLocation {
                id: new,
                spec,
                inside,
                waits_for: on_device.then(|| {
                    let top = top.was.clone().unwrap_or_default();
                    match &location.parent_path {
                        Some(inner) => format!("{top}/{inner}"),
                        None => top,
                    }
                }),
                origin: location.origin.clone().filter(|_| on_device),
            });
        }
        Ok(())
    }

    /// Where each new device folder is until it is picked, and the folders
    /// of one that is here already.
    fn device_roots(&mut self, db: &ferry_db::Db) -> Result<(), FerryError> {
        let roots: BTreeMap<i64, String> = self
            .out
            .locations
            .iter()
            .filter(|location| location.waits_for.is_some() && location.inside.is_none())
            .map(|location| (location.id.0, unpicked_root(location.id)))
            .collect();
        for location in &mut self.out.locations {
            if location.waits_for.is_none() {
                continue;
            }
            let Some((parent, inner)) = &location.inside else {
                location.spec.root_path = unpicked_root(location.id);
                continue;
            };
            let above = if let Some(root) = roots.get(&parent.0) {
                root.clone()
            } else {
                let here = db.location(*parent)?;
                // It waits only if the folder it is in does.
                if here.waits_for.is_none() {
                    location.waits_for = None;
                }
                here.root_path.clone()
            };
            location.spec.root_path = Path::new(&above).join(inner).to_string_lossy().into_owned();
        }
        Ok(())
    }

    fn vaults(&mut self) -> Result<(), FerryError> {
        let setup = self.setup;
        for vault in &setup.vaults {
            let Some(id) = self.numbers.vaults.get(&vault.id).copied() else {
                continue;
            };
            let name = self.name(&format!("vault:{}", vault.id), &vault.name);
            let mut spec = VaultSpec::new(self.location(vault.location)?, name);
            spec.lock_after_secs = vault.lock_after_secs;
            // Kept only when there is one to keep. Without it the person
            // types it, and may have it kept then.
            let password = vault.password.as_ref().filter(|_| vault.keep_password);
            spec.secret_ref = self.keep(vault_secret(id), password);
            spec.keep_password = spec.secret_ref.is_some();
            spec.unattended = spec.keep_password && vault.unattended;
            self.out.vaults.push((VaultId(id), spec));
        }
        Ok(())
    }

    fn syncs(&mut self) -> Result<(), FerryError> {
        let (setup, look) = (self.setup, self.look);
        for sync in &setup.syncs {
            if !self.chosen.syncs.contains(&sync.id) {
                continue;
            }
            let mut spec = look
                .new_syncs
                .get(&sync.id)
                .cloned()
                .ok_or_else(|| lost("a sync"))?;
            spec.hub_location_id = self.location(sync.hub)?;
            let targets = sync
                .targets
                .iter()
                .map(|target| Ok((self.location(target.location)?, target.enabled)))
                .collect::<Result<_, FerryError>>()?;
            let exclusions = sync
                .exclusions
                .iter()
                .map(|exclusion| {
                    Ok(RestoredExclusion {
                        target: exclusion
                            .target
                            .map(|target| self.location(target))
                            .transpose()?,
                        path: exclusion.path.clone(),
                        kind: EntryKind::parse(&exclusion.kind)
                            .ok_or_else(|| lost("an exclusion"))?,
                    })
                })
                .collect::<Result<_, FerryError>>()?;
            self.out.syncs.push(RestoredSync {
                spec,
                targets,
                exclusions,
            });
        }
        Ok(())
    }

    fn favorites_and_shares(&mut self) -> Result<(), FerryError> {
        let setup = self.setup;
        for at in &self.chosen.favorites {
            let favorite = &setup.favorites[*at];
            self.out.favourites.push(RestoredFavourite {
                location_id: self.location(favorite.location)?,
                path: favorite.path.clone(),
                kind: EntryKind::parse(&favorite.kind).ok_or_else(|| lost("a favorite"))?,
                name: favorite.name.clone(),
            });
        }
        for (at, id) in &self.numbers.shares {
            let share = &setup.shares[*at];
            let name = self.name(&format!("share:{at}"), &share.name);
            let mut spec = ShareSpec::new(self.location(share.location)?, &*share.path, name);
            spec.is_file = share.is_file;
            spec.kind = ShareKind::parse(&share.kind).ok_or_else(|| lost("a share"))?;
            spec.access = ShareAccess::parse(&share.access).ok_or_else(|| lost("a share"))?;
            spec.allow_upload = share.allow_upload;
            spec.webdav = share.webdav;
            spec.hidden_files = share.hidden_files;
            spec.is_home = share.is_home;
            spec.expires_at = share.expires_at_ms;
            spec.secret_ref = self.keep(share_secret(*id), share.secret.as_ref());
            self.out.shares.push((ShareId(*id), spec));
        }
        Ok(())
    }

    /// Those to be cloned later, for the list.
    fn repositories(&mut self) -> Result<Vec<Waiting>, FerryError> {
        let (setup, look) = (self.setup, self.look);
        let mut waiting: Vec<Waiting> = Vec::new();
        for at in &self.chosen.repositories {
            let repository = &setup.repositories[*at];
            let address = ferry_git::Address::parse(&repository.address)?
                .address
                .as_str()
                .to_owned();
            if waiting.iter().any(|other| other.address == address) {
                continue;
            }
            let mut mark = [0_u8; 8];
            getrandom::fill(&mut mark)
                .map_err(|error| FerryError::internal("backup.random", error))?;
            let mut new = Waiting {
                id: format!("{:016x}", u64::from_ne_bytes(mark)),
                name: repository.name.clone(),
                address,
                branch: repository.branch.clone(),
                account_id: repository
                    .account
                    .map(|id| number_of(&self.numbers.accounts, &look.accounts, id))
                    .transpose()?,
                user_name: repository.user_name.clone(),
                own_token: repository.own_token,
                has_token: repository.token.is_some(),
                pinned_certificate: repository.pinned_certificate.clone(),
            };
            if let Some(name) = new.secret_name() {
                new.has_token = self.keep(name, repository.token.as_ref()).is_some();
            }
            waiting.push(new);
        }
        Ok(waiting)
    }

    fn settings(&mut self) {
        for key in &self.chosen.settings {
            if let Some(value) = self.setup.settings.get(key) {
                let new = |id| self.numbers.locations.get(&id).copied();
                let value = self.look.setting(key, value, new);
                self.out.settings.insert(key.clone(), value);
            }
        }
    }
}

/// What is asked for once these are here.
fn asks(items: &BTreeMap<&str, &BackupItem>) -> Vec<BackupAsked> {
    items
        .values()
        .filter_map(|item| {
            Some(BackupAsked {
                kind: item.asks?,
                name: item.new_name.clone().unwrap_or_else(|| item.name.clone()),
            })
        })
        .collect()
}

impl Shared {
    /// See [`BackupFile::restore`](super::BackupFile::restore).
    pub(super) async fn restore_backup(
        self: &Arc<Self>,
        setup: &Setup,
        keys: &BTreeSet<String>,
    ) -> Result<BackupRestored, FerryError> {
        // One at a time, and what is here is looked at again: it may have
        // changed since the person saw the list.
        let _one = self.backup.restoring.lock().await;
        self.clear_left_secrets().await;
        let look = self.look_at(setup)?;
        let items = with_needs(&look, keys)?;
        let chosen = choose(setup, &look, &items)?;
        let first = self.db.reserve_ids(Numbers::wanted(&chosen)?)?;
        let numbers = Numbers::new(&chosen, first);
        let mut builder = Builder {
            setup,
            look: &look,
            chosen: &chosen,
            numbers: &numbers,
            names: items
                .iter()
                .filter_map(|(key, item)| Some((*key, item.new_name.as_deref()?)))
                .collect(),
            secrets: Vec::new(),
            out: RestoredSetup::default(),
        };
        builder.accounts()?;
        builder.connections()?;
        builder.locations()?;
        builder.device_roots(&self.db)?;
        builder.vaults()?;
        builder.syncs()?;
        builder.favorites_and_shares()?;
        let repositories = builder.repositories()?;
        builder.settings();
        let Builder {
            secrets, mut out, ..
        } = builder;
        self.add_client_ids(setup, &chosen, &mut out)?;
        if !repositories.is_empty() {
            let mut all = self.noted_repositories()?;
            all.extend(repositories);
            out.meta.insert(REPOSITORIES.to_owned(), json(&all)?);
        }

        let note = Note {
            at_ms: now_ms(),
            names: secrets.iter().map(|(name, _)| name.clone()).collect(),
        };
        let others = self.notes()?;
        if !note.names.is_empty() {
            let with_it: Vec<&Note> = others.iter().chain([&note]).collect();
            self.db.set_meta(NOTED, &json(&with_it)?)?;
            // The note goes in the transaction that makes the secrets
            // somebody's.
            out.meta.insert(NOTED.to_owned(), json(&others)?);
        }
        let done = async {
            for (name, secret) in &secrets {
                let value = secret.expose().to_owned();
                self.services.secrets.set(name.clone(), value).await?;
            }
            Ok::<_, FerryError>(self.db.restore_setup(&out, now_ms())?)
        };
        if let Err(error) = done.await {
            self.remove_secrets(&note).await;
            return Err(error);
        }
        self.make_own_folders(&out).await;
        self.restored(&items, &chosen, &out)
    }

    /// Makes the folders in Ferry's own folder that the new syncs use.
    /// Those in a folder that is picked are made when it is. One that
    /// cannot be made is no failure: the sync says that it is not there.
    async fn make_own_folders(&self, out: &RestoredSetup) {
        let folders: Vec<std::path::PathBuf> = out
            .locations
            .iter()
            .filter(|location| location.waits_for.is_none())
            .filter_map(|location| {
                let (parent, _) = location.inside.as_ref()?;
                let above = self.db.location(*parent).ok()?;
                self.is_own_folder(&above)
                    .then(|| location.spec.root_path.clone().into())
            })
            .collect();
        if folders.is_empty() {
            return;
        }
        let _ = tokio::task::spawn_blocking(move || {
            for folder in folders {
                let _ = std::fs::create_dir_all(folder);
            }
        })
        .await;
    }

    fn add_client_ids(
        &self,
        setup: &Setup,
        chosen: &Chosen,
        out: &mut RestoredSetup,
    ) -> Result<(), FerryError> {
        if chosen.clients.is_empty() {
            return Ok(());
        }
        let mut others = self.client_ids()?;
        others.retain(|kind, _| !is_own_client(kind));
        for kind in &chosen.clients {
            let Some(id) = setup.google_client_ids.get(kind) else {
                continue;
            };
            if is_own_client(kind) {
                out.settings.insert(
                    ferry_db::keys::GOOGLE_CLIENT_ID.key().to_owned(),
                    id.trim().into(),
                );
            } else {
                others.insert(kind.clone(), id.clone());
            }
        }
        out.meta.insert(CLIENT_IDS.to_owned(), json(&others)?);
        Ok(())
    }

    /// Tells the app, and says what there is to do.
    fn restored(
        self: &Arc<Self>,
        items: &BTreeMap<&str, &BackupItem>,
        chosen: &Chosen,
        out: &RestoredSetup,
    ) -> Result<BackupRestored, FerryError> {
        for what in [
            Definition::Accounts,
            Definition::Connections,
            Definition::Locations,
            Definition::Vaults,
            Definition::Favourites,
            Definition::Repositories,
        ] {
            self.bus.emit(Event::DefinitionsChanged { what });
        }
        for key in out.settings.keys() {
            self.bus.emit(Event::SettingChanged { key: key.clone() });
        }
        self.follow_network();
        self.syncs_changed();
        let mut to_pick = Vec::new();
        for location in &out.locations {
            if location.waits_for.is_some() && location.inside.is_none() {
                to_pick.push(LocationRecord::from(&self.db.location(location.id)?));
            }
        }
        // By their sides: a sync gets its number in the database.
        let mut sync_ids = Vec::new();
        for sync in self.db.syncs()? {
            let hub = sync.hub_location_id;
            let sides =
                |new: &RestoredSync| new.spec.hub_location_id == hub && new.spec.name == sync.name;
            if !sync.enabled && out.syncs.iter().any(sides) {
                sync_ids.push(sync.id.0);
            }
        }
        crate::log::info(
            self,
            "backup",
            &format!(
                "brought back: {} accounts, {} connections, {} locations, {} vaults, {} syncs, \
                 {} favorites, {} shares, {} repositories, {} settings",
                out.accounts.len(),
                out.connections.len(),
                out.locations.len(),
                out.vaults.len(),
                out.syncs.len(),
                out.favourites.len(),
                out.shares.len(),
                chosen.repositories.len(),
                out.settings.len(),
            ),
        );
        Ok(BackupRestored {
            added: items.keys().map(|key| (*key).to_owned()).collect(),
            to_pick,
            asked_for: asks(items),
            sync_ids,
        })
    }

    // ------------------------------------------------- secrets left behind

    fn notes(&self) -> Result<Vec<Note>, FerryError> {
        let text = self.db.meta(NOTED)?.unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    /// Takes out of the store what a restore put in that came to nothing.
    /// What cannot be taken out now stays noted, for the next start.
    async fn remove_secrets(&self, note: &Note) {
        let mut left = Vec::new();
        for name in &note.names {
            if self.services.secrets.delete(name.clone()).await.is_err() {
                left.push(name.clone());
            }
        }
        let Ok(mut notes) = self.notes() else {
            return;
        };
        notes.retain(|other| other != note);
        if !left.is_empty() {
            crate::log::warn(
                self,
                "backup",
                &format!(
                    "{} secrets of a restore that failed are still there",
                    left.len()
                ),
            );
            notes.push(Note {
                at_ms: note.at_ms,
                names: left,
            });
        }
        if let Ok(text) = json(&notes) {
            let _ = self.db.set_meta(NOTED, &text);
        }
    }

    async fn clear_left_secrets(&self) {
        let now = now_ms();
        for note in self.notes().unwrap_or_default() {
            let age = now.saturating_sub(note.at_ms);
            // A time to come is a clock that was set back.
            if !(0..LEFT_BEHIND_MS).contains(&age) {
                self.remove_secrets(&note).await;
            }
        }
    }

    /// Clears away what a restore that was cut off left: for the start.
    pub(crate) async fn finish_restores(&self) {
        let _one = self.backup.restoring.lock().await;
        self.clear_left_secrets().await;
    }

    // ------------------------------------------------------ device folders

    pub(super) async fn pick_location_folder(
        &self,
        id: i64,
        path: String,
        bookmark: Option<Vec<u8>>,
        create_folder: bool,
    ) -> Result<LocationRecord, FerryError> {
        self.ensure_running()?;
        let existing = self.db.location(LocationId(id))?;
        if existing.waits_for.is_none() || existing.parent_location_id.is_some() {
            return Err(
                FerryError::new(ErrorKind::Conflict, "location.folder.picked")
                    .with_retryable(false)
                    .with_message("this folder does not wait to be picked"),
            );
        }
        let mut folders = Vec::new();
        for folder in self.db.sub_locations(existing.id)? {
            if let Some(at) = &folder.parent_path {
                let root = Path::new(&path).join(at).to_string_lossy().into_owned();
                folders.push((folder.id, root));
            }
        }
        self.refuse_nested_sides(existing.id, &path, &folders)?;
        let (root, inner) = (path.clone(), folders.clone());
        joined(
            tokio::task::spawn_blocking(move || {
                check_device_folder(&root, create_folder)?;
                if create_folder {
                    for (_, folder) in &inner {
                        check_device_folder(folder, true)?;
                    }
                }
                Ok(())
            })
            .await,
        )?;
        let mut spec = existing.spec.clone();
        spec.root_path = path;
        spec.bookmark = bookmark;
        let through = Through::Location(existing.id);
        let still = self.still_through(through).await?;
        let picked = self
            .lead_elsewhere(still, through, || {
                Ok(self
                    .db
                    .redirect_location(existing.id, &spec, &folders, now_ms())?)
            })
            .await?;
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
        self.syncs_changed();
        Ok(LocationRecord::from(&picked))
    }

    /// Refuses a folder that would make a sync have one folder inside the
    /// other: the check a new sync gets (SPEC §6.12), which one from a
    /// backup could not have before its folders were known.
    fn refuse_nested_sides(
        &self,
        id: LocationId,
        path: &str,
        folders: &[(LocationId, String)],
    ) -> Result<(), FerryError> {
        let root = |side: LocationId| -> Result<Option<String>, FerryError> {
            if side == id {
                return Ok(Some(path.to_owned()));
            }
            if let Some((_, root)) = folders.iter().find(|(folder, _)| *folder == side) {
                return Ok(Some(root.clone()));
            }
            let row = self.db.location(side)?;
            Ok((row.kind == ferry_db::LocationKind::Device).then(|| row.root_path.clone()))
        };
        for sync in self.db.syncs()? {
            let Some(hub) = root(sync.hub_location_id)? else {
                continue;
            };
            for pair in self.db.pairs(sync.id)? {
                let target = root(pair.target_location_id)?;
                if target.is_some_and(|target| overlap_of_paths(&hub, &target) != Overlap::Apart) {
                    return Err(FerryError::new(ErrorKind::Conflict, "sync.overlap")
                        .with_retryable(false)
                        .with_path(path)
                        .with_message(format!(
                            "the sync {} would have one of its folders inside the other",
                            sync.name
                        )));
                }
            }
        }
        Ok(())
    }

    // -------------------------------------------------------- repositories

    fn noted_repositories(&self) -> Result<Vec<Waiting>, FerryError> {
        let text = self.db.meta(REPOSITORIES)?.unwrap_or_default();
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    /// Those that are not here yet.
    pub(super) fn waiting_repositories(&self) -> Result<Vec<Waiting>, FerryError> {
        let here: BTreeSet<String> = self
            .db
            .repos()?
            .into_iter()
            .map(|repo| repo.remote_url.clone())
            .collect();
        let accounts: BTreeSet<i64> = self.db.accounts()?.iter().map(|row| row.id.0).collect();
        let mut waiting = self.noted_repositories()?;
        waiting.retain(|repository| !here.contains(&repository.address));
        for repository in &mut waiting {
            // The person may have removed the account since.
            repository.account_id = repository.account_id.filter(|id| accounts.contains(id));
        }
        Ok(waiting)
    }

    pub(super) async fn restored_repositories(
        &self,
    ) -> Result<Vec<RestoredRepository>, FerryError> {
        self.ensure_running()?;
        let waiting = self.waiting_repositories()?;
        for noted in self.noted_repositories()? {
            if !waiting.iter().any(|other| other.id == noted.id) {
                // Cloned in another way. Its token is of no more use.
                self.forget_restored_repository(&noted.id).await?;
            }
        }
        Ok(waiting
            .into_iter()
            .map(|repository| RestoredRepository {
                has_token: repository.has_token,
                id: repository.id,
                name: repository.name,
                address: repository.address,
                branch: repository.branch,
                account_id: repository.account_id,
                user_name: repository.user_name,
            })
            .collect())
    }

    pub(super) async fn forget_restored_repository(&self, id: &str) -> Result<(), FerryError> {
        let _one = self.backup.restoring.lock().await;
        let mut noted = self.noted_repositories()?;
        let Some(at) = noted.iter().position(|repository| repository.id == id) else {
            return Ok(());
        };
        let gone = noted.remove(at);
        if let Some(name) = gone.secret_name() {
            self.services.secrets.delete(name).await?;
        }
        self.db.set_meta(REPOSITORIES, &json(&noted)?)?;
        Ok(())
    }

    pub(super) fn start_restored_clone(
        self: &Arc<Self>,
        id: String,
        location_id: Option<i64>,
        parent_path: String,
    ) -> Result<Arc<RepoCloneRun>, FerryError> {
        let shared = Arc::clone(self);
        self.start_clone_of(
            async move {
                let repository = shared
                    .waiting_repositories()?
                    .into_iter()
                    .find(|repository| repository.id == id)
                    .ok_or_else(unknown_repository)?;
                let token = match repository.secret_name() {
                    Some(name) => shared.services.secrets.get(name).await?,
                    None => None,
                };
                let sign_in = match (token, repository.account_id) {
                    (Some(token), _) => RepoSignIn::Token {
                        user_name: repository.user_name.clone().unwrap_or_default(),
                        token,
                    },
                    (None, Some(account_id)) => RepoSignIn::Account { account_id },
                    (None, None) => RepoSignIn::None,
                };
                Ok(RepoCloneRequest {
                    url: repository.address,
                    sign_in,
                    name: Some(repository.name),
                    location_id,
                    parent_path,
                    branch: Some(repository.branch).filter(|branch| !branch.is_empty()),
                    depth: None,
                    pinned_certificate: repository.pinned_certificate,
                })
            },
            // What was checked out may have been a commit, or a branch that
            // is gone since. Better the usual one than nothing.
            true,
        )
    }
}

fn json<T: Serialize>(value: &T) -> Result<String, FerryError> {
    serde_json::to_string(value).map_err(|error| FerryError::internal("backup.note", error))
}
