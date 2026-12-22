//! The core's lifecycle: start with the app's folders, stop, report the
//! environment, report app lock and unlock, subscribe to events
//! (ARCHITECTURE §9.2, "Lifecycle").

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::diagnostics::{self, SelfTestOptions, SelfTestRun};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Bus, Event, EventListener, EventSubscription};
use crate::runtime;
use crate::services::Services;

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

/// What a running core holds. Shared with the tasks it starts.
#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) config: CoreConfig,
    pub(crate) services: Services,
    pub(crate) bus: Bus,
    /// Cancelled when the core stops; every job's token is its child.
    pub(crate) root: CancellationToken,
    /// Every task the core starts, so stopping can wait for them.
    pub(crate) tasks: TaskTracker,
    environment: Mutex<DeviceEnvironment>,
    app_locked: AtomicBool,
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
    shared: Arc<Shared>,
}

#[uniffi::export]
impl Core {
    /// Starts the core with the app's folders and services.
    ///
    /// Creates the folders that do not exist and checks each is a
    /// directory. The database and the log are opened here as they arrive.
    ///
    /// # Errors
    ///
    /// `Permission`, `Quota` or `NotFound` with the folder's path when a
    /// folder cannot be created; `Internal` for a path that is not absolute.
    #[uniffi::constructor]
    pub async fn start(config: CoreConfig, services: Services) -> Result<Arc<Self>, FerryError> {
        runtime::run(async move {
            let folders: Vec<(&'static str, PathBuf)> = config
                .folders()
                .into_iter()
                .map(|(name, path)| (name, path.to_owned()))
                .collect();
            let prepared = tokio::task::spawn_blocking(move || {
                folders
                    .iter()
                    .try_for_each(|(name, path)| prepare_folder(name, path))
            })
            .await;
            match prepared {
                Ok(result) => result?,
                Err(error) => return Err(FerryError::internal("core.task.panicked", error)),
            }
            Ok(Arc::new(Self {
                shared: Arc::new(Shared {
                    config,
                    services,
                    bus: Bus::new(),
                    root: CancellationToken::new(),
                    tasks: TaskTracker::new(),
                    environment: Mutex::new(DeviceEnvironment::default()),
                    app_locked: AtomicBool::new(false),
                }),
            }))
        })
        .await
    }

    /// Stops the core: cancels every run, waits for each to wind down
    /// cleanly, tells listeners with [`Event::Stopped`] and ends the stream.
    /// Safe to call more than once. Calls made afterwards fail with
    /// `Internal`, code `core.stopped`.
    pub async fn stop(&self) {
        let shared = Arc::clone(&self.shared);
        // The result is `()` either way; stopping cannot usefully fail.
        let _ = runtime::run(async move {
            shared.root.cancel();
            shared.bus.close();
            shared.tasks.close();
            shared.tasks.wait().await;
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
        let changed = {
            let mut current = self
                .shared
                .environment
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if *current == environment {
                false
            } else {
                *current = environment.clone();
                true
            }
        };
        if changed {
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
    pub fn report_app_lock(&self, locked: bool) {
        if self.shared.app_locked.swap(locked, Ordering::SeqCst) != locked {
            self.shared.bus.emit(Event::AppLockChanged { locked });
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
