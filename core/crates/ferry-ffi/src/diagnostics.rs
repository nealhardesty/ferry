//! The self-test (ARCHITECTURE §9.2, "Diagnostics").
//!
//! Checks the things the core stands on, from inside the app: its runtime,
//! the app's folders, and every service the app provided. It is what the
//! Diagnostics screen runs, and it is the proof that each boundary pattern
//! works on a device: an async call, the typed error, events, cancellation,
//! and calls back into services written in Swift or Kotlin.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::build_info::BuildInfo;
use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::events::Event;
use crate::job::{Job, JobContext};
use crate::runtime;

/// How a self-test should run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Record)]
pub struct SelfTestOptions {
    /// Wait this many milliseconds before each check. Zero for a normal
    /// run; the Diagnostics screen uses a short pause so progress can be
    /// read.
    #[uniffi(default = 0)]
    pub pause_ms: u32,
}

/// One thing the self-test checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SelfTestCheck {
    /// The runtime's worker threads and its timer.
    Runtime,
    /// Each of the app's folders can be written, read and cleaned up.
    Folders,
    /// The secret store keeps, returns and deletes a secret.
    Secrets,
    /// Every store the app provided answers a listing of its root.
    PlatformStores,
}

impl SelfTestCheck {
    const ALL: [Self; 4] = [
        Self::Runtime,
        Self::Folders,
        Self::Secrets,
        Self::PlatformStores,
    ];
}

/// The result of one check.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SelfTestStep {
    /// What was checked.
    pub check: SelfTestCheck,
    /// Why it failed; `None` when it passed.
    pub failure: Option<FerryError>,
    /// A fact worth showing beside the result, such as `4 workers`. Not
    /// translated: it is for Details.
    pub note: Option<String>,
    /// How long the check took, in milliseconds.
    pub millis: u64,
}

/// The result of a whole self-test.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SelfTestReport {
    /// The build that was tested.
    pub build: BuildInfo,
    /// Every check, in the order run.
    pub steps: Vec<SelfTestStep>,
    /// Whether every check passed.
    pub passed: bool,
    /// How long the run took, in milliseconds.
    pub millis: u64,
}

/// A self-test in progress: cancel it, or wait for its report.
#[derive(Debug, uniffi::Object)]
pub struct SelfTestRun {
    job: Job<SelfTestReport>,
}

#[uniffi::export]
impl SelfTestRun {
    /// The run's number; its [`Event::SelfTestProgress`] events carry it.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.job.id()
    }

    /// Asks the run to stop. It stops before its next check.
    pub fn cancel(&self) {
        self.job.cancel();
    }

    /// Whether the run was asked to stop.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.job.is_cancelled()
    }

    /// Waits for the run to end.
    ///
    /// # Errors
    ///
    /// `Cancelled` when the run was cancelled. A check that fails is not an
    /// error of the run: it is a step in the report with its `failure` set.
    pub async fn wait(&self) -> Result<SelfTestReport, FerryError> {
        self.job.wait().await
    }
}

pub(crate) fn start(
    shared: &Arc<Shared>,
    options: SelfTestOptions,
) -> Result<Arc<SelfTestRun>, FerryError> {
    let core = Arc::clone(shared);
    let job = Job::spawn(&shared.tasks, &shared.root, move |job| {
        run(core, options, job)
    })?;
    Ok(Arc::new(SelfTestRun { job }))
}

async fn run(
    core: Arc<Shared>,
    options: SelfTestOptions,
    job: JobContext,
) -> Result<SelfTestReport, FerryError> {
    let began = Instant::now();
    let total = SelfTestCheck::ALL.len() as u32;
    let mut steps = Vec::with_capacity(SelfTestCheck::ALL.len());
    for check in SelfTestCheck::ALL {
        // Cancellation takes effect between checks, as it will between
        // files in a sync.
        job.check()?;
        if options.pause_ms > 0 {
            job.sleep(Duration::from_millis(u64::from(options.pause_ms)))
                .await?;
        }
        let step_began = Instant::now();
        let outcome = match check {
            SelfTestCheck::Runtime => check_runtime().await,
            SelfTestCheck::Folders => check_folders(&core, job.id()).await,
            SelfTestCheck::Secrets => job.until_cancelled(check_secrets(&core, job.id())).await,
            SelfTestCheck::PlatformStores => job.until_cancelled(check_stores(&core)).await,
        };
        let (failure, note) = match outcome {
            Ok(note) => (None, note),
            Err(error) if error.kind() == crate::ErrorKind::Cancelled => return Err(error),
            Err(error) => (Some(error), None),
        };
        let step = SelfTestStep {
            check,
            failure,
            note,
            millis: millis_since(step_began),
        };
        steps.push(step.clone());
        core.bus.emit(Event::SelfTestProgress {
            run: job.id(),
            step,
            done: steps.len() as u32,
            total,
        });
    }
    Ok(SelfTestReport {
        build: BuildInfo::current(),
        passed: steps.iter().all(|step| step.failure.is_none()),
        steps,
        millis: millis_since(began),
    })
}

fn millis_since(instant: Instant) -> u64 {
    u64::try_from(instant.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Every worker answers, and the timer fires.
async fn check_runtime() -> Result<Option<String>, FerryError> {
    let workers = runtime::worker_count();
    let handle = runtime::handle()?;
    let mut tasks = Vec::with_capacity(workers);
    for _ in 0..workers {
        tasks.push(handle.spawn(async {
            tokio::time::sleep(Duration::from_millis(1)).await;
            std::thread::current().name().map(str::to_owned)
        }));
    }
    for task in tasks {
        let name = task
            .await
            .map_err(|error| FerryError::internal("core.selftest.runtime", error))?;
        if name.as_deref() != Some("ferry-core") {
            return Err(FerryError::internal(
                "core.selftest.runtime",
                "a task ran outside the core's runtime",
            ));
        }
    }
    Ok(Some(format!("{workers} workers")))
}

/// A probe file can be written, read back and removed in each folder the
/// core writes to on its own. Documents is only checked to exist: it is
/// the user's, and a probe there would flash by in the Files app.
async fn check_folders(core: &Shared, run: u64) -> Result<Option<String>, FerryError> {
    let folders: Vec<(&'static str, PathBuf)> = core
        .config
        .folders()
        .into_iter()
        .map(|(name, path)| (name, path.to_owned()))
        .collect();
    let checked = tokio::task::spawn_blocking(move || {
        for (name, folder) in &folders {
            let code = format!("core.selftest.folder.{name}");
            if *name == "documents" {
                std::fs::read_dir(folder)
                    .map_err(|error| FerryError::from_io(&code, folder, &error))?;
            } else {
                probe(&code, &folder.join(format!(".ferry-selftest-{run}")))?;
            }
        }
        Ok::<usize, FerryError>(folders.len())
    })
    .await
    .map_err(|error| FerryError::internal("core.task.panicked", error))??;
    Ok(Some(format!("{checked} folders")))
}

fn probe(code: &str, file: &Path) -> Result<(), FerryError> {
    let io = |error: std::io::Error| FerryError::from_io(code, file, &error);
    let wrote = b"ferry";
    std::fs::write(file, wrote).map_err(io)?;
    let read = std::fs::read(file);
    // Clean up before judging, so a failed check leaves nothing behind.
    std::fs::remove_file(file).map_err(io)?;
    if read.map_err(io)? == wrote {
        Ok(())
    } else {
        Err(FerryError::new(crate::ErrorKind::Corrupt, code)
            .with_path(file.to_string_lossy())
            .with_message("the probe file read back differently"))
    }
}

/// The app's secret store keeps, returns and deletes a secret.
async fn check_secrets(core: &Shared, run: u64) -> Result<Option<String>, FerryError> {
    let secrets = &core.services.secrets;
    let name = format!("selftest.{run}");
    // Not a secret: a marker that is safe to see in a debugger.
    let value = format!("ferry-selftest-{run}");
    secrets.set(name.clone(), value.clone()).await?;
    let read = secrets.get(name.clone()).await;
    secrets.delete(name.clone()).await?;
    let gone = secrets.get(name).await?;
    if read? != Some(value) {
        return Err(FerryError::new(
            crate::ErrorKind::Corrupt,
            "core.selftest.secrets.mismatch",
        ));
    }
    if gone.is_some() {
        return Err(FerryError::new(
            crate::ErrorKind::Corrupt,
            "core.selftest.secrets.not-deleted",
        ));
    }
    Ok(None)
}

/// Every store the app provided lists its root, and the iCloud service,
/// when the app handed one over (`set_cloud_drive`), lists every folder
/// it keeps. The note says which of the two there was, so a pass with
/// nothing to ask is not read as a pass of iCloud.
async fn check_stores(core: &Shared) -> Result<Option<String>, FerryError> {
    let stores = &core.services.platform_stores;
    let mut notes = Vec::with_capacity(stores.len() + 1);
    if stores.is_empty() {
        notes.push("none provided".to_owned());
    }
    for store in stores {
        let entries = store.list(String::new()).await?;
        notes.push(format!("{}: {} entries", store.id(), entries.len()));
    }
    notes.push(check_cloud(core).await?);
    Ok(Some(notes.join(", ")))
}

/// Asks the iCloud service for the items of each folder it keeps.
async fn check_cloud(core: &Shared) -> Result<String, FerryError> {
    if core.cloud.service().is_none() {
        return Ok("iCloud: no service".to_owned());
    }
    let (mut folders, mut items) = (0_usize, 0_usize);
    for location in core.db.locations()? {
        let Some((service, root)) = core.cloud_root(location.id.0) else {
            continue;
        };
        items += service
            .items(root.to_string_lossy().into_owned())
            .await?
            .len();
        folders += 1;
    }
    Ok(match folders {
        0 => "iCloud: service in place, no folder of it added".to_owned(),
        _ => format!("iCloud: {folders} folder(s) listed, {items} item(s)"),
    })
}

/// How many rows a table holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct TableRows {
    /// The table.
    pub name: String,
    /// Its rows.
    pub rows: u64,
}

/// The database's size, shape and health, for Diagnostics
/// (ARCHITECTURE §9.2, "Diagnostics": database statistics).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct DatabaseReport {
    /// Where the file is.
    pub path: Option<String>,
    /// The schema number. Not the app version (SPEC §24.3).
    pub schema_version: u32,
    /// The SQLite compiled into this build.
    pub sqlite_version: String,
    /// `wal` on a file.
    pub journal_mode: String,
    /// The main file on disk, in bytes.
    pub file_bytes: u64,
    /// The write-ahead log on disk, in bytes.
    pub wal_bytes: u64,
    /// Bytes a vacuum would give back.
    pub reclaimable_bytes: u64,
    /// Every table and its rows, by name.
    pub tables: Vec<TableRows>,
    /// What the integrity check found wrong. Empty when sound.
    pub problems: Vec<String>,
    /// Whether the check found nothing wrong.
    pub sound: bool,
    /// Whether the full check ran, or the quick one.
    pub full_check: bool,
}

#[uniffi::export]
impl Core {
    /// The database's statistics and an integrity check. The quick check
    /// takes milliseconds; the full one reads every page, about 130 ms for
    /// 200,000 snapshot rows on a laptop (ARCHITECTURE §8).
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read at all.
    pub async fn database_report(&self, full_check: bool) -> Result<DatabaseReport, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let db = shared.db.clone();
            let report = tokio::task::spawn_blocking(move || {
                let stats = db.stats()?;
                let integrity = if full_check {
                    db.integrity_check()?
                } else {
                    db.quick_check()?
                };
                Ok::<_, FerryError>(DatabaseReport {
                    path: db.path().map(|path| path.to_string_lossy().into_owned()),
                    schema_version: stats.schema_version,
                    sqlite_version: stats.sqlite_version.clone(),
                    journal_mode: stats.journal_mode.clone(),
                    file_bytes: stats.file_bytes,
                    wal_bytes: stats.wal_bytes,
                    reclaimable_bytes: stats.free_pages.saturating_mul(stats.page_size),
                    tables: stats
                        .tables
                        .iter()
                        .map(|table| TableRows {
                            name: table.name.clone(),
                            rows: table.rows,
                        })
                        .collect(),
                    sound: integrity.is_ok(),
                    problems: integrity.problems,
                    full_check,
                })
            })
            .await;
            crate::convert::joined(report)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::testing::config;
    use crate::error::ErrorKind;
    use crate::events::testing::Recorder;
    use crate::services::{PlatformEntry, PlatformStore, SecretStore, Services};
    use crate::{Core, EventSubscription};

    /// A secret store that refuses, as a signed-out Keychain would.
    struct RefusingSecrets;

    #[async_trait::async_trait]
    impl SecretStore for RefusingSecrets {
        async fn get(&self, _: String) -> Result<Option<String>, FerryError> {
            Ok(None)
        }
        async fn set(&self, _: String, _: String) -> Result<(), FerryError> {
            Err(FerryError::new(ErrorKind::Locked, "app.keychain.locked"))
        }
        async fn delete(&self, _: String) -> Result<(), FerryError> {
            Ok(())
        }
    }

    /// A store with two entries at its root.
    struct TwoEntries;

    #[async_trait::async_trait]
    impl PlatformStore for TwoEntries {
        fn id(&self) -> String {
            "test".to_owned()
        }
        async fn list(&self, path: String) -> Result<Vec<PlatformEntry>, FerryError> {
            assert_eq!(path, "");
            let entry = |name: &str, is_folder| PlatformEntry {
                name: name.to_owned(),
                is_folder,
                size: None,
                modified_ms: None,
            };
            Ok(vec![entry("a", true), entry("b.txt", false)])
        }
    }

    async fn started(
        services: Services,
    ) -> Result<
        (
            Arc<Core>,
            Arc<Recorder>,
            Arc<EventSubscription>,
            tempfile::TempDir,
        ),
        FerryError,
    > {
        let (config, dir) = config();
        let core = Core::start(config, services).await?;
        let recorder = Arc::new(Recorder::default());
        let subscription = core.subscribe(recorder.clone())?;
        Ok((core, recorder, subscription, dir))
    }

    #[test]
    fn everything_passes_and_each_check_is_announced() {
        let services = Services {
            platform_stores: vec![Arc::new(TwoEntries)],
            ..Services::in_memory()
        };
        let result = runtime::block_on(async {
            let (core, recorder, _subscription, _dir) = started(services).await?;
            let run = core.self_test(SelfTestOptions::default())?;
            let report = run.wait().await?;
            core.stop().await;
            Ok((run.id(), report, recorder.events()))
        });
        let (id, report, events) = result.expect("the self-test runs");
        assert!(report.passed, "{report:?}");
        assert_eq!(report.build, BuildInfo::current());
        let checks: Vec<_> = report.steps.iter().map(|s| s.check).collect();
        assert_eq!(checks, SelfTestCheck::ALL);
        assert_eq!(
            report.steps[3].note.as_deref(),
            Some("test: 2 entries, iCloud: no service"),
            "the store written outside the core was listed"
        );

        let progress: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Event::SelfTestProgress {
                    run, done, total, ..
                } => Some((*run, *done, *total)),
                _ => None,
            })
            .collect();
        assert_eq!(progress, [(id, 1, 4), (id, 2, 4), (id, 3, 4), (id, 4, 4)]);
        assert_eq!(events.last(), Some(&Event::Stopped));
    }

    #[test]
    fn a_failing_service_is_a_failed_step_not_a_failed_run() {
        let services = Services {
            secrets: Arc::new(RefusingSecrets),
            platform_stores: Vec::new(),
        };
        let result = runtime::block_on(async {
            let (core, _recorder, _subscription, _dir) = started(services).await?;
            let report = core.self_test(SelfTestOptions::default())?.wait().await?;
            core.stop().await;
            Ok(report)
        });
        let report = result.expect("the run itself succeeds");
        assert!(!report.passed);
        let secrets = &report.steps[2];
        assert_eq!(secrets.check, SelfTestCheck::Secrets);
        let failure = secrets.failure.as_ref().expect("the step failed");
        assert_eq!(failure.kind(), ErrorKind::Locked);
        assert_eq!(failure.detail().code, "app.keychain.locked");
        assert!(report.steps[3].failure.is_none());
    }

    #[test]
    fn the_folder_check_leaves_nothing_behind() {
        let result = runtime::block_on(async {
            let (core, _recorder, _subscription, dir) = started(Services::in_memory()).await?;
            let report = core.self_test(SelfTestOptions::default())?.wait().await?;
            let config = core.config();
            core.stop().await;
            Ok((report, config, dir))
        });
        let (report, config, _dir) = result.expect("the self-test runs");
        assert!(report.passed);
        for (name, folder) in config.folders() {
            // The database and the log live in the support folder
            // (ARCHITECTURE §8, §5.3); everything else there would be the
            // self-test's.
            let left: Vec<_> = std::fs::read_dir(folder)
                .expect("the folder exists")
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|file| !file.starts_with(crate::core::DATABASE_FILE))
                .filter(|file| file != crate::log::FOLDER)
                .collect();
            assert!(left.is_empty(), "{name} still holds {left:?}");
        }
    }

    #[test]
    fn the_database_report_says_what_is_in_it() {
        let result = runtime::block_on(async {
            let (core, _recorder, _subscription, dir) = started(Services::in_memory()).await?;
            let quick = core.database_report(false).await?;
            let full = core.database_report(true).await?;
            Ok((quick, full, core.start_report(), dir))
        });
        let (quick, full, start, _dir) = result.expect("the report is made");
        assert!(quick.sound && full.sound);
        assert!(full.full_check && !quick.full_check);
        assert_eq!(quick.journal_mode, "wal");
        assert!(
            quick
                .path
                .as_deref()
                .is_some_and(|p| p.ends_with("ferry.db"))
        );
        assert!(quick.tables.iter().any(|table| table.name == "location"));
        assert!(start.database_created);
        assert_eq!(start.schema_before, 0);
        assert_eq!(start.schema_now, quick.schema_version);
        assert_eq!(start.interrupted_runs, 0);
    }

    #[test]
    fn a_cancelled_run_ends_as_cancelled() {
        let result = runtime::block_on(async {
            let (core, recorder, _subscription, _dir) = started(Services::in_memory()).await?;
            let run = core.self_test(SelfTestOptions { pause_ms: 50 })?;
            // Let the first check finish, then cancel during the next pause.
            recorder
                .wait_for(|e| matches!(e, Event::SelfTestProgress { done: 1, .. }))
                .await;
            run.cancel();
            let outcome = run.wait().await;
            assert!(run.is_cancelled());
            core.stop().await;
            Ok((outcome, recorder.events()))
        });
        let (outcome, events) = result.expect("start and stop succeed");
        assert_eq!(outcome.err().map(|e| e.kind()), Some(ErrorKind::Cancelled));
        let finished = events
            .iter()
            .filter(|e| matches!(e, Event::SelfTestProgress { .. }))
            .count();
        assert!(finished < 4, "the run went on after being cancelled");
    }

    #[test]
    fn stopping_the_core_cancels_a_run_in_progress() {
        let result = runtime::block_on(async {
            let (core, _recorder, _subscription, _dir) = started(Services::in_memory()).await?;
            let run = core.self_test(SelfTestOptions { pause_ms: 60_000 })?;
            core.stop().await;
            run.wait().await
        });
        assert_eq!(result.err().map(|e| e.kind()), Some(ErrorKind::Cancelled));
    }
}
