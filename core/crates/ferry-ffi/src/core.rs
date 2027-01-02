//! The core's lifecycle: start with the app's folders, stop, report the
//! environment, report app lock and unlock, subscribe to events
//! (ARCHITECTURE §9.2, "Lifecycle").

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::convert::{joined, now_ms};
use crate::diagnostics::{self, SelfTestOptions, SelfTestRun};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Bus, Event, EventListener, EventSubscription};
use crate::files::Listings;
use crate::registry::Registry;
use crate::runtime;
use crate::services::Services;
use crate::vaults::{self, LockReason};

/// The database's file name inside the support folder (ARCHITECTURE §8).
pub(crate) const DATABASE_FILE: &str = "ferry.db";

/// The folder of working copies inside the support folder (SPEC §9.3). The
/// app leaves it out of the device's backup.
const WORKING_FOLDER: &str = "Working";

/// The app's own folders (ARCHITECTURE §10.1), as absolute paths. The core
/// creates any that do not exist yet.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CoreConfig {
    /// The user's files: shown in the Files app under On My iPhone. Backed
    /// up, never purged. The default target of every sync ("In Ferry").
    pub documents_dir: String,
    /// The app's own data: the database, settings, "Private in Ferry"
    /// targets. Backed up, never purged, not shown to other apps.
    pub support_dir: String,
    /// Anything that can be rebuilt, such as thumbnails. The system may
    /// purge it.
    pub caches_dir: String,
    /// Scratch space for partial transfers. Cleared while the app is closed.
    pub temp_dir: String,
}

impl CoreConfig {
    /// The folders with the name used in error codes, in a fixed order.
    pub(crate) fn folders(&self) -> [(&'static str, &Path); 4] {
        [
            ("documents", Path::new(&self.documents_dir)),
            ("support", Path::new(&self.support_dir)),
            ("caches", Path::new(&self.caches_dir)),
            ("temp", Path::new(&self.temp_dir)),
        ]
    }
}

/// The kind of network the device is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum NetworkKind {
    /// Not yet reported by the app.
    #[default]
    Unknown,
    /// No network.
    Offline,
    /// Wi-Fi.
    Wifi,
    /// Mobile data.
    Cellular,
    /// A cable.
    Wired,
    /// Something else, such as a personal hotspot the system does not name.
    Other,
}

/// The device's circumstances, pushed by the app whenever they change
/// (ARCHITECTURE §9.3, "Environment"). Sync conditions are decided from
/// this (SPEC §5.4).
///
/// Not called `Environment`: that name is SwiftUI's, and a type of the same
/// name here would make `@Environment` ambiguous in every view.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct DeviceEnvironment {
    /// The kind of network.
    pub network: NetworkKind,
    /// The Wi-Fi network's name, when the app may read it (SPEC §19.3).
    pub wifi_name: Option<String>,
    /// Whether the device is charging or full.
    pub on_power: bool,
    /// Whether Low Power Mode, or battery saver, is on.
    pub low_power_mode: bool,
    /// This device's Tailscale addresses, when Tailscale is up (SPEC §8.8).
    pub tailscale_addresses: Vec<String>,
    /// Free space on the device in bytes, when known.
    pub free_space_bytes: Option<u64>,
}

/// What starting the core found and did (ARCHITECTURE §8): the database
/// opened or made, migrated, and tidied after whatever ended the last
/// process.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, uniffi::Record)]
pub struct StartReport {
    /// Whether the database was made by this start.
    pub database_created: bool,
    /// The schema number found in the file: 0 for a new one.
    pub schema_before: u32,
    /// The schema number now.
    pub schema_now: u32,
    /// The copies of the database taken before migrations, oldest first.
    pub migration_backups: Vec<String>,
    /// Sync runs that were still open, now ended as failed with the code
    /// `interrupted`. The next run of each simply plans again (SPEC §7).
    pub interrupted_runs: u32,
    /// Manual transfers that were running, now marked interrupted.
    pub interrupted_transfers: u32,
    /// Rows removed by retention (ARCHITECTURE §8).
    pub pruned_rows: u64,
}

/// Knobs that are not settings. The apps never set these; tests and the
/// command-line tool do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    /// How often unlocked vaults are checked for having sat idle
    /// (SPEC §10.5).
    pub vault_idle_check: Duration,
    /// How many syncs run at once (SPEC §6.12, §28.6).
    pub max_runs: usize,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            vault_idle_check: Duration::from_secs(5),
            max_runs: 2,
        }
    }
}

/// What a running core holds. Shared with the tasks it starts.
#[derive(Debug)]
pub(crate) struct Shared {
    /// This, for the tasks it starts from a method that has only `&self`.
    pub(crate) this: std::sync::Weak<Shared>,
    pub(crate) config: CoreConfig,
    /// How many syncs run at once.
    pub(crate) max_runs: usize,
    pub(crate) services: Services,
    pub(crate) bus: Bus,
    /// The database (ARCHITECTURE §8). Cloned freely; calls block briefly.
    pub(crate) db: ferry_db::Db,
    /// Live stores and unlocked vaults, by location.
    pub(crate) registry: Registry,
    /// Folder listings kept for a moment, so paging does not list twice.
    pub(crate) listings: Listings,
    /// Where documents inside vaults were left, until a vault locks.
    pub(crate) vault_reading: crate::reading::VaultReading,
    /// The loopback player (SPEC §9.5). Listens only while something is
    /// registered.
    pub(crate) player: ferry_serve::LoopbackPlayer,
    /// The transfer queue and what Browse needs (`ferry-ops`).
    pub(crate) ops: ferry_ops::Ops,
    /// Opens in progress and decrypted files to wipe (`working.rs`).
    pub(crate) working: crate::working::Working,
    /// The sync engine and what is kept beside it (`syncs.rs`).
    pub(crate) syncs: crate::syncs::Syncs,
    /// Google Drive sign-ins and connections (`drive.rs`).
    pub(crate) drive: crate::drive::Drive,
    /// What the app does for folders in iCloud Drive (`cloud.rs`).
    pub(crate) cloud: crate::cloud::Cloud,
    pub(crate) start: StartReport,
    /// Cancelled when the core stops; every job's token is its child.
    pub(crate) root: CancellationToken,
    /// Every task the core starts, so stopping can wait for them.
    pub(crate) tasks: TaskTracker,
    pub(crate) environment: Mutex<DeviceEnvironment>,
    pub(crate) app_locked: AtomicBool,
    /// The app shows the question of a large transfer on mobile data
    /// ([`Core::ask_before_large_transfers`]).
    pub(crate) asks_first: AtomicBool,
    /// The terminals that are open (`ssh`).
    pub(crate) terminals: crate::ssh::terminal::Terminals,
    /// What is kept for repositories (`git`).
    pub(crate) git: crate::git::State,
    pub(crate) backup: crate::backup::State,
    /// What is kept for unattended sync (`background.rs`).
    pub(crate) background: crate::background::Background,
    /// What this process knows about the Ferry PIN (`pin.rs`).
    pub(crate) pin: crate::pin::PinGuard,
    /// The log (`log.rs`).
    pub(crate) log: crate::log::Log,
    /// The system's transfer session (`system_transfers.rs`).
    pub(crate) handed: crate::system_transfers::Handed,
}

impl Shared {
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`, once the core has stopped.
    pub(crate) fn ensure_running(&self) -> Result<(), FerryError> {
        if self.root.is_cancelled() {
            Err(FerryError::internal("core.stopped", "the core has stopped"))
        } else {
            Ok(())
        }
    }
}

/// The running core. The app starts one at launch and keeps it.
#[derive(Debug, uniffi::Object)]
pub struct Core {
    pub(crate) shared: Arc<Shared>,
}

impl Drop for Core {
    /// A core that is dropped without [`stop`](Core::stop) still winds its
    /// tasks down and drops every vault's keys.
    fn drop(&mut self) {
        self.shared.root.cancel();
        self.shared.registry.lock_all();
        self.shared.player.revoke_all();
    }
}

impl Core {
    /// As [`start`](Self::start), with the knobs tests need.
    ///
    /// # Errors
    ///
    /// As [`start`](Self::start).
    pub async fn start_with(
        config: CoreConfig,
        services: Services,
        tuning: Tuning,
    ) -> Result<Arc<Self>, FerryError> {
        runtime::run(async move {
            let folders: Vec<(&'static str, PathBuf)> = config
                .folders()
                .into_iter()
                .map(|(name, path)| (name, path.to_owned()))
                .collect();
            let database = Path::new(&config.support_dir).join(DATABASE_FILE);
            let opened = tokio::task::spawn_blocking(move || {
                folders
                    .iter()
                    .try_for_each(|(name, path)| prepare_folder(name, path))?;
                open_database(&database)
            })
            .await;
            let (db, start) = joined(opened)?;
            // Before anything opens a location: the app's container may
            // have moved since the last start (`relocate.rs`).
            crate::relocate::follow_the_container(&db, &config)?;
            #[cfg(feature = "drive")]
            crate::drive::settle_cut_short(&db)?;
            // Thumbnails can be made again, and what is decrypted or
            // unpacked to look at must not last: they live with the caches.
            // Working copies hold what a person changed, and do not.
            let ops_caches = Path::new(&config.caches_dir).join("ops");
            let ops_config = ferry_ops::Config {
                work_dir: Path::new(&config.support_dir).join(WORKING_FOLDER),
                // Until 0.13.0 every working copy was here.
                scratch_dir: ops_caches.join("working"),
                ..ferry_ops::Config::new(ops_caches)
            };
            // Every secret that passes is shown to the log's scrubber, so
            // that none can be written (`log.rs`).
            let scrubber = Arc::new(crate::log::Scrubber::default());
            let services = Services {
                secrets: Arc::new(crate::log::WatchedSecrets {
                    inner: services.secrets,
                    scrubber: Arc::clone(&scrubber),
                }),
                ..services
            };
            let log = crate::log::Log::new(Path::new(&config.support_dir), scrubber);
            let shared = Arc::new_cyclic(|weak| Shared {
                this: weak.clone(),
                ops: ferry_ops::Ops::new(
                    db.clone(),
                    Arc::new(crate::ops::CoreStores(weak.clone())),
                    ops_config,
                ),
                working: crate::working::Working::default(),
                syncs: crate::syncs::Syncs::default(),
                drive: crate::drive::Drive::default(),
                cloud: crate::cloud::Cloud::default(),
                config,
                max_runs: tuning.max_runs,
                services,
                bus: Bus::new(),
                db,
                registry: Registry::default(),
                listings: Listings::default(),
                vault_reading: crate::reading::VaultReading::default(),
                player: ferry_serve::LoopbackPlayer::new(ferry_serve::PlayerConfig::default()),
                start,
                root: CancellationToken::new(),
                tasks: TaskTracker::new(),
                environment: Mutex::new(DeviceEnvironment::default()),
                terminals: crate::ssh::terminal::Terminals::default(),
                app_locked: AtomicBool::new(false),
                asks_first: AtomicBool::new(false),
                git: crate::git::State::default(),
                backup: crate::backup::State::default(),
                background: crate::background::Background::default(),
                pin: crate::pin::PinGuard::default(),
                log,
                handed: crate::system_transfers::Handed::default(),
            });
            crate::log::follow_events(&shared)?;
            crate::log::info(
                &shared,
                "core",
                &format!(
                    "started: {}, schema {} (was {}), {} runs and {} transfers found interrupted",
                    crate::build_info::BuildInfo::current().summary(),
                    shared.start.schema_now,
                    shared.start.schema_before,
                    shared.start.interrupted_runs,
                    shared.start.interrupted_transfers,
                ),
            );
            vaults::spawn_idle_watch(&shared, tuning.vault_idle_check)?;
            // Before the queue starts, so that its first job is as wide
            // as the person chose.
            shared.follow_network();
            crate::ops::start(&shared)?;
            // Sync folders that no sync came to use (SPEC §6.21).
            shared.sweep_sync_folders(true);
            // A clone that was whole and not yet listed (SPEC §11.1). Not
            // waited for: the secret store may not answer yet.
            let core = Arc::clone(&shared);
            shared.tasks.spawn(async move {
                // And what a restore that was cut off left there (SPEC §13).
                core.finish_restores().await;
                core.finish_clones().await;
            });
            Ok(Arc::new(Self { shared }))
        })
        .await
    }

    /// The database, for the crates of the core that the command-line
    /// tool's tests look into. Not part of the boundary.
    #[doc(hidden)]
    #[must_use]
    pub fn database(&self) -> &ferry_db::Db {
        &self.shared.db
    }
}

/// Opens the database, migrating it if need be, and tidies up after
/// whatever ended the last process (ARCHITECTURE §8).
fn open_database(path: &Path) -> Result<(ferry_db::Db, StartReport), FerryError> {
    let db = ferry_db::Db::open(path)?;
    let now = now_ms();
    let opened = db.open_report().clone();
    // A run still open belongs to a process that is gone: end it, so the
    // next run plans again from the snapshot (SPEC §6.6, promise P4).
    let interrupted_runs = db.close_interrupted_runs(now)?.len();
    let interrupted_transfers = db.interrupt_running_transfers()?;
    let pruned = db.prune(now)?;
    let pruned_rows = pruned.run_items
        + pruned.runs
        + pruned.conflicts
        + pruned.listings
        + pruned.server_log_rows
        + pruned.recents
        + pruned.transfers;
    let report = StartReport {
        database_created: opened.created,
        schema_before: opened.schema_before,
        schema_now: opened.schema_now,
        migration_backups: opened
            .backups
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect(),
        interrupted_runs: u32::try_from(interrupted_runs).unwrap_or(u32::MAX),
        interrupted_transfers: u32::try_from(interrupted_transfers).unwrap_or(u32::MAX),
        pruned_rows,
    };
    Ok((db, report))
}

#[uniffi::export]
impl Core {
    /// Starts the core with the app's folders and services.
    ///
    /// Creates the folders that do not exist and checks each is a
    /// directory. Opens the database, `ferry.db` in the support folder,
    /// migrating it when this build is newer; ends the runs and transfers
    /// that the last process left open; applies retention
    /// (ARCHITECTURE §8). [`start_report`](Self::start_report) says what
    /// was found.
    ///
    /// # Errors
    ///
    /// `Permission`, `Quota` or `NotFound` with the folder's path when a
    /// folder cannot be created; `Internal` for a path that is not
    /// absolute; `Unsupported`, code `db.schema.too-new`, for a database
    /// written by a newer build, which is left untouched.
    #[uniffi::constructor]
    pub async fn start(config: CoreConfig, services: Services) -> Result<Arc<Self>, FerryError> {
        Self::start_with(config, services, Tuning::default()).await
    }

    /// Stops the core: cancels every run, waits for each to wind down
    /// cleanly, locks every vault and drops every live connection, tells
    /// listeners with [`Event::Stopped`] and ends the stream.
    /// Safe to call more than once. Calls made afterwards fail with
    /// `Internal`, code `core.stopped`.
    pub async fn stop(&self) {
        let shared = Arc::clone(&self.shared);
        // The result is `()` either way; stopping cannot usefully fail.
        let _ = runtime::run(async move {
            if !shared.root.is_cancelled() {
                crate::log::info(&shared, "core", "stopping");
            }
            shared.root.cancel();
            // Keys go first: a transfer still winding down ends at its
            // next chunk with `Locked` or `Cancelled`, never with a key.
            for vault_id in shared.registry.lock_all() {
                shared.bus.emit(Event::VaultLocked {
                    vault_id,
                    reason: LockReason::Stopped,
                });
            }
            shared.listings.clear();
            shared.vault_reading.clear();
            shared.player.stop().await;
            // Jobs stop at their next piece and are left interrupted, to
            // be resumed (SPEC §9.2).
            shared.ops.shutdown().await;
            shared.bus.close();
            shared.tasks.close();
            shared.tasks.wait().await;
            shared.registry.clear();
            Ok(())
        })
        .await;
    }

    /// Whether [`stop`](Self::stop) has been called.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.shared.root.is_cancelled()
    }

    /// The folders the core was started with.
    #[must_use]
    pub fn config(&self) -> CoreConfig {
        self.shared.config.clone()
    }

    /// What starting found: the database made or migrated, and what the
    /// last process left unfinished.
    #[must_use]
    pub fn start_report(&self) -> StartReport {
        self.shared.start.clone()
    }

    /// Subscribes to the event stream. The app does this once, at launch,
    /// and fans events out itself. Does not wait: only future events are
    /// delivered, so subscribe before starting work.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`, once the core has stopped.
    pub fn subscribe(
        &self,
        listener: Arc<dyn EventListener>,
    ) -> Result<Arc<EventSubscription>, FerryError> {
        self.shared.bus.subscribe(listener, &self.shared.tasks)
    }

    /// Tells the core the device's circumstances. The app calls this
    /// whenever one of them changes. Announced as
    /// [`Event::EnvironmentChanged`], only when something really changed.
    pub fn report_environment(&self, environment: DeviceEnvironment) {
        let mut moved = false;
        let changed = {
            let mut current = self
                .shared
                .environment
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if *current == environment {
                false
            } else {
                moved = current.network != environment.network;
                *current = environment.clone();
                true
            }
        };
        if moved {
            self.shared.terminals.network_changed();
        }
        if changed {
            self.shared.follow_network();
            self.shared
                .bus
                .emit(Event::EnvironmentChanged { environment });
        }
    }

    /// The environment as last reported.
    #[must_use]
    pub fn environment(&self) -> DeviceEnvironment {
        self.shared
            .environment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Tells the core the app lock was applied or lifted (SPEC §14.3).
    /// Applying it locks every vault at once (SPEC §10.5); a vault whose
    /// password is kept for unattended runs unlocks itself again when a
    /// background run next needs it.
    pub fn report_app_lock(&self, locked: bool) {
        if self.shared.app_locked.swap(locked, Ordering::SeqCst) != locked {
            self.shared.bus.emit(Event::AppLockChanged { locked });
            if locked {
                self.shared.listings.clear();
                self.shared.vault_reading.clear();
                // Nothing plays behind the lock (SPEC §14.3).
                self.shared.player.revoke_all();
                for vault_id in self.shared.registry.lock_all() {
                    self.shared.bus.emit(Event::VaultLocked {
                        vault_id,
                        reason: LockReason::AppLock,
                    });
                }
            }
        }
    }

    /// Whether the app is locked, as last reported.
    #[must_use]
    pub fn is_app_locked(&self) -> bool {
        self.shared.app_locked.load(Ordering::SeqCst)
    }

    /// Starts a self-test (ARCHITECTURE §9.2, "Diagnostics"): checks the
    /// runtime, the app's folders, and each service the app provided, and
    /// reports each check as [`Event::SelfTestProgress`]. Returns at once
    /// with a handle; the report comes from
    /// [`SelfTestRun::wait`](crate::SelfTestRun::wait).
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`, once the core has stopped.
    pub fn self_test(&self, options: SelfTestOptions) -> Result<Arc<SelfTestRun>, FerryError> {
        self.shared.ensure_running()?;
        diagnostics::start(&self.shared, options)
    }
}

/// Creates one of the app's folders if it is missing.
fn prepare_folder(name: &str, path: &Path) -> Result<(), FerryError> {
    let code = format!("core.folder.{name}");
    if !path.is_absolute() {
        return Err(FerryError::internal(&code, "the path is not absolute")
            .with_path(path.to_string_lossy()));
    }
    std::fs::create_dir_all(path).map_err(|error| FerryError::from_io(&code, path, &error))?;
    if !path.is_dir() {
        return Err(FerryError::new(ErrorKind::Conflict, &code)
            .with_path(path.to_string_lossy())
            .with_message("not a directory")
            .with_retryable(false));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    //! A core in a temporary folder, for this crate's tests.

    use super::*;

    /// Folders under a fresh temporary directory, and the guard that
    /// removes it.
    pub(crate) fn config() -> (CoreConfig, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let sub = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let config = CoreConfig {
            documents_dir: sub("Documents"),
            support_dir: sub("Library/Application Support"),
            caches_dir: sub("Library/Caches"),
            temp_dir: sub("tmp"),
        };
        (config, dir)
    }

    /// A started core in a fresh temporary directory, with services that
    /// keep everything in memory and a quick idle check.
    pub(crate) fn started() -> (Arc<Core>, tempfile::TempDir) {
        let (config, dir) = config();
        let tuning = Tuning {
            vault_idle_check: Duration::from_millis(50),
            ..Tuning::default()
        };
        let core = runtime::block_on(Core::start_with(config, Services::in_memory(), tuning))
            .expect("the core starts");
        (core, dir)
    }

    /// A draft for a device folder.
    pub(crate) fn device_draft(
        name: &str,
        folder: &Path,
        create: bool,
    ) -> crate::locations::LocationDraft {
        crate::locations::LocationDraft {
            name: name.to_owned(),
            connection_id: None,
            path: folder.to_string_lossy().into_owned(),
            bookmark: None,
            create_folder: create,
            probe: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::config;
    use super::*;
    use crate::events::testing::Recorder;

    #[test]
    fn starting_creates_the_folders() {
        let (config, _dir) = config();
        let core = runtime::block_on(Core::start(config.clone(), Services::in_memory()));
        let core = core.expect("the core starts");
        for (_, path) in config.folders() {
            assert!(path.is_dir(), "{} was not created", path.display());
        }
        assert_eq!(core.config(), config);
        assert!(!core.is_stopped());
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_reported_with_its_path() {
        let (mut config, dir) = config();
        let blocker = dir.path().join("a-file");
        std::fs::write(&blocker, b"").expect("write a file");
        config.caches_dir = blocker.join("Caches").to_string_lossy().into_owned();
        let error = runtime::block_on(Core::start(config.clone(), Services::in_memory()))
            .expect_err("a folder under a file cannot be created");
        assert_eq!(error.detail().code, "core.folder.caches");
        assert_eq!(error.detail().path, Some(config.caches_dir));
        assert_ne!(error.kind(), ErrorKind::Cancelled);
    }

    #[test]
    fn a_relative_folder_is_refused() {
        let (mut config, _dir) = config();
        config.temp_dir = "tmp".to_owned();
        let error = runtime::block_on(Core::start(config, Services::in_memory()))
            .expect_err("a relative path is refused");
        assert_eq!(error.kind(), ErrorKind::Internal);
        assert_eq!(error.detail().code, "core.folder.temp");
    }

    #[test]
    fn the_environment_is_announced_only_when_it_changes() {
        let (config, _dir) = config();
        let recorder = Arc::new(Recorder::default());
        let result = runtime::block_on(async {
            let core = Core::start(config, Services::in_memory()).await?;
            let _subscription = core.subscribe(recorder.clone())?;
            let wifi = DeviceEnvironment {
                network: NetworkKind::Wifi,
                wifi_name: Some("harbour".to_owned()),
                on_power: true,
                ..DeviceEnvironment::default()
            };
            core.report_environment(wifi.clone());
            core.report_environment(wifi.clone());
            core.report_app_lock(true);
            core.report_app_lock(true);
            assert_eq!(core.environment(), wifi);
            assert!(core.is_app_locked());
            core.stop().await;
            Ok(wifi)
        });
        let wifi = result.expect("the calls succeed");
        assert_eq!(
            recorder.events(),
            [
                Event::EnvironmentChanged { environment: wifi },
                Event::AppLockChanged { locked: true },
                Event::Stopped,
            ]
        );
    }

    #[test]
    fn a_stopped_core_refuses_new_work() {
        let (config, _dir) = config();
        let result = runtime::block_on(async {
            let core = Core::start(config, Services::in_memory()).await?;
            core.stop().await;
            core.stop().await;
            assert!(core.is_stopped());
            let subscribe = core.subscribe(Arc::new(Recorder::default()));
            let test = core.self_test(SelfTestOptions::default());
            Ok((subscribe.err(), test.err()))
        });
        let (subscribe, test) = result.expect("start and stop succeed");
        assert_eq!(
            subscribe.map(|e| e.detail().code),
            Some("core.stopped".into())
        );
        assert_eq!(test.map(|e| e.detail().code), Some("core.stopped".into()));
    }
}
