//! Filling a backup in: from the database, and then from the secret store
//! when the person wants the secrets in it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ferry_backup::{AskedKind, DeviceKind, MadeBy, Secret, Setup};
use ferry_db::{LocationId, LocationKind, keys};
use serde_json::Value;

use super::look::{CLIENT_IDS, device_settings};
use crate::backends;
use crate::connections::{ConnectionSettings, SmbSignIn};
use crate::convert::now_ms;
use crate::core::Shared;
use crate::drive::client_secret_name;
use crate::error::FerryError;
use crate::ssh::SshSignIn;

/// What the file says of Ferry's own folder, which has another path on
/// every device. A folder in it has its path behind this.
pub(super) const OWN: &str = "Ferry";

/// Where a secret goes in the file.
#[derive(Debug, Clone, Copy)]
pub(super) enum Slot {
    /// The sign-in of an account, by its place in the list.
    Token(usize),
    /// The Google client of an account.
    Client(usize),
    Connection(usize),
    Vault(usize),
    Share(usize),
    Repository(usize),
}

/// A secret's place in the file, and its name in the secret store.
type Wanted = (Slot, String);

/// What a connection signs in with, when that is a secret of its own.
pub(super) fn asks(settings: &ConnectionSettings) -> Option<AskedKind> {
    match settings {
        ConnectionSettings::Smb { smb } => {
            (smb.sign_in == SmbSignIn::Account).then_some(AskedKind::Password)
        }
        ConnectionSettings::S3 { .. } => Some(AskedKind::Password),
        ConnectionSettings::WebDav { webdav } => webdav
            .user
            .as_deref()
            .is_some_and(|user| !user.trim().is_empty())
            .then_some(AskedKind::Password),
        ConnectionSettings::GoogleDrive { .. } => None,
        ConnectionSettings::Ssh { ssh } => Some(match ssh.sign_in {
            SshSignIn::Password => AskedKind::Password,
            SshSignIn::Key => AskedKind::SshKey,
        }),
    }
}

fn number(id: i64) -> Result<u32, FerryError> {
    u32::try_from(id).map_err(|error| FerryError::internal("backup.number", error))
}

impl Shared {
    /// The Google client IDs of every kind of device that is known here.
    pub(super) fn client_ids(&self) -> Result<BTreeMap<String, String>, FerryError> {
        let text = self.db.meta(CLIENT_IDS)?.unwrap_or_default();
        let mut ids: BTreeMap<String, String> = serde_json::from_str(&text).unwrap_or_default();
        let own = DeviceKind::this().as_str();
        ids.remove(own);
        if let Some(id) = self.db.setting(&keys::GOOGLE_CLIENT_ID)? {
            ids.insert(own.to_owned(), id);
        }
        Ok(ids)
    }

    /// Where a device folder is, as its owner would look for it.
    fn whereabouts(&self, location: &ferry_db::Location) -> String {
        if let Some(was) = &location.waits_for {
            return was.clone();
        }
        // Ferry's own folder has a path that says nothing and is another
        // one on every device.
        match location.root_path.strip_prefix(self.own_folder()) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{OWN}{rest}"),
            _ => location.root_path.clone(),
        }
    }

    /// Ferry's own folder, as a location has it: the app may have named it
    /// with a `/` at its end.
    fn own_folder(&self) -> &str {
        self.config.documents_dir.trim_end_matches('/')
    }

    /// Whether a location is the whole of Ferry's own folder: the one that
    /// every installation has, and nobody picks.
    pub(super) fn is_own_folder(&self, location: &ferry_db::Location) -> bool {
        matches!(location.kind, LocationKind::Device)
            && !location.hidden
            && location.bookmark.is_none()
            && location.waits_for.is_none()
            && location.root_path.trim_end_matches('/') == self.own_folder()
    }

    /// Everything but the secrets, and which secrets there are.
    pub(super) fn definitions(&self) -> Result<(Setup, Vec<Wanted>), FerryError> {
        let made_by = MadeBy {
            version: crate::build_info::BuildInfo::current().version.clone(),
            device_name: self.db.setting(&keys::DEVICE_NAME)?,
            device_kind: DeviceKind::this(),
        };
        let mut setup = Setup::new(now_ms(), made_by, false);
        let mut wanted = Vec::new();
        setup.google_client_ids = self.client_ids()?;
        self.add_accounts(&mut setup, &mut wanted)?;
        self.add_connections(&mut setup, &mut wanted)?;
        let places = self.add_syncs(&mut setup)?;
        self.add_places(&mut setup, &mut wanted, &places)?;
        self.add_shares(&mut setup, &mut wanted)?;
        self.add_repositories(&mut setup, &mut wanted)?;
        self.add_settings(&mut setup)?;
        setup.will_be_asked_for = setup.asked_for();
        Ok((setup, wanted))
    }

    fn add_accounts(&self, setup: &mut Setup, wanted: &mut Vec<Wanted>) -> Result<(), FerryError> {
        for account in self.db.accounts()? {
            let at = setup.accounts.len();
            if let Some(name) = &account.secret_ref {
                wanted.push((Slot::Token(at), name.clone()));
                if account.kind == ferry_db::AccountKind::Google {
                    wanted.push((Slot::Client(at), client_secret_name(account.id.0)));
                }
            }
            setup.accounts.push(ferry_backup::Account {
                id: number(account.id.0)?,
                kind: account.kind.as_str().to_owned(),
                name: account.display_name.clone(),
                login: account.login.clone(),
                scopes: account.scopes.clone(),
                commit_email: account.commit_email.clone(),
                token: None,
                client: None,
            });
        }
        Ok(())
    }

    fn add_connections(
        &self,
        setup: &mut Setup,
        wanted: &mut Vec<Wanted>,
    ) -> Result<(), FerryError> {
        for connection in self.db.connections()? {
            let asks = backends::settings_of(&connection)
                .ok()
                .and_then(|settings| asks(&settings));
            if let Some(name) = &connection.secret_ref {
                wanted.push((Slot::Connection(setup.connections.len()), name.clone()));
            }
            setup.connections.push(ferry_backup::Connection {
                id: number(connection.id.0)?,
                kind: connection.kind.as_str().to_owned(),
                name: connection.name.clone(),
                settings: connection.settings.clone(),
                account: connection.account_id.map(|id| number(id.0)).transpose()?,
                asks: asks.or(connection
                    .secret_ref
                    .is_some()
                    .then_some(AskedKind::Password)),
                secret: None,
            });
        }
        Ok(())
    }

    /// Returns the locations they use.
    fn add_syncs(&self, setup: &mut Setup) -> Result<BTreeSet<i64>, FerryError> {
        let mut used = BTreeSet::new();
        for sync in self.db.syncs()? {
            let pairs = self.db.pairs(sync.id)?;
            if pairs.is_empty() {
                continue;
            }
            used.insert(sync.hub_location_id.0);
            used.extend(pairs.iter().map(|pair| pair.target_location_id.0));
            let targets = pairs
                .iter()
                .map(|pair| {
                    Ok(ferry_backup::SyncTarget {
                        location: number(pair.target_location_id.0)?,
                        enabled: pair.enabled,
                    })
                })
                .collect::<Result<_, FerryError>>()?;
            let exclusions = self
                .db
                .exclusions(sync.id)?
                .into_iter()
                .map(|exclusion| {
                    let target = exclusion.pair_id.and_then(|id| {
                        pairs
                            .iter()
                            .find(|pair| pair.id == id)
                            .map(|pair| pair.target_location_id.0)
                    });
                    Ok(ferry_backup::Exclusion {
                        path: exclusion.path,
                        kind: exclusion.kind.as_str().to_owned(),
                        target: target.map(number).transpose()?,
                    })
                })
                .collect::<Result<_, FerryError>>()?;
            setup.syncs.push(ferry_backup::Sync {
                id: number(sync.id.0)?,
                name: sync.name.clone(),
                hub: number(sync.hub_location_id.0)?,
                targets,
                mode: sync.mode.as_str().to_owned(),
                conflict_rule: sync.conflict_rule.as_str().to_owned(),
                triggers: sync.triggers.clone(),
                conditions: sync.conditions.clone(),
                filter: sync.filter_text.clone(),
                include_git: sync.include_git,
                max_file_size: sync.max_file_size,
                oldest_modified_ms: sync.oldest_modified,
                mobile_max_size: sync.mobile_max_size,
                guard_percent: sync.guard_percent,
                trash_days: sync.trash_days,
                use_trash: sync.use_trash,
                review_first_run: sync.review_first_run,
                was_on: sync.enabled,
                exclusions,
            });
        }
        Ok(used)
    }

    /// Locations, vaults and favorites.
    fn add_places(
        &self,
        setup: &mut Setup,
        wanted: &mut Vec<Wanted>,
        in_syncs: &BTreeSet<i64>,
    ) -> Result<(), FerryError> {
        let mark = self.backup_mark()?;
        let working_copies: BTreeSet<i64> = self
            .db
            .repos()?
            .iter()
            .map(|repo| repo.location_id.0)
            .collect();
        let mut kept = BTreeSet::new();
        for location in self.db.locations()? {
            let id = location.id.0;
            let uses = self.db.location_use(location.id)?;
            // A folder that is only a side of a sync goes with its sync. A
            // working copy comes back by cloning, unless the person uses
            // its location for something else too.
            let only_for_others = (location.hidden || working_copies.contains(&id))
                && !in_syncs.contains(&id)
                && uses.vaults == 0
                && uses.shares == 0
                && uses.favourites == 0;
            if only_for_others {
                continue;
            }
            kept.insert(id);
            let on_device = matches!(location.kind, LocationKind::Device | LocationKind::ICloud);
            let inside = location
                .parent_location_id
                .zip(location.parent_path.clone());
            setup.locations.push(ferry_backup::Location {
                id: number(id)?,
                // A folder in iCloud Drive is one the person picked.
                kind: if on_device {
                    "device".to_owned()
                } else {
                    location.kind.as_str().to_owned()
                },
                name: location.name.clone(),
                connection: location.connection_id.map(|id| number(id.0)).transpose()?,
                vault: location.vault_id.map(|id| number(id.0)).transpose()?,
                path: (!on_device && inside.is_none())
                    .then(|| location.root_path.trim_matches('/').to_owned()),
                was: (on_device && inside.is_none()).then(|| self.whereabouts(&location)),
                origin: (on_device && inside.is_none()).then(|| origin(&location, &mark)),
                parent: inside.as_ref().map(|(id, _)| number(id.0)).transpose()?,
                parent_path: inside.map(|(_, path)| path),
            });
        }
        // What they are folders of, also when that is used for nothing
        // else.
        let mut missing: Vec<LocationId> = self
            .db
            .locations()?
            .into_iter()
            .filter(|location| kept.contains(&location.id.0))
            .filter_map(|location| location.parent_location_id)
            .filter(|parent| !kept.contains(&parent.0))
            .collect();
        missing.sort_unstable();
        missing.dedup();
        for id in missing {
            let location = self.db.location(id)?;
            setup.locations.push(ferry_backup::Location {
                id: number(id.0)?,
                kind: "device".to_owned(),
                name: location.name.clone(),
                connection: None,
                vault: None,
                path: None,
                was: Some(self.whereabouts(&location)),
                origin: Some(origin(&location, &mark)),
                parent: None,
                parent_path: None,
            });
        }
        setup.locations.sort_by_key(|location| location.id);
        for vault in self.db.vaults()? {
            if let Some(name) = vault.secret_ref.clone().filter(|_| vault.keep_password) {
                wanted.push((Slot::Vault(setup.vaults.len()), name));
            }
            setup.vaults.push(ferry_backup::Vault {
                id: number(vault.id.0)?,
                name: vault.name.clone(),
                location: number(vault.location_id.0)?,
                lock_after_secs: vault.lock_after_secs,
                keep_password: vault.keep_password,
                unattended: vault.unattended,
                password: None,
            });
        }
        for favorite in self.db.favourites()? {
            setup.favorites.push(ferry_backup::Favorite {
                location: number(favorite.location_id.0)?,
                path: favorite.path,
                kind: favorite.kind.as_str().to_owned(),
                name: favorite.name,
            });
        }
        Ok(())
    }

    fn add_shares(&self, setup: &mut Setup, wanted: &mut Vec<Wanted>) -> Result<(), FerryError> {
        for share in self.db.shares()? {
            if let Some(name) = &share.secret_ref {
                wanted.push((Slot::Share(setup.shares.len()), name.clone()));
            }
            setup.shares.push(ferry_backup::Share {
                location: number(share.location_id.0)?,
                path: share.path.clone(),
                is_file: share.is_file,
                name: share.name.clone(),
                kind: share.kind.as_str().to_owned(),
                access: share.access.as_str().to_owned(),
                allow_upload: share.allow_upload,
                webdav: share.webdav,
                hidden_files: share.hidden_files,
                is_home: share.is_home,
                expires_at_ms: share.expires_at,
                secret: None,
            });
        }
        Ok(())
    }

    /// Those that are here, and those from an earlier backup that were not
    /// cloned yet.
    fn add_repositories(
        &self,
        setup: &mut Setup,
        wanted: &mut Vec<Wanted>,
    ) -> Result<(), FerryError> {
        for repo in self.db.repos()? {
            // One with no remote is nowhere to be cloned from.
            if repo.remote_url.is_empty() {
                continue;
            }
            if let Some(name) = &repo.secret_ref {
                wanted.push((Slot::Repository(setup.repositories.len()), name.clone()));
            }
            let location = self.db.location(repo.location_id)?;
            // On a computer a folder without a name is called by its path.
            let folder = Path::new(&location.root_path).file_name();
            let name = match folder.and_then(|name| name.to_str()) {
                Some(folder) if !crate::git::is_clone_name(&location.name) => folder.to_owned(),
                _ => location.name.clone(),
            };
            setup.repositories.push(ferry_backup::Repository {
                name,
                address: repo.remote_url.clone(),
                branch: repo.branch.clone(),
                account: repo.account_id.map(|id| number(id.0)).transpose()?,
                user_name: repo.user_name.clone(),
                own_token: repo.secret_ref.is_some(),
                token: None,
                pinned_certificate: repo.pinned_certificate.clone(),
            });
        }
        for waiting in self.waiting_repositories()? {
            if let Some(name) = waiting.secret_name() {
                wanted.push((Slot::Repository(setup.repositories.len()), name));
            }
            setup.repositories.push(ferry_backup::Repository {
                name: waiting.name,
                address: waiting.address,
                branch: waiting.branch,
                account: waiting.account_id.map(number).transpose()?,
                user_name: waiting.user_name,
                own_token: waiting.own_token,
                token: None,
                pinned_certificate: waiting.pinned_certificate,
            });
        }
        Ok(())
    }

    fn add_settings(&self, setup: &mut Setup) -> Result<(), FerryError> {
        setup.settings = self.db.changed_settings()?;
        setup.settings.retain(|key, value| {
            !device_settings(key) && crate::settings::fits_setting(key, value) == Some(true)
        });
        // It names locations, by the numbers they have in the file.
        let kept: BTreeSet<i64> = setup
            .locations
            .iter()
            .map(|location| i64::from(location.id))
            .collect();
        if let Some(Value::Array(ids)) = setup
            .settings
            .get_mut(keys::RECENTS_EXCLUDED_LOCATIONS.key())
        {
            ids.retain(|id| id.as_i64().is_some_and(|id| kept.contains(&id)));
        }
        Ok(())
    }

    /// The whole backup.
    ///
    /// # Errors
    ///
    /// What the secret store returns. A vault's password it will not give
    /// out is left out instead: it may be behind a fingerprint, and no
    /// person may be there. The file then names it.
    pub(super) async fn gather(&self, with_secrets: bool) -> Result<Setup, FerryError> {
        let (mut setup, wanted) = self.definitions()?;
        setup.with_secrets = with_secrets;
        if !with_secrets {
            return Ok(setup);
        }
        for (slot, name) in wanted {
            let secret = match (self.services.secrets.get(name).await, slot) {
                (Ok(secret), _) => secret.filter(|text| !text.is_empty()).map(Secret::new),
                (Err(_), Slot::Vault(_)) => None,
                (Err(error), _) => return Err(error),
            };
            match slot {
                Slot::Token(at) => setup.accounts[at].token = secret,
                Slot::Client(at) => setup.accounts[at].client = secret,
                Slot::Connection(at) => setup.connections[at].secret = secret,
                Slot::Vault(at) => setup.vaults[at].password = secret,
                Slot::Share(at) => setup.shares[at].secret = secret,
                Slot::Repository(at) => setup.repositories[at].token = secret,
            }
        }
        setup.will_be_asked_for = setup.asked_for();
        Ok(setup)
    }
}

/// What a device folder is recognized by: the installation it was first
/// added in, and its number there. One that came from a backup keeps its
/// own.
pub(super) fn origin(location: &ferry_db::Location, mark: &str) -> String {
    location
        .origin
        .clone()
        .unwrap_or_else(|| format!("{mark}-{}", location.id))
}
