//! Locations: anywhere files live (ARCHITECTURE §9.2, "Locations";
//! SPEC §2).
//!
//! A location is a root folder: on the device, on a connection, or the
//! inside of a vault. The first two are added here. The third is made by
//! the vault calls ([`crate::vaults`]) and removed with its vault.
//!
//! Adding a location probes it (ARCHITECTURE §6.3): Ferry tests what the
//! folder can actually do, by doing it in a scratch folder it then removes,
//! and keeps the answer with the location.

use std::path::Path;
use std::sync::Arc;

use ferry_db::{ConnectionId, LocationId, LocationSpec};
use ferry_store::{ProbeOutcome, ProbeReport};
use serde::Serialize;

use crate::abilities::{self, LocationAbilities, StoreAbility};
use crate::convert::{joined, now_ms, rel_path};
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::job::{Job, JobContext, job_handle};
use crate::runtime;

/// What sort of place a location is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum LocationKind {
    /// A folder on the device.
    Device,
    /// A folder in iCloud Drive (SPEC §8.2).
    ICloud,
    /// A folder on a connection.
    Remote,
    /// The decrypted inside of a vault (SPEC §10).
    Vault,
}

impl From<ferry_db::LocationKind> for LocationKind {
    fn from(kind: ferry_db::LocationKind) -> Self {
        match kind {
            ferry_db::LocationKind::Device => Self::Device,
            ferry_db::LocationKind::ICloud => Self::ICloud,
            ferry_db::LocationKind::Remote => Self::Remote,
            ferry_db::LocationKind::Vault => Self::Vault,
        }
    }
}

/// A location to add.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LocationDraft {
    /// The name shown in the interface.
    pub name: String,
    /// The connection it is on. `None`: a folder on the device.
    #[uniffi(default = None)]
    pub connection_id: Option<i64>,
    /// The root. For a device folder, an absolute path. On a connection, a
    /// path inside the share or bucket; empty for its top.
    pub path: String,
    /// The platform's handle to a picked folder: a security-scoped bookmark
    /// on iOS, a tree URI on Android (ARCHITECTURE §7.1).
    #[uniffi(default = None)]
    pub bookmark: Option<Vec<u8>>,
    /// Create the folder when it is not there. Device folders only.
    #[uniffi(default = false)]
    pub create_folder: bool,
    /// Test what the folder can do, and keep the answer. Leave on unless
    /// the location cannot be reached right now and is being set up for
    /// later.
    #[uniffi(default = true)]
    pub probe: bool,
}

/// A saved location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LocationRecord {
    /// Its ID.
    pub id: i64,
    /// The name shown in the interface.
    pub name: String,
    /// What sort of place it is.
    pub kind: LocationKind,
    /// The connection it is on, for [`LocationKind::Remote`].
    pub connection_id: Option<i64>,
    /// The root, in the store's own terms.
    pub path: String,
    /// The vault it is the inside of, for [`LocationKind::Vault`].
    pub vault_id: Option<i64>,
    /// Whether the app holds a bookmark for it.
    pub has_bookmark: bool,
    /// What its last probe found it can do. `None` until probed.
    pub abilities: Option<LocationAbilities>,
    /// When it was probed, in Unix milliseconds.
    pub probed_ms: Option<i64>,
    /// When it was added, in Unix milliseconds.
    pub created_ms: i64,
    /// When it last changed, in Unix milliseconds.
    pub updated_ms: i64,
    /// Not a place of its own: a folder inside another location, made so
    /// that a sync can have it as a side ([`Core::add_sync_folder`],
    /// SPEC §6.21). The lists of places leave it out; a sync's side that
    /// names it is shown as its parent's name and `parent_path`.
    #[uniffi(default = false)]
    #[serde(default)]
    pub hidden: bool,
    /// For a hidden location: the location it is a folder of.
    #[uniffi(default = None)]
    #[serde(default)]
    pub parent_location_id: Option<i64>,
    /// For a hidden location: the folder's path inside its parent.
    #[uniffi(default = None)]
    #[serde(default)]
    pub parent_path: Option<String>,
    /// A device folder that came from a backup and was not picked on this
    /// device yet (SPEC §13). It has no path, nothing opens it, and the
    /// syncs it is in wait. [`Core::pick_location_folder`] picks it.
    #[uniffi(default = false)]
    #[serde(default)]
    pub waits_to_be_picked: bool,
    /// For such a folder: where it was on the device the backup is from,
    /// to help the person find it.
    #[uniffi(default = None)]
    #[serde(default)]
    pub was: Option<String>,
    /// How often it came to lead elsewhere: its connection or its folder
    /// was changed so that it may show other files (SPEC §6.19). What the
    /// app keeps of a location for later (a folder chosen in it, a text
    /// not saved) it keeps with this number, and when the number is another
    /// one it asks the person first.
    #[uniffi(default = 0)]
    pub place_number: i64,
}

impl From<&ferry_db::Location> for LocationRecord {
    fn from(location: &ferry_db::Location) -> Self {
        Self {
            id: location.id.0,
            name: location.name.clone(),
            kind: location.kind.into(),
            connection_id: location.connection_id.map(|id| id.0),
            // Of a folder nobody picked yet there is none to show.
            path: if location.waits_for.is_some() {
                String::new()
            } else {
                location.root_path.clone()
            },
            vault_id: location.vault_id.map(|id| id.0),
            has_bookmark: location.bookmark.is_some(),
            abilities: location
                .abilities
                .as_ref()
                .and_then(abilities::from_json)
                .map(LocationAbilities::from),
            probed_ms: location.probed_at,
            created_ms: location.created_at,
            updated_ms: location.updated_at,
            hidden: location.hidden,
            parent_location_id: location.parent_location_id.map(|id| id.0),
            parent_path: location.parent_path.clone(),
            waits_to_be_picked: location.waits_for.is_some(),
            was: location.waits_for.clone().filter(|was| !was.is_empty()),
            place_number: location.place_number,
        }
    }
}

/// What still depends on a location: shown before removing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LocationUse {
    /// Syncs whose hub it is.
    pub syncs_as_hub: u64,
    /// Sync targets on it.
    pub sync_targets: u64,
    /// Vaults whose encrypted files it holds.
    pub vaults: u64,
    /// Web shares of it. Removed with it.
    pub shares: u64,
    /// Git working copies in it. Forgotten with it; the files stay.
    pub repos: u64,
    /// Favourites in it. Removed with it.
    pub favourites: u64,
    /// Whether it can be removed: no sync and no vault depends on it.
    pub removable: bool,
}

/// How one ability fared in a probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ProbeFinding {
    /// Tested, and the location has it.
    Present,
    /// Tested, and the location lacks it.
    Absent,
    /// Could not be tested; what the backend declares stands.
    Untested,
}

/// One line of a probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ProbeLine {
    /// The ability tested.
    pub ability: StoreAbility,
    /// What the backend declared before the test.
    pub declared: bool,
    /// What the test saw.
    pub finding: ProbeFinding,
    /// How it was tested, or why it was not. For Details.
    pub note: String,
    /// Whether the location turned out to differ from its declaration.
    pub surprised: bool,
}

/// What a probe found a location can do (ARCHITECTURE §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ProbeSummary {
    /// The location probed.
    pub location_id: i64,
    /// What it can do: the declaration, corrected by what was seen.
    pub abilities: LocationAbilities,
    /// Each finding.
    pub lines: Vec<ProbeLine>,
    /// Anything else worth showing, such as name rules that were
    /// tightened.
    pub notes: Vec<String>,
}

impl ProbeSummary {
    fn new(location_id: i64, report: &ProbeReport) -> Self {
        Self {
            location_id,
            abilities: report.abilities.into(),
            lines: report
                .checks
                .iter()
                .filter_map(|check| {
                    Some(ProbeLine {
                        ability: StoreAbility::from_store(check.ability)?,
                        declared: check.declared,
                        finding: match check.outcome {
                            ProbeOutcome::Present => ProbeFinding::Present,
                            ProbeOutcome::Absent => ProbeFinding::Absent,
                            _ => ProbeFinding::Untested,
                        },
                        note: check.note.clone(),
                        surprised: check.surprised(),
                    })
                })
                .collect(),
            notes: report.notes.clone(),
        }
    }
}

job_handle!(
    /// A probe in progress: cancel it, or wait for what it found.
    ProbeRun => ProbeSummary
);

/// Space used and free at a location, in bytes. `None` where the store
/// does not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct StorageUsage {
    /// Bytes in use.
    pub used: Option<u64>,
    /// Bytes the location can still take.
    pub available: Option<u64>,
    /// The store's total size.
    pub total: Option<u64>,
}

impl Shared {
    /// The space of the store where `path` of a location is.
    async fn usage_at(&self, id: i64, path: &str) -> Result<ferry_store::Usage, FerryError> {
        #[cfg(feature = "smb")]
        if self.is_all_shares_top(id) {
            let path = rel_path(path)?;
            let as_of = self.registry.changes();
            let location = self.db.location(LocationId(id))?;
            if let (Some(share), Some(connection)) =
                (path.segments().next(), location.connection_id)
            {
                let connection = self.db.connection(connection)?;
                if let crate::connections::ConnectionSettings::Smb { smb } =
                    crate::backends::settings_of(&connection)?
                {
                    let secret = self.connection_secret(&connection).await?;
                    let server = self.smb_server(connection.id.0, &smb, secret, as_of)?;
                    let side = server.share_store(share, ferry_store::RelPath::root());
                    return Ok(ferry_store::Store::usage(&side).await?);
                }
            }
        }
        let _ = path;
        Ok(self.store(id).await?.usage().await?)
    }

    /// Probes a location and keeps what was found with it.
    pub(crate) async fn probe_location(&self, id: i64) -> Result<ProbeSummary, FerryError> {
        let store = self.store(id).await?;
        let report = store.probe().await?;
        self.db.set_location_abilities(
            LocationId(id),
            &abilities::to_json(&report.abilities),
            now_ms(),
        )?;
        // The live store still declares the old abilities: build it again
        // on next use.
        self.registry.rebuild_location(id);
        Ok(ProbeSummary::new(id, &report))
    }

    async fn add_location(&self, draft: LocationDraft) -> Result<LocationRecord, FerryError> {
        self.ensure_running()?;
        let name = draft.name.trim().to_owned();
        if name.is_empty() {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "location.name.empty")
                    .with_message("a location needs a name"),
            );
        }
        let mut spec = match draft.connection_id {
            None => {
                let path = draft.path.clone();
                let create = draft.create_folder;
                joined(
                    tokio::task::spawn_blocking(move || check_device_folder(&path, create)).await,
                )?;
                LocationSpec::device(name, draft.path.clone())
            }
            Some(connection) => {
                // Refuse a connection that is not there before anything is
                // written, with the connection's own error.
                self.db.connection(ConnectionId(connection))?;
                let root = rel_path(&draft.path)?;
                LocationSpec::remote(name, ConnectionId(connection), root.as_str())
            }
        };
        spec.bookmark = draft.bookmark.clone();
        let created = self.db.create_location(&spec, now_ms())?;
        if draft.probe
            && let Err(error) = self.probe_location(created.id.0).await
        {
            // A location that cannot be reached while it is being added
            // is not added: the user is looking at the form and can fix
            // it. `probe: false` is the way to add one for later.
            self.registry.forget_location(created.id.0);
            let _ = self.db.delete_location(created.id);
            return Err(error);
        }
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
        Ok(LocationRecord::from(&self.db.location(created.id)?))
    }

    async fn remove_location(&self, id: i64) -> Result<(), FerryError> {
        self.ensure_running()?;
        let location = self.db.location(LocationId(id))?;
        // Before the vault's own refusal: a sync's folder inside a vault
        // is this, and "remove the vault instead" would be wrong advice.
        self.refuse_hidden_location(&location)?;
        if location.kind == ferry_db::LocationKind::Vault {
            return Err(FerryError::new(ErrorKind::Conflict, "location.is-vault")
                .with_retryable(false)
                .with_message("this is the inside of a vault: remove the vault instead"));
        }
        // A folder of it that is a sync's side holds it too (SPEC §6.21).
        let folders = self.db.sub_locations(location.id)?;
        let mut in_use = !self.db.location_use(location.id)?.deletable();
        for folder in &folders {
            in_use |= !self.db.location_use(folder.id)?.deletable();
        }
        if in_use {
            return Err(FerryError::new(ErrorKind::Conflict, "location.in-use")
                .with_retryable(false)
                .with_message("a sync or a vault still uses this location"));
        }
        // A repository in it goes with it, and so does its token.
        let mut repos = 0;
        for place in std::iter::once(location.id).chain(folders.iter().map(|folder| folder.id)) {
            if let Some(repo) = self.db.repo_at(place)? {
                self.forget_repo_token(&repo).await?;
                repos += 1;
            }
        }
        // Its unused sync folders go with it, by the database's own rule.
        self.db.delete_location(location.id)?;
        if repos > 0 {
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Repositories,
            });
        }
        for gone in std::iter::once(id).chain(folders.iter().map(|folder| folder.id.0)) {
            self.registry.forget_location(gone);
            self.listings.forget_location(gone);
            self.stop_playing(gone);
        }
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
        Ok(())
    }
}

/// How long a sync folder that no sync uses is left alone: long enough
/// for the form that made it to be saved.
const UNUSED_FOLDER_GRACE_MS: i64 = 60 * 60 * 1000;

impl Shared {
    /// A folder inside a location as a location a sync can have as a
    /// side (SPEC §6.21): the one there already is, or a new, hidden one.
    pub(crate) async fn add_sync_folder(
        &self,
        location_id: i64,
        path: &str,
        create_folder: bool,
    ) -> Result<LocationRecord, FerryError> {
        self.ensure_running()?;
        let mut parent = self.db.location(LocationId(location_id))?;
        let mut path = rel_path(path)?;
        // A folder of a folder is a folder of the place they are both in.
        if let (Some(above), Some(at)) = (parent.parent_location_id, parent.parent_path.clone()) {
            path = rel_path(&at)?.join_path(&path);
            parent = self.db.location(above)?;
        }
        if path.is_root() {
            return Ok(LocationRecord::from(&parent));
        }
        if let Some(existing) = self
            .db
            .sub_locations(parent.id)?
            .iter()
            .find(|folder| folder.parent_path.as_deref() == Some(path.as_str()))
        {
            return Ok(LocationRecord::from(existing));
        }

        // The folder is there, or is made, before anything is written.
        let store = self.store(parent.id.0).await?;
        match store.stat(&path).await {
            Ok(found) if found.is_folder() => {}
            Ok(_) => {
                return Err(
                    FerryError::new(ErrorKind::Conflict, "location.path.not-a-folder")
                        .with_retryable(false)
                        .with_path(path.as_str())
                        .with_message("a sync joins folders, and this is not a folder"),
                );
            }
            Err(error) if error.is_not_found() && create_folder => {
                store.create_dir(&path).await?;
            }
            Err(error) => return Err(error.into()),
        }

        let name = format!("{}/{}", parent.name, path.as_str());
        let spec = match parent.kind {
            ferry_db::LocationKind::Device => LocationSpec::device(
                name,
                Path::new(&parent.root_path)
                    .join(path.as_str())
                    .to_string_lossy()
                    .into_owned(),
            ),
            ferry_db::LocationKind::Remote => {
                let connection = parent.connection_id.ok_or_else(|| {
                    FerryError::internal(
                        "location.connection.missing",
                        "a location on a server names no connection",
                    )
                })?;
                let root = rel_path(&parent.root_path)?.join_path(&path);
                LocationSpec::remote(name, connection, root.as_str())
            }
            ferry_db::LocationKind::Vault => {
                let vault = parent.vault_id.ok_or_else(|| {
                    FerryError::internal(
                        "location.vault.missing",
                        "a vault location names no vault",
                    )
                })?;
                // The folder's path inside the vault: the registry opens
                // it as that folder of the vault's own store.
                let mut spec = LocationSpec::vault(name, vault);
                spec.root_path = path.as_str().to_owned();
                spec
            }
            ferry_db::LocationKind::ICloud => {
                return Err(crate::backends::not_built("iCloud Drive"));
            }
        };
        let created = self
            .db
            .create_sub_location(parent.id, path.as_str(), &spec, now_ms())?;
        if self.is_all_shares_top(parent.id.0) {
            // A folder of a share, under the top of all of a server's
            // shares (SPEC §8.11). The top declares only what is true of
            // every share; this folder's share is tested by itself: it
            // may be read-only, or tell names apart by case, where
            // another is not. A share that cannot be tested now is not
            // one a sync should be set up on.
            if let Err(error) = self.probe_location(created.id.0).await {
                self.registry.forget_location(created.id.0);
                let _ = self.db.delete_location(created.id);
                return Err(error);
            }
        } else if let Some(abilities) = &parent.abilities {
            // It can do what its parent can: the same store, a folder
            // down.
            self.db
                .set_location_abilities(created.id, abilities, now_ms())?;
        }
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
        Ok(LocationRecord::from(&self.db.location(created.id)?))
    }

    /// Removes the sync folders that no sync uses any more. `all`: also
    /// the ones made within the hour, which a form may still be about to
    /// use. Returns how many went.
    pub(crate) fn sweep_sync_folders(&self, all: bool) -> u32 {
        let Ok(locations) = self.db.locations() else {
            return 0;
        };
        let now = now_ms();
        let mut gone = 0;
        for folder in locations
            .iter()
            .filter(|location| location.hidden && location.parent_location_id.is_some())
        {
            if !all && now - folder.created_at < UNUSED_FOLDER_GRACE_MS {
                continue;
            }
            let unused = self
                .db
                .location_use(folder.id)
                // A repository is not in the way of removing its location,
                // but a folder that holds one is in use (SPEC §11).
                .is_ok_and(|uses| uses.deletable() && uses.repos == 0);
            if unused && self.db.delete_location(folder.id).is_ok() {
                self.registry.forget_location(folder.id.0);
                self.listings.forget_location(folder.id.0);
                gone += 1;
            }
        }
        gone
    }
}

/// Checks that a device location's folder is one, making it when asked.
pub(crate) fn check_device_folder(path: &str, create: bool) -> Result<(), FerryError> {
    let folder = Path::new(path);
    if !folder.is_absolute() {
        return Err(
            FerryError::new(ErrorKind::Unsupported, "location.path.relative")
                .with_path(path)
                .with_message("a device folder is named by its full path"),
        );
    }
    if create {
        std::fs::create_dir_all(folder)
            .map_err(|error| FerryError::from_io("location.folder.create", folder, &error))?;
    }
    match std::fs::metadata(folder) {
        Ok(found) if found.is_dir() => Ok(()),
        Ok(_) => Err(
            FerryError::new(ErrorKind::Conflict, "location.path.not-a-folder")
                .with_retryable(false)
                .with_path(path),
        ),
        Err(error) => Err(FerryError::from_io(
            "location.folder.missing",
            folder,
            &error,
        )),
    }
}

#[uniffi::export]
impl Core {
    /// Every location, by name, the insides of vaults included. A short
    /// list: not paged.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn locations(&self) -> Result<Vec<LocationRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(shared
                .db
                .locations()?
                .iter()
                .map(LocationRecord::from)
                .collect())
        })
        .await
    }

    /// One location.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is none with this ID.
    pub async fn location(&self, id: i64) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(LocationRecord::from(&shared.db.location(LocationId(id))?))
        })
        .await
    }

    /// Adds a location and, unless the draft says not to, probes it.
    ///
    /// # Errors
    ///
    /// `Unsupported` with a `location.*` code for a draft that is missing
    /// something; `NotFound` for a device folder or a connection that does
    /// not exist; whatever the probe meets when the location cannot be
    /// reached, in which case nothing is added.
    pub async fn add_location(&self, draft: LocationDraft) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.add_location(draft).await }).await
    }

    /// A folder inside a location, as something a sync can have as a
    /// side (SPEC §6.21): returns a location whose root is that folder.
    /// Its `id` goes where a location's ID goes in a `SyncDraft` or
    /// [`Core::add_sync_target`]. Any location will do as the parent: a
    /// device folder, a folder on a connection, the inside of a vault.
    ///
    /// The location returned is `hidden`: it is not a place the user
    /// added, the lists of places leave it out, and a side that names it
    /// is shown as its parent with `parent_path` after it. Asking again
    /// for the same folder returns the same location. For the root of a
    /// location (an empty path) the location itself is returned.
    ///
    /// `create_folder`: make the folder when it is not there. Nothing
    /// else is written to the store, and the location is not probed: it
    /// can do what its parent can.
    ///
    /// One that no sync uses is removed again by itself: when a sync or a
    /// target is removed, and when the core starts.
    ///
    /// # Errors
    ///
    /// `NotFound` when the location or (without `create_folder`) the
    /// folder is not there; `Conflict`, code `location.path.not-a-folder`,
    /// when a file has the name; `Locked` inside a locked vault; the
    /// store's own when it cannot be reached.
    pub async fn add_sync_folder(
        &self,
        location_id: i64,
        path: String,
        create_folder: bool,
    ) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .add_sync_folder(location_id, &path, create_folder)
                .await
        })
        .await
    }

    /// The folders of a location that syncs have as sides: its hidden
    /// locations, by path (SPEC §6.21). For showing, beside a location,
    /// what syncs reach into it.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_folders(&self, location_id: i64) -> Result<Vec<LocationRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(shared
                .db
                .sub_locations(LocationId(location_id))?
                .iter()
                .map(LocationRecord::from)
                .collect())
        })
        .await
    }

    /// Renames a location. Nothing on the store changes.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `location.name.empty`; `Conflict`,
    /// code `location.hidden`, for a folder Ferry keeps for a sync's side
    /// (SPEC §6.21), which has no name of its own to change.
    pub async fn rename_location(
        &self,
        id: i64,
        name: String,
    ) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let name = name.trim().to_owned();
            if name.is_empty() {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "location.name.empty")
                        .with_message("a location needs a name"),
                );
            }
            let existing = shared.db.location(LocationId(id))?;
            shared.refuse_hidden_location(&existing)?;
            let mut spec = existing.spec.clone();
            spec.name = name;
            let updated = shared.db.update_location(existing.id, &spec, now_ms())?;
            shared.bus.emit(Event::DefinitionsChanged {
                what: Definition::Locations,
            });
            Ok(LocationRecord::from(&updated))
        })
        .await
    }

    /// What still depends on a location.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn location_use(&self, id: i64) -> Result<LocationUse, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.db.location(LocationId(id))?;
            let mut found = shared.db.location_use(LocationId(id))?;
            // A sync whose side is a folder of it uses it too (SPEC §6.21).
            for folder in shared.db.sub_locations(LocationId(id))? {
                let uses = shared.db.location_use(folder.id)?;
                found.syncs_as_hub += uses.syncs_as_hub;
                found.sync_targets += uses.sync_targets;
            }
            Ok(LocationUse {
                syncs_as_hub: found.syncs_as_hub,
                sync_targets: found.sync_targets,
                vaults: found.vaults,
                shares: found.shares,
                repos: found.repos,
                favourites: found.favourites,
                removable: found.deletable(),
            })
        })
        .await
    }

    /// Removes a location. No file is touched. Its favourites, recents,
    /// cached listings and shares go with it (ARCHITECTURE §8).
    ///
    /// # Errors
    ///
    /// `Conflict`, code `location.in-use`, while a sync or a vault uses it;
    /// `Conflict`, code `location.is-vault`, for the inside of a vault;
    /// `Conflict`, code `location.hidden`, for a folder Ferry keeps for a
    /// sync's side (SPEC §6.21): it goes when the sync that uses it is
    /// changed or removed, and by itself when none does.
    pub async fn remove_location(&self, id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.remove_location(id).await }).await
    }

    /// Probes a location again and keeps what was found
    /// (ARCHITECTURE §6.3). The probe works in a scratch folder at the
    /// root, which it removes, and touches nothing else.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`, once the core has stopped. What the
    /// probe itself meets comes from the handle's `wait()`.
    pub fn probe_location(&self, id: i64) -> Result<Arc<ProbeRun>, FerryError> {
        self.shared.ensure_running()?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job: JobContext| async move {
                let summary = job.until_cancelled(core.probe_location(id)).await?;
                core.bus.emit(Event::DefinitionsChanged {
                    what: Definition::Locations,
                });
                Ok(summary)
            },
        )?;
        Ok(ProbeRun::new(job))
    }

    /// How much space the store has where `path` is. The same as
    /// [`location_usage`](Self::location_usage) everywhere but on an SMB
    /// connection to all of a server's shares (SPEC §8.11), where space
    /// belongs to a share: there `path` says which, and the top itself
    /// has no answer.
    ///
    /// # Errors
    ///
    /// As [`location_usage`](Self::location_usage).
    pub async fn location_usage_at(
        &self,
        id: i64,
        path: String,
    ) -> Result<StorageUsage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let usage = shared.usage_at(id, &path).await?;
            Ok(StorageUsage {
                used: usage.used,
                available: usage.available,
                total: usage.total,
            })
        })
        .await
    }

    /// Space used and free at a location.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `store.unsupported.missing_ability`, where the
    /// store does not report usage.
    pub async fn location_usage(&self, id: i64) -> Result<StorageUsage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let usage = shared.store(id).await?.usage().await?;
            Ok(StorageUsage {
                used: usage.used,
                available: usage.available,
                total: usage.total,
            })
        })
        .await
    }
}

#[cfg(test)]
mod folder_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::testing::{device_draft, started};

    #[test]
    fn a_device_folder_is_added_probed_and_listed() {
        let (core, dir) = started();
        let folder = dir.path().join("files");
        let result = runtime::block_on(async {
            let added = core
                .add_location(device_draft("Files", &folder, true))
                .await?;
            let listed = core.locations().await?;
            let usage = core.location_usage(added.id).await;
            Ok((added, listed, usage))
        });
        let (added, listed, usage) = result.unwrap();
        assert!(folder.is_dir(), "the folder was created");
        assert_eq!(added.kind, LocationKind::Device);
        assert_eq!(listed, vec![added.clone()]);
        let abilities = added.abilities.expect("a probed location has abilities");
        assert!(abilities.is_writable());
        assert!(added.probed_ms.is_some());
        // The probe cleans up after itself.
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
        assert!(left.is_empty(), "the probe left {left:?}");
        if cfg!(unix) {
            assert!(usage.unwrap().available.is_some());
        }
    }

    #[test]
    fn a_folder_that_is_not_there_is_not_added() {
        let (core, dir) = started();
        let missing = dir.path().join("nowhere");
        let result = runtime::block_on(async {
            let error = core
                .add_location(device_draft("Gone", &missing, false))
                .await
                .unwrap_err();
            Ok((error, core.locations().await?))
        });
        let (error, listed) = result.unwrap();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        assert_eq!(error.detail().code, "location.folder.missing");
        assert!(listed.is_empty());
    }

    #[test]
    fn drafts_are_checked_before_anything_is_written() {
        let (core, dir) = started();
        let file = dir.path().join("a-file");
        std::fs::write(&file, b"x").unwrap();
        let codes = runtime::block_on(async {
            let mut relative = device_draft("Rel", &file, false);
            relative.path = "some/where".into();
            let mut nameless = device_draft(" ", &file, false);
            nameless.path = dir.path().to_string_lossy().into_owned();
            let mut remote = device_draft("Remote", &file, false);
            remote.connection_id = Some(42);
            Ok([
                core.add_location(relative).await.unwrap_err(),
                core.add_location(nameless).await.unwrap_err(),
                core.add_location(device_draft("File", &file, false))
                    .await
                    .unwrap_err(),
                core.add_location(remote).await.unwrap_err(),
            ]
            .map(|error| error.detail().code))
        })
        .unwrap();
        assert_eq!(
            codes,
            [
                "location.path.relative",
                "location.name.empty",
                "location.path.not-a-folder",
                "db.not-found",
            ]
        );
    }

    #[test]
    fn a_location_is_renamed_and_removed() {
        let (core, dir) = started();
        let recorder = Arc::new(crate::events::testing::Recorder::default());
        let result = runtime::block_on(async {
            let _subscription = core.subscribe(recorder.clone())?;
            let added = core
                .add_location(device_draft("Files", dir.path(), false))
                .await?;
            let renamed = core.rename_location(added.id, "Papers".into()).await?;
            let usage = core.location_use(added.id).await?;
            core.remove_location(added.id).await?;
            let gone = core.location(added.id).await.unwrap_err();
            core.stop().await;
            Ok((renamed, usage, gone))
        });
        let (renamed, usage, gone) = result.unwrap();
        assert_eq!(renamed.name, "Papers");
        assert!(usage.removable);
        assert_eq!(gone.kind(), ErrorKind::NotFound);
        let changes = recorder
            .events()
            .into_iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::DefinitionsChanged {
                        what: Definition::Locations
                    }
                )
            })
            .count();
        assert_eq!(changes, 3, "added, renamed, removed");
    }

    #[test]
    fn a_probe_is_a_run_that_reports_each_ability() {
        let (core, dir) = started();
        let result = runtime::block_on(async {
            let mut draft = device_draft("Files", dir.path(), false);
            draft.probe = false;
            let added = core.add_location(draft).await?;
            assert!(added.abilities.is_none(), "not probed yet");
            let summary = core.probe_location(added.id)?.wait().await?;
            Ok((summary, core.location(added.id).await?))
        });
        let (summary, after) = result.unwrap();
        assert!(!summary.lines.is_empty());
        assert!(summary.abilities.has(StoreAbility::Write));
        assert_eq!(after.abilities, Some(summary.abilities));
    }
}
