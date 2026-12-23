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
}

impl From<&ferry_db::Location> for LocationRecord {
    fn from(location: &ferry_db::Location) -> Self {
        Self {
            id: location.id.0,
            name: location.name.clone(),
            kind: location.kind.into(),
            connection_id: location.connection_id.map(|id| id.0),
            path: location.root_path.clone(),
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
        if location.kind == ferry_db::LocationKind::Vault {
            return Err(FerryError::new(ErrorKind::Conflict, "location.is-vault")
                .with_retryable(false)
                .with_message("this is the inside of a vault: remove the vault instead"));
        }
        if !self.db.location_use(location.id)?.deletable() {
            return Err(FerryError::new(ErrorKind::Conflict, "location.in-use")
                .with_retryable(false)
                .with_message("a sync or a vault still uses this location"));
        }
        self.db.delete_location(location.id)?;
        self.registry.forget_location(id);
        self.listings.forget_location(id);
        self.stop_playing(id);
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
        Ok(())
    }
}

/// Checks that a device location's folder is one, making it when asked.
fn check_device_folder(path: &str, create: bool) -> Result<(), FerryError> {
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

    /// Renames a location. Nothing on the store changes.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `location.name.empty`.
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
            let found = shared.db.location_use(LocationId(id))?;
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
    /// `Conflict`, code `location.is-vault`, for the inside of a vault.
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
