//! What a backup holds, item by item, and how each item stands to what is
//! here: new, here already, or of no use (SPEC §13).
//!
//! A file is a stranger's until proven otherwise. Its shape was checked by
//! `ferry-backup`. Here each item is checked as if a person had typed it,
//! with the same checks where a form has them. One that fails is marked
//! with the code of its error; the others can still be used.

use std::collections::{BTreeMap, BTreeSet};

use ferry_backup::{DeviceKind, Setup};
use ferry_db::{
    AccountKind, AccountSpec, ConnectionKind, ConnectionSpec, EntryKind, LocationKind, ShareAccess,
    ShareKind, SyncSpec, keys,
};
use ferry_engine::{Overlap, overlap_of_paths};
use serde_json::Value;

use super::{BackupItem, BackupItemKind, BackupStanding, gather};
use crate::backends;
use crate::connections::{ConnectionDraft, ConnectionSettings};
use crate::convert::rel_path;
use crate::core::Shared;
use crate::error::FerryError;

/// Where the Google client IDs of other kinds of device are, in the
/// database's own values.
pub(super) const CLIENT_IDS: &str = "backup.client_ids";

/// An item's own text is not one this build can use.
const UNKNOWN: &str = "backup.item.unknown-kind";
/// Something it cannot do without is not in the file, or makes no sense.
const INCOMPLETE: &str = "backup.item.incomplete";
/// Something it needs cannot be brought back.
const NEEDS_UNUSABLE: &str = "backup.item.needs-unusable";

/// The settings that are about this device and not about the setup: they
/// are neither written to a backup nor taken from one.
pub(super) fn device_settings(key: &str) -> bool {
    [
        // In the file as the name of the device it is from.
        keys::DEVICE_NAME.key(),
        // In the file under its kind of device.
        keys::GOOGLE_CLIENT_ID.key(),
        // A lock needs a code or a finger set up on the device.
        keys::APP_LOCK.key(),
        keys::APP_LOCK_FALLBACK.key(),
    ]
    .contains(&key)
}

/// What became of something in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    /// It is here, with this number.
    Here(i64),
    New,
    /// It is of no use. Why, as a code.
    No(String),
}

impl Found {
    fn no(code: &str) -> Self {
        Self::No(code.to_owned())
    }

    fn standing(&self) -> BackupStanding {
        match self {
            Self::Here(_) => BackupStanding::Here,
            Self::New => BackupStanding::New,
            Self::No(code) => BackupStanding::Unusable { code: code.clone() },
        }
    }
}

/// The code of an error, as the reason an item is of no use.
fn because(error: &FerryError) -> String {
    error.detail().code
}

/// Shown in the list: not the inside of a vault, which goes with its vault,
/// and not a folder that is only the side of a sync.
pub(super) fn is_shown(location: &ferry_backup::Location) -> bool {
    location.parent.is_none() && location.vault.is_none()
}

/// A connection that is not here, ready to be added.
#[derive(Debug, Clone)]
pub(super) struct NewConnection {
    /// Without its account and its secret, which have no number yet.
    pub(super) spec: ConnectionSpec,
    /// Whether it stands for all of a server's shares.
    all_shares: bool,
}

/// Everything known about a file's items.
#[derive(Debug, Default)]
pub(super) struct Look {
    pub(super) items: Vec<BackupItem>,
    pub(super) accounts: BTreeMap<u32, Found>,
    pub(super) connections: BTreeMap<u32, Found>,
    pub(super) locations: BTreeMap<u32, Found>,
    pub(super) vaults: BTreeMap<u32, Found>,
    pub(super) new_connections: BTreeMap<u32, NewConnection>,
    /// Without its first folder, which has no number yet.
    pub(super) new_syncs: BTreeMap<u32, SyncSpec>,
    /// The locations in an order in which each comes after what it is in.
    pub(super) order: Vec<u32>,
}

/// What the look is taken of: the file, by number, and what is here.
struct Here<'a> {
    setup: &'a Setup,
    locations: BTreeMap<u32, &'a ferry_backup::Location>,
    vaults: BTreeMap<u32, &'a ferry_backup::Vault>,
    db_connections: Vec<ferry_db::Connection>,
    db_locations: Vec<ferry_db::Location>,
    db_vaults: Vec<ferry_db::Vault>,
    mark: String,
    /// Ferry's own folder, when it is a location.
    own_folder: Option<i64>,
}

impl Here<'_> {
    /// The item a place comes with, for a location that is not in the list
    /// itself.
    fn key_of_place(&self, mut id: u32) -> String {
        while let Some(parent) = self.locations.get(&id).and_then(|found| found.parent) {
            id = parent;
        }
        match self.locations.get(&id).and_then(|found| found.vault) {
            Some(vault) => format!("vault:{vault}"),
            None => format!("location:{id}"),
        }
    }

    /// What a person calls a place.
    fn place_name(&self, id: u32, path: &str) -> String {
        let mut inner = path.to_owned();
        let mut at = self.locations.get(&id).copied();
        while let Some(location) = at {
            let Some(parent) = location.parent else {
                break;
            };
            let above = location.parent_path.clone().unwrap_or_default();
            inner = if inner.is_empty() {
                above
            } else {
                format!("{above}/{inner}")
            };
            at = self.locations.get(&parent).copied();
        }
        let name = at
            .map(|location| location.name.as_str())
            .unwrap_or_default();
        if inner.is_empty() {
            name.to_owned()
        } else {
            format!("{name}/{inner}")
        }
    }
}

/// A name for something new: its own, or its own with a number behind it
/// when that is taken here. `between` is what goes before the number.
fn free_name(
    name: &str,
    taken: &mut BTreeSet<String>,
    number: impl Fn(&str, u32) -> String,
) -> Option<String> {
    if !taken.contains(&name.to_lowercase()) {
        return None;
    }
    for n in 2.. {
        let next = number(name, n);
        if taken.insert(next.to_lowercase()) {
            return Some(next);
        }
    }
    None
}

fn spaced(name: &str, n: u32) -> String {
    format!("{name} ({n})")
}

/// An item with the parts that every kind has.
fn item(kind: BackupItemKind, key: String, name: &str, found: &Found) -> BackupItem {
    BackupItem {
        key,
        kind,
        name: name.to_owned(),
        detail: None,
        standing: found.standing(),
        suggested: *found == Found::New,
        new_name: None,
        needs: Vec::new(),
        asks: None,
        must_be_picked: false,
    }
}

/// The locations, each after the one it is a folder of and the one its
/// vault is in. Not by calling itself: a file can nest them as deep as it
/// likes. `ferry-backup` has made sure that there is no circle.
fn in_order(here: &Here<'_>) -> Vec<u32> {
    let mut order = Vec::with_capacity(here.locations.len());
    let mut done = BTreeSet::new();
    for first in here.locations.keys() {
        let mut stack = vec![*first];
        while let Some(id) = stack.last().copied() {
            if done.contains(&id) {
                stack.pop();
                continue;
            }
            let location = here.locations.get(&id);
            let holds = location
                .and_then(|location| location.vault)
                .and_then(|vault| here.vaults.get(&vault))
                .map(|vault| vault.location);
            let before: Vec<u32> = [location.and_then(|location| location.parent), holds]
                .into_iter()
                .flatten()
                .filter(|below| !done.contains(below))
                .collect();
            if before.is_empty() {
                done.insert(id);
                order.push(id);
                stack.pop();
            } else {
                stack.extend(before);
            }
        }
    }
    order
}

impl Shared {
    /// Looks at every item of a file. Changes nothing.
    pub(super) fn look_at(&self, setup: &Setup) -> Result<Look, FerryError> {
        let db_locations = self.db.locations()?;
        let here = Here {
            setup,
            own_folder: db_locations
                .iter()
                .find(|row| self.is_own_folder(row))
                .map(|row| row.id.0),
            locations: setup.locations.iter().map(|item| (item.id, item)).collect(),
            vaults: setup.vaults.iter().map(|item| (item.id, item)).collect(),
            db_connections: self.db.connections()?,
            db_locations,
            db_vaults: self.db.vaults()?,
            mark: self.backup_mark()?,
        };
        let mut look = Look {
            order: in_order(&here),
            ..Look::default()
        };
        self.look_at_accounts(&here, &mut look)?;
        self.look_at_connections(&here, &mut look);
        look_at_places(&here, &mut look);
        self.look_at_syncs(&here, &mut look)?;
        self.look_at_favorites(&here, &mut look)?;
        self.look_at_shares(&here, &mut look)?;
        self.look_at_repositories(&here, &mut look)?;
        self.look_at_settings(&here, &mut look)?;
        Ok(look)
    }

    fn look_at_accounts(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let known = self.db.accounts()?;
        for account in &here.setup.accounts {
            let same = |other: &ferry_db::Account| {
                other.kind.as_str() == account.kind
                    && match (&other.login, &account.login) {
                        (Some(a), Some(b)) => a.to_lowercase() == b.to_lowercase(),
                        (None, None) => other.display_name == account.name,
                        _ => false,
                    }
            };
            let found = if AccountKind::parse(&account.kind).is_none() {
                Found::no(UNKNOWN)
            } else if account.name.trim().is_empty() {
                Found::no("account.name.empty")
            } else if let Some(other) = known.iter().find(|other| same(other)) {
                Found::Here(other.id.0)
            } else {
                Found::New
            };
            look.items.push(BackupItem {
                detail: account.login.clone(),
                asks: (found == Found::New && account.token.is_none())
                    .then_some(super::BackupAskedKind::SignIn),
                ..item(
                    BackupItemKind::Account,
                    format!("account:{}", account.id),
                    &account.name,
                    &found,
                )
            });
            look.accounts.insert(account.id, found);
        }
        Ok(())
    }

    fn look_at_connections(&self, here: &Here<'_>, look: &mut Look) {
        let mut taken: BTreeSet<String> = here
            .db_connections
            .iter()
            .map(|connection| connection.name.to_lowercase())
            .collect();
        for connection in &here.setup.connections {
            let account = connection.account.and_then(|id| look.accounts.get(&id));
            let (found, parsed) = match new_connection(connection, account) {
                Err(code) => (Found::No(code), None),
                Ok(parsed) => (find_connection(here, &parsed.0, account), Some(parsed)),
            };
            let new_name = (found == Found::New)
                .then(|| free_name(&connection.name, &mut taken, spaced))
                .flatten();
            let asks = parsed
                .as_ref()
                .and_then(|(settings, _)| gather::asks(settings));
            look.items.push(BackupItem {
                detail: parsed
                    .as_ref()
                    .map(|(settings, _)| crate::connections::target_name(settings)),
                needs: connection
                    .account
                    .map(|id| format!("account:{id}"))
                    .into_iter()
                    .collect(),
                asks: asks
                    .filter(|_| found == Found::New && connection.secret.is_none())
                    .map(Into::into),
                new_name: new_name.clone(),
                ..item(
                    BackupItemKind::Connection,
                    format!("connection:{}", connection.id),
                    &connection.name,
                    &found,
                )
            });
            if let (Found::New, Some((settings, mut spec))) = (&found, parsed) {
                if let Some(name) = new_name {
                    spec.name = name;
                }
                let all_shares = all_shares(&settings);
                look.new_connections
                    .insert(connection.id, NewConnection { spec, all_shares });
            }
            look.connections.insert(connection.id, found);
        }
    }

    /// Where a location leads, to compare it with another: what it is on,
    /// and the path there.
    fn side(here: &Here<'_>, look: &Look, id: u32) -> Option<(String, String)> {
        let location = here.locations.get(&id)?;
        if let Found::Here(known) = look.locations.get(&id)? {
            let known = here.db_locations.iter().find(|row| row.id.0 == *known)?;
            let on = match (known.connection_id, known.vault_id) {
                (Some(connection), _) => format!("connection {connection}"),
                (_, Some(vault)) => format!("vault {vault}"),
                _ => "device".to_owned(),
            };
            return Some((on, known.root_path.trim_matches('/').to_owned()));
        }
        // The path, from the location that is a folder of nothing.
        let mut path = Vec::new();
        let mut top = *location;
        while let Some(parent) = top.parent {
            path.push(top.parent_path.clone()?);
            top = here.locations.get(&parent).copied()?;
        }
        let (on, root) = match (top.connection, top.vault) {
            (Some(connection), _) => {
                let on = match look.connections.get(&connection)? {
                    Found::Here(id) => format!("connection {id}"),
                    _ => format!("new connection {connection}"),
                };
                (on, top.path.clone().unwrap_or_default())
            }
            (_, Some(vault)) => {
                let on = match look.vaults.get(&vault)? {
                    Found::Here(id) => format!("vault {id}"),
                    _ => format!("new vault {vault}"),
                };
                (on, top.path.clone().unwrap_or_default())
            }
            // A folder of one that is here is where that is. One nobody
            // has picked is nowhere yet, and no two of them are the same.
            _ => match look.locations.get(&top.id)? {
                Found::Here(known) => {
                    let known = here.db_locations.iter().find(|row| row.id.0 == *known)?;
                    (
                        "device".to_owned(),
                        known.root_path.trim_matches('/').to_owned(),
                    )
                }
                _ => (format!("new folder {}", top.id), String::new()),
            },
        };
        path.push(root);
        path.reverse();
        path.retain(|part| !part.is_empty());
        Some((on, path.join("/")))
    }

    /// Whether a location is the list of all of a server's shares, which
    /// cannot be a side of a sync (SPEC §8.11).
    fn is_share_list(here: &Here<'_>, look: &Look, id: u32) -> bool {
        let Some(location) = here.locations.get(&id) else {
            return false;
        };
        let Some(connection) = location.connection else {
            return false;
        };
        let at_top =
            location.parent.is_none() && location.path.as_deref().unwrap_or_default().is_empty();
        let all = match look.connections.get(&connection) {
            Some(Found::Here(known)) => here
                .db_connections
                .iter()
                .any(|row| row.id.0 == *known && backends::is_all_shares(row)),
            _ => look
                .new_connections
                .get(&connection)
                .is_some_and(|new| new.all_shares),
        };
        at_top && all
    }

    fn look_at_syncs(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let known = self.db.syncs()?;
        let mut taken: BTreeSet<String> =
            known.iter().map(|sync| sync.name.to_lowercase()).collect();
        // The sides of each that is here.
        let mut sides = BTreeMap::new();
        for sync in &known {
            let targets: BTreeSet<i64> = self
                .db
                .pairs(sync.id)?
                .iter()
                .map(|pair| pair.target_location_id.0)
                .collect();
            sides
                .entry((sync.hub_location_id.0, targets))
                .or_insert(sync.id.0);
        }
        for sync in &here.setup.syncs {
            let ids: Vec<u32> = std::iter::once(sync.hub)
                .chain(sync.targets.iter().map(|target| target.location))
                .collect();
            let (found, spec) = match new_sync(here, look, sync, &ids) {
                Err(code) => (Found::No(code), None),
                Ok(spec) => {
                    let at = |id: &u32| match look.locations.get(id) {
                        Some(Found::Here(id)) => Some(*id),
                        _ => None,
                    };
                    let all: Option<Vec<i64>> = ids.iter().map(at).collect();
                    let same = all.and_then(|all| {
                        let (hub, targets) = all.split_first()?;
                        sides.get(&(*hub, targets.iter().copied().collect()))
                    });
                    (same.map_or(Found::New, |id| Found::Here(*id)), Some(spec))
                }
            };
            let new_name = (found == Found::New)
                .then(|| free_name(&sync.name, &mut taken, spaced))
                .flatten();
            let names: Vec<String> = ids.iter().map(|id| here.place_name(*id, "")).collect();
            let needs: BTreeSet<String> = ids.iter().map(|id| here.key_of_place(*id)).collect();
            let arrow = if sync.mode == "two_way" { '⇄' } else { '→' };
            look.items.push(BackupItem {
                detail: names
                    .split_first()
                    .map(|(hub, targets)| format!("{hub} {arrow} {}", targets.join(", "))),
                needs: needs.into_iter().collect(),
                new_name: new_name.clone(),
                ..item(
                    BackupItemKind::Sync,
                    format!("sync:{}", sync.id),
                    &sync.name,
                    &found,
                )
            });
            if let (Found::New, Some(mut spec)) = (found, spec) {
                if let Some(name) = new_name {
                    spec.name = name;
                }
                look.new_syncs.insert(sync.id, spec);
            }
        }
        Ok(())
    }

    fn look_at_favorites(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let known: BTreeSet<(i64, String)> = self
            .db
            .favourites()?
            .into_iter()
            .map(|favorite| (favorite.location_id.0, favorite.path))
            .collect();
        for (index, favorite) in here.setup.favorites.iter().enumerate() {
            let found = match look.locations.get(&favorite.location) {
                Some(Found::No(_)) | None => Found::no(NEEDS_UNUSABLE),
                _ if EntryKind::parse(&favorite.kind).is_none() => Found::no(UNKNOWN),
                _ if favorite.name.trim().is_empty() => Found::no(INCOMPLETE),
                at => match rel_path(&favorite.path) {
                    Err(error) => Found::No(because(&error)),
                    Ok(_) => match at {
                        Some(Found::Here(id)) if known.contains(&(*id, favorite.path.clone())) => {
                            Found::Here(*id)
                        }
                        _ => Found::New,
                    },
                },
            };
            look.items.push(BackupItem {
                detail: Some(here.place_name(favorite.location, &favorite.path)),
                needs: vec![here.key_of_place(favorite.location)],
                ..item(
                    BackupItemKind::Favorite,
                    format!("favorite:{index}"),
                    &favorite.name,
                    &found,
                )
            });
        }
        Ok(())
    }

    fn look_at_shares(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let known = self.db.shares()?;
        let mut taken: BTreeSet<String> = known
            .iter()
            .map(|share| share.name.to_lowercase())
            .collect();
        let mut in_file = BTreeSet::new();
        for (index, share) in here.setup.shares.iter().enumerate() {
            let found = if !ferry_serve::share::is_valid_share_name(&share.name) {
                Found::no("share.name.invalid")
            } else if ShareKind::parse(&share.kind).is_none()
                || ShareAccess::parse(&share.access).is_none()
            {
                Found::no(UNKNOWN)
            } else {
                match (look.locations.get(&share.location), rel_path(&share.path)) {
                    (Some(Found::No(_)) | None, _) => Found::no(NEEDS_UNUSABLE),
                    (_, Err(error)) => Found::No(because(&error)),
                    (Some(Found::Here(id)), _) => known
                        .iter()
                        .find(|other| other.location_id.0 == *id && other.path == share.path)
                        .map_or(Found::New, |other| Found::Here(other.id.0)),
                    _ => Found::New,
                }
            };
            // Two in the file with one name: the database would take
            // neither.
            let found = if found == Found::New && !in_file.insert(share.name.to_lowercase()) {
                Found::no("share.name.invalid")
            } else {
                found
            };
            let new_name = (found == Found::New)
                .then(|| {
                    free_name(&share.name, &mut taken, |name, n| {
                        // The server takes 64 letters at most.
                        let end = format!("-{n}");
                        let kept: String = name.chars().take(64 - end.len()).collect();
                        format!("{kept}{end}")
                    })
                })
                .flatten();
            // So that none that follows is given this name.
            taken.insert(share.name.to_lowercase());
            look.items.push(BackupItem {
                detail: Some(here.place_name(share.location, &share.path)),
                needs: vec![here.key_of_place(share.location)],
                asks: (found == Found::New && share.access != "open" && share.secret.is_none())
                    .then_some(super::BackupAskedKind::SharePassword),
                new_name,
                ..item(
                    BackupItemKind::Share,
                    format!("share:{index}"),
                    &share.name,
                    &found,
                )
            });
        }
        Ok(())
    }

    fn look_at_repositories(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let mut known: BTreeSet<String> = self
            .db
            .repos()?
            .into_iter()
            .map(|repo| repo.remote_url.clone())
            .collect();
        known.extend(
            self.waiting_repositories()?
                .into_iter()
                .map(|waiting| waiting.address),
        );
        for (index, repository) in here.setup.repositories.iter().enumerate() {
            let account = repository.account.and_then(|id| look.accounts.get(&id));
            let parsed = ferry_git::Address::parse(&repository.address);
            let bad_pin = repository
                .pinned_certificate
                .as_deref()
                .and_then(|pin| crate::git::valid_pin(pin).err());
            let found = match (&parsed, bad_pin) {
                (Err(error), _) => Found::No(because(&FerryError::from(error.clone()))),
                (_, Some(error)) => Found::No(because(&error)),
                _ if !crate::git::is_clone_name(&repository.name) => Found::no("git.clone.name"),
                _ if matches!(account, Some(Found::No(_))) => Found::no(NEEDS_UNUSABLE),
                (Ok(parsed), None) => {
                    if known.contains(parsed.address.as_str()) {
                        Found::Here(0)
                    } else {
                        Found::New
                    }
                }
            };
            look.items.push(BackupItem {
                // Never as it stands in the file: a token may be in it.
                detail: parsed.ok().map(|parsed| parsed.address.as_str().to_owned()),
                needs: repository
                    .account
                    .map(|id| format!("account:{id}"))
                    .into_iter()
                    .collect(),
                asks: (found == Found::New && repository.own_token && repository.token.is_none())
                    .then_some(super::BackupAskedKind::Token),
                ..item(
                    BackupItemKind::Repository,
                    format!("repository:{index}"),
                    &repository.name,
                    &found,
                )
            });
        }
        Ok(())
    }

    fn look_at_settings(&self, here: &Here<'_>, look: &mut Look) -> Result<(), FerryError> {
        let compare = |now: Option<bool>| match now {
            None => BackupStanding::New,
            Some(true) => BackupStanding::Here,
            Some(false) => BackupStanding::Different,
        };
        let ids = self.client_ids()?;
        for (kind, id) in &here.setup.google_client_ids {
            let standing = if id.trim().is_empty() {
                BackupStanding::Unusable {
                    code: INCOMPLETE.to_owned(),
                }
            } else {
                compare(ids.get(kind).map(|now| now == id))
            };
            look.items.push(BackupItem {
                detail: Some(id.clone()),
                suggested: standing == BackupStanding::New,
                standing,
                ..item(
                    BackupItemKind::GoogleClientId,
                    format!("client:{kind}"),
                    kind,
                    &Found::New,
                )
            });
        }
        for (key, value) in &here.setup.settings {
            let fits = crate::settings::fits_setting(key, value);
            let standing = if device_settings(key) || fits.is_none() {
                BackupStanding::Unusable {
                    code: UNKNOWN.to_owned(),
                }
            } else if fits == Some(false) {
                BackupStanding::Unusable {
                    code: "settings.value.type".to_owned(),
                }
            } else {
                let value = look.setting(key, value, |_| None);
                // A location that is gone since is in neither list.
                let now = self.db.setting_json(key)?.map(|mut now| {
                    if let (true, Value::Array(ids)) =
                        (key == keys::RECENTS_EXCLUDED_LOCATIONS.key(), &mut now)
                    {
                        ids.retain(|id| {
                            here.db_locations
                                .iter()
                                .any(|row| Some(row.id.0) == id.as_i64())
                        });
                    }
                    now
                });
                compare(now.map(|now| now == value))
            };
            look.items.push(BackupItem {
                detail: (key != keys::RECENTS_EXCLUDED_LOCATIONS.key()).then(|| match value {
                    Value::String(text) => text.clone(),
                    value => value.to_string(),
                }),
                suggested: standing == BackupStanding::New,
                standing,
                ..item(
                    BackupItemKind::Setting,
                    format!("setting:{key}"),
                    key,
                    &Found::New,
                )
            });
        }
        Ok(())
    }
}

impl Look {
    /// A setting's value as it is here: one of them names locations.
    /// `new` has the numbers of those that are being added.
    pub(super) fn setting(
        &self,
        key: &str,
        value: &Value,
        new: impl Fn(u32) -> Option<i64>,
    ) -> Value {
        let (true, Value::Array(ids)) = (key == keys::RECENTS_EXCLUDED_LOCATIONS.key(), value)
        else {
            return value.clone();
        };
        ids.iter()
            .filter_map(|id| u32::try_from(id.as_i64()?).ok())
            .filter_map(|id| match self.locations.get(&id)? {
                Found::Here(known) => Some(*known),
                Found::New => new(id),
                Found::No(_) => None,
            })
            .map(Value::from)
            .collect()
    }
}

/// What a connection in the file comes to, checked as the form does it.
fn new_connection(
    connection: &ferry_backup::Connection,
    account: Option<&Found>,
) -> Result<(ConnectionSettings, ConnectionSpec), String> {
    let kind = ConnectionKind::parse(&connection.kind).ok_or(UNKNOWN)?;
    if matches!(account, Some(Found::No(_))) {
        return Err(NEEDS_UNUSABLE.to_owned());
    }
    if kind == ConnectionKind::GoogleDrive && account.is_none() {
        return Err(INCOMPLETE.to_owned());
    }
    let settings = backends::settings_from(kind, connection.settings.clone())
        .map_err(|error| because(&error))?;
    let draft = ConnectionDraft {
        name: connection.name.clone(),
        settings,
        secret: None,
        account_id: None,
    };
    Shared::validate_draft(&draft).map_err(|error| because(&error))?;
    let spec = Shared::spec_from(&draft, None);
    Ok((draft.settings, spec))
}

fn all_shares(settings: &ConnectionSettings) -> bool {
    matches!(settings, ConnectionSettings::Smb { smb } if backends::smb_all_shares(smb))
}

/// The same server, signed in to as the same person.
fn find_connection(
    here: &Here<'_>,
    settings: &ConnectionSettings,
    account: Option<&Found>,
) -> Found {
    let account = match account {
        None => None,
        Some(Found::Here(id)) => Some(*id),
        Some(_) => return Found::New,
    };
    let (kind, _) = backends::settings_json(settings);
    let place = crate::elsewhere::place(settings);
    here.db_connections
        .iter()
        .find(|other| {
            other.kind == kind
                && other.account_id.map(|id| id.0) == account
                && backends::settings_of(other)
                    .is_ok_and(|settings| crate::elsewhere::place(&settings) == place)
        })
        .map_or(Found::New, |other| Found::Here(other.id.0))
}

/// Locations and vaults, which can be in each other.
fn look_at_places(here: &Here<'_>, look: &mut Look) {
    for id in look.order.clone() {
        let Some(location) = here.locations.get(&id) else {
            continue;
        };
        if let Some(vault) = location.vault
            && !look.vaults.contains_key(&vault)
        {
            look_at_vault(here, look, vault);
        }
        let found = find_location(here, look, location);
        look.locations.insert(id, found);
    }
    for vault in &here.setup.vaults {
        if !look.vaults.contains_key(&vault.id) {
            look_at_vault(here, look, vault.id);
        }
    }
    let taken = |rows: &[ferry_db::Location]| -> BTreeSet<String> {
        rows.iter()
            .filter(|row| !row.hidden)
            .map(|row| row.name.to_lowercase())
            .collect()
    };
    let mut names = taken(&here.db_locations);
    for location in here.setup.locations.iter().filter(|item| is_shown(item)) {
        let Some(found) = look.locations.get(&location.id) else {
            continue;
        };
        let on_device = location.connection.is_none();
        let waits = match found {
            Found::Here(id) => here
                .db_locations
                .iter()
                .any(|row| row.id.0 == *id && row.waits_for.is_some()),
            Found::New => on_device,
            Found::No(_) => false,
        };
        let entry = BackupItem {
            detail: if on_device {
                location.was.clone()
            } else {
                location.path.clone().filter(|path| !path.is_empty())
            },
            needs: location
                .connection
                .map(|id| format!("connection:{id}"))
                .into_iter()
                .collect(),
            must_be_picked: waits,
            new_name: (*found == Found::New)
                .then(|| free_name(&location.name, &mut names, spaced))
                .flatten(),
            ..item(
                BackupItemKind::Location,
                format!("location:{}", location.id),
                &location.name,
                found,
            )
        };
        look.items.push(entry);
    }
    for vault in &here.setup.vaults {
        let Some(found) = look.vaults.get(&vault.id) else {
            continue;
        };
        let entry = BackupItem {
            detail: Some(here.place_name(vault.location, "")),
            needs: vec![here.key_of_place(vault.location)],
            asks: (*found == Found::New && vault.password.is_none())
                .then_some(super::BackupAskedKind::VaultPassword),
            new_name: (*found == Found::New)
                .then(|| free_name(&vault.name, &mut names, spaced))
                .flatten(),
            ..item(
                BackupItemKind::Vault,
                format!("vault:{}", vault.id),
                &vault.name,
                found,
            )
        };
        look.items.push(entry);
    }
}

fn look_at_vault(here: &Here<'_>, look: &mut Look, id: u32) {
    let Some(vault) = here.vaults.get(&id) else {
        return;
    };
    let has_inside = here
        .setup
        .locations
        .iter()
        .any(|location| location.vault == Some(id) && location.parent.is_none());
    let found = match look.locations.get(&vault.location) {
        Some(Found::No(_)) | None => Found::no(NEEDS_UNUSABLE),
        _ if vault.name.trim().is_empty() => Found::no("vault.name.empty"),
        _ if !has_inside => Found::no(INCOMPLETE),
        Some(Found::Here(at)) => here
            .db_vaults
            .iter()
            .find(|other| other.location_id.0 == *at)
            .map_or(Found::New, |other| Found::Here(other.id.0)),
        Some(Found::New) => Found::New,
    };
    look.vaults.insert(id, found);
}

fn find_location(here: &Here<'_>, look: &Look, location: &ferry_backup::Location) -> Found {
    if location.name.trim().is_empty() {
        return Found::no("location.name.empty");
    }
    let path = location.path.as_deref().unwrap_or_default();
    for path in [path, location.parent_path.as_deref().unwrap_or_default()] {
        if let Err(error) = rel_path(path) {
            return Found::No(because(&error));
        }
    }
    let rows = &here.db_locations;
    if let Some(parent) = location.parent {
        let inner = location.parent_path.as_deref().unwrap_or_default();
        return match look.locations.get(&parent) {
            Some(Found::No(_)) | None => Found::no(NEEDS_UNUSABLE),
            // Its whole location is meant then, and the file would name it.
            _ if inner.is_empty() => Found::no(INCOMPLETE),
            // It has to be on what its location is on.
            _ if here.locations.get(&parent).is_none_or(|above| {
                above.kind != location.kind
                    || above.connection != location.connection
                    || above.vault != location.vault
                    || above.parent.is_some()
            }) =>
            {
                Found::no(INCOMPLETE)
            }
            Some(Found::Here(above)) => rows
                .iter()
                .find(|row| {
                    row.parent_location_id.is_some_and(|id| id.0 == *above)
                        && row.parent_path.as_deref() == Some(inner)
                })
                .map_or(Found::New, |row| Found::Here(row.id.0)),
            Some(Found::New) => Found::New,
        };
    }
    let on = match (location.connection, location.vault) {
        (Some(id), _) => look.connections.get(&id),
        (_, Some(id)) => look.vaults.get(&id),
        _ => {
            // A folder on the device: known by where it was first added.
            return rows
                .iter()
                .find(|row| {
                    !row.hidden
                        && matches!(row.kind, LocationKind::Device | LocationKind::ICloud)
                        && location.origin.as_deref() == Some(&gather::origin(row, &here.mark))
                })
                .map(|row| row.id.0)
                // Ferry's own folder is another one on every device, and
                // does the same there: nothing to pick.
                .or_else(|| {
                    here.own_folder
                        .filter(|_| location.was.as_deref() == Some(gather::OWN))
                })
                .map_or(Found::New, Found::Here);
        }
    };
    match on {
        Some(Found::No(_)) | None => Found::no(NEEDS_UNUSABLE),
        Some(Found::New) => Found::New,
        Some(Found::Here(on)) => rows
            .iter()
            .find(|row| {
                let same = if location.connection.is_some() {
                    row.connection_id.is_some_and(|id| id.0 == *on)
                } else {
                    row.vault_id.is_some_and(|id| id.0 == *on)
                };
                same && !row.hidden && row.root_path.trim_matches('/') == path
            })
            .map_or(Found::New, |row| Found::Here(row.id.0)),
    }
}

/// What a sync in the file comes to, checked as the form does it.
fn new_sync(
    here: &Here<'_>,
    look: &Look,
    sync: &ferry_backup::Sync,
    ids: &[u32],
) -> Result<SyncSpec, String> {
    let usable = |id: &u32| matches!(look.locations.get(id), Some(Found::Here(_) | Found::New));
    if !ids.iter().all(usable) {
        return Err(NEEDS_UNUSABLE.to_owned());
    }
    if ids.iter().any(|id| Shared::is_share_list(here, look, *id)) {
        return Err("sync.side.all-shares".to_owned());
    }
    let sides: Vec<(String, String)> = ids
        .iter()
        .map(|id| Shared::side(here, look, *id).ok_or_else(|| INCOMPLETE.to_owned()))
        .collect::<Result<_, _>>()?;
    let apart = |(on, path): &(String, String), (other, there): &(String, String)| {
        on != other || overlap_of_paths(path, there) == Overlap::Apart
    };
    if let Some((hub, targets)) = sides.split_first()
        && !targets.iter().all(|target| apart(hub, target))
    {
        return Err("sync.overlap".to_owned());
    }
    // Two targets that are one folder: the database would not take it.
    for (index, side) in sides.iter().enumerate().skip(1) {
        if sides[index + 1..].contains(side) {
            return Err("sync.overlap".to_owned());
        }
    }
    for exclusion in &sync.exclusions {
        if EntryKind::parse(&exclusion.kind).is_none() {
            return Err(UNKNOWN.to_owned());
        }
        let path = rel_path(&exclusion.path).map_err(|error| because(&error))?;
        if path.is_root() {
            return Err(INCOMPLETE.to_owned());
        }
    }
    crate::syncs::spec_from_backup(sync).map_err(|error| because(&error))
}

/// An account's spec, without its secret.
pub(super) fn account_spec(account: &ferry_backup::Account) -> Option<AccountSpec> {
    Some(AccountSpec {
        kind: AccountKind::parse(&account.kind)?,
        display_name: account.name.trim().to_owned(),
        login: account.login.clone(),
        secret_ref: None,
        scopes: account.scopes.clone(),
    })
}

/// The client ID that goes into this device's own setting.
pub(super) fn is_own_client(kind: &str) -> bool {
    kind == DeviceKind::this().as_str()
}
