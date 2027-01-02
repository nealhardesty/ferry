//! The run lifecycle: plan, ask when a guard trips, apply, finish
//! (SPEC §5.5).
//!
//! [`Engine`] is the public surface `ferry-ffi` and the command line call.
//! It is a cheap handle; clones share one engine.

mod apply;
mod feed;
mod handoff;
mod hidden;
mod one_path;
mod ops;
mod prepare;
mod skip;
mod sure;

pub use apply::move_file;
pub use handoff::{Handoff, HandoffClaim, Settled};
pub use hidden::HiddenNames;

use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use ferry_db::{
    Db, Location, LocationId, LocationKind, NewRunItem, PageRequest, PairId, Run, RunId, RunItemId,
    RunPair, RunResult, RunTrigger, Side, Sync as SyncRow, SyncId, SyncPair, keys,
};
use ferry_store::{CancelToken, ErrorKind, Store};
use futures_util::FutureExt;
use tokio::sync::{Notify, Semaphore, broadcast};

use crate::error::{Error, Result};
use crate::event::Event;
use crate::names::date_stamp;
use crate::plan::{Guard, Plan, PlanIssue, PlanSummary};
use crate::schedule::{Attempt, LocalTime, OUT_OF_TIME, Standing, standing};
use crate::trigger::{Conditions, Environment, Happening, Triggers, Unmet, unmet};

use apply::{Applied, Applier, PairStores, Stop};
pub use one_path::{LeftOut, PathReport};
pub use ops::{
    ConflictChoice, CreatedSync, ExcludeReport, MergedEntry, Overlap, Presence, merge_listing,
    overlap, overlap_of_paths,
};
pub use prepare::SKIPPING_UNREADABLE;
use prepare::{PairSetup, Prepared};
pub use skip::{CopiesReport, Resumed, SkipRow, SyncWithSkips};

/// Where the engine reads the time. The engine never calls the system
/// clock directly, so a test can run years in a second.
pub trait Clock: Send + Sync + 'static {
    /// Now, in Unix milliseconds.
    fn now(&self) -> i64;
}

/// The system's clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        ferry_store::Timestamp::now().as_millis()
    }
}

/// How the engine gets a store for a location. `ferry-ffi` implements
/// this over the real backends, with credentials from the Keychain or
/// Keystore (ARCHITECTURE §9.3); tests implement it over simulated stores.
#[async_trait]
pub trait Stores: Send + Sync + 'static {
    /// Opens the store for a location, already wrapped in its layers
    /// (ARCHITECTURE §6.4).
    ///
    /// # Errors
    ///
    /// `Unreachable` when the host cannot be reached and `Locked` when the
    /// location is inside a locked vault: both make the pair *waiting*.
    /// `Auth` when the credentials are refused.
    ///
    /// A store whose abilities say its listings are partial (a vault
    /// unlocked to skip what it cannot read, SPEC §10.4) is not an error
    /// here: the engine sees it and makes the pair wait, with the detail
    /// [`SKIPPING_UNREADABLE`] and the side.
    async fn open(&self, location: &Location) -> ferry_store::Result<Arc<dyn Store>>;
}

/// The engine's settings. The defaults are the document's numbers.
#[derive(Clone)]
pub struct EngineConfig {
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// The waits between the retries of an item that failed with a
    /// transient error (SPEC §6.13): 1, 4 and 16 seconds.
    pub retry_delays: Vec<Duration>,
    /// Minutes east of UTC, for the time in a conflict copy's name and the
    /// date of a trash folder.
    pub utc_offset_minutes: i32,
    /// The largest file the engine reads to compare contents (SPEC §6.1):
    /// 256 MB.
    pub hash_limit: u64,
    /// How many times one pair is planned and applied in one run. More
    /// than one pass happens only when an item found its file changed
    /// underneath, or a conflict was settled by renaming.
    pub max_passes: u32,
    /// How old a stray temporary file must be before a run removes it
    /// (SPEC §6.6): 24 hours.
    pub temp_max_age_ms: i64,
    /// How many runs may be active at once (SPEC §6.12): two.
    pub max_runs: usize,
    /// Whether a side whose store has a change feed is scanned from it
    /// (SPEC §6.23).
    pub change_feed: bool,
    /// How old a kept listing may be before the side is listed in full
    /// again: a week.
    pub feed_full_every_ms: i64,
    /// How many times a kept listing may be brought up to date by the
    /// feed before the side is listed in full again: fifty.
    pub feed_full_every_scans: u32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            retry_delays: vec![
                Duration::from_secs(1),
                Duration::from_secs(4),
                Duration::from_secs(16),
            ],
            utc_offset_minutes: 0,
            hash_limit: 256 * 1024 * 1024,
            max_passes: 3,
            temp_max_age_ms: 24 * 60 * 60 * 1000,
            max_runs: 2,
            change_feed: true,
            feed_full_every_ms: 7 * 24 * 60 * 60 * 1000,
            feed_full_every_scans: 50,
        }
    }
}

impl std::fmt::Debug for EngineConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineConfig")
            .field("retry_delays", &self.retry_delays)
            .field("utc_offset_minutes", &self.utc_offset_minutes)
            .field("hash_limit", &self.hash_limit)
            .field("max_passes", &self.max_passes)
            .finish_non_exhaustive()
    }
}

/// What the user has agreed to, for a run that a guard would stop
/// (SPEC §6.9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Approval {
    /// Nothing. A guard stops the run, which keeps its plan and asks.
    #[default]
    Ask,
    /// These guards, as a stopped run reported them. A plan that trips a
    /// guard not listed here, or one listed with larger numbers, stops
    /// again.
    Guards(Vec<(PairId, Guard)>),
    /// Everything. For the command line's `--yes` and for tests.
    Everything,
}

impl Approval {
    fn covers(&self, pair: PairId, guard: &Guard) -> bool {
        match self {
            Self::Ask => false,
            Self::Everything => true,
            Self::Guards(approved) => approved.iter().any(|(p, g)| {
                *p == pair
                    && match (g, guard) {
                        (Guard::FirstRun, Guard::FirstRun)
                        | (Guard::NeedsPreview, Guard::NeedsPreview) => true,
                        (Guard::Identity { side: a }, Guard::Identity { side: b })
                        | (Guard::EmptySide { side: a }, Guard::EmptySide { side: b }) => a == b,
                        (Guard::UnrelatedFolders { .. }, Guard::UnrelatedFolders { .. }) => true,
                        (
                            Guard::FirstRunConflicts { conflicts: seen },
                            Guard::FirstRunConflicts { conflicts: now },
                        ) => now <= seen,
                        (
                            Guard::TooManyDeletes {
                                side: a,
                                removes: seen,
                                ..
                            },
                            Guard::TooManyDeletes {
                                side: b,
                                removes: now,
                                ..
                            },
                        ) => a == b && now <= seen,
                        (
                            Guard::NoSpace {
                                side: a,
                                needed: seen,
                                ..
                            },
                            Guard::NoSpace {
                                side: b,
                                needed: now,
                                ..
                            },
                        ) => a == b && now <= seen,
                        _ => false,
                    }
            }),
        }
    }

    /// The guards of `plan` that this approval does not cover.
    fn open_guards(&self, pair: PairId, plan: &Plan) -> Vec<Guard> {
        plan.guards
            .iter()
            .filter(|guard| !self.covers(pair, guard))
            .cloned()
            .collect()
    }
}

/// What a caller does at the end of a run, before anyone is told of it
/// (see [`RunOptions::before_finished`]).
#[derive(Clone)]
pub struct BeforeFinished(Arc<dyn Fn(&RunReport) + Send + Sync>);

impl std::fmt::Debug for BeforeFinished {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BeforeFinished")
    }
}

/// How a run is asked for.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// What started it (SPEC §5.3).
    pub trigger: RunTrigger,
    /// What the app reports about the device (SPEC §5.4).
    pub environment: Environment,
    /// What the user has agreed to (SPEC §6.9).
    pub approval: Approval,
    /// Raise it to cancel. Cancelling takes effect between files and
    /// between chunks (ARCHITECTURE §4.1).
    pub cancel: CancelToken,
    /// Set before `cancel` is raised when it is the system's deadline
    /// that stops the run and not a person (SPEC §15.1). The run then
    /// ends *waiting*, detail `out_of_time`, and not *failed*, detail
    /// `cancelled`: nothing is wrong and it carries on at the next wake.
    pub out_of_time: Arc<AtomicBool>,
    /// Called with the report once the run is closed in the database and
    /// before [`Event::RunFinished`] is sent. Whoever hears that event
    /// reads the state again, once: what the caller keeps about the run
    /// must be up to date by then. Called once for every run that started,
    /// one that ended with an error included; the report then says
    /// *failed*, with the error's code, and names no pairs.
    pub before_finished: Option<BeforeFinished>,
}

impl RunOptions {
    /// A manual run that asks when a guard trips.
    #[must_use]
    pub fn manual() -> Self {
        Self::new(RunTrigger::Manual)
    }

    /// A run started by `trigger`.
    #[must_use]
    pub fn new(trigger: RunTrigger) -> Self {
        Self {
            trigger,
            environment: Environment::default(),
            approval: Approval::Ask,
            cancel: CancelToken::new(),
            out_of_time: Arc::new(AtomicBool::new(false)),
            before_finished: None,
        }
    }

    /// With everything approved in advance.
    #[must_use]
    pub fn approve_everything(mut self) -> Self {
        self.approval = Approval::Everything;
        self
    }

    /// With an approval.
    #[must_use]
    pub fn with_approval(mut self, approval: Approval) -> Self {
        self.approval = approval;
        self
    }

    /// With the device's state.
    #[must_use]
    pub fn with_environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        self
    }

    /// With a cancellation token.
    #[must_use]
    pub fn with_cancel(mut self, cancel: CancelToken) -> Self {
        self.cancel = cancel;
        self
    }

    /// With the flag that says a cancellation is the system's deadline
    /// (see [`RunOptions::out_of_time`]).
    #[must_use]
    pub fn with_out_of_time(mut self, flag: Arc<AtomicBool>) -> Self {
        self.out_of_time = flag;
        self
    }

    /// With something to do before the run's end is announced
    /// (see [`RunOptions::before_finished`]). It must not wait for
    /// anything: the run still holds its locations.
    #[must_use]
    pub fn with_before_finished(
        mut self,
        work: impl Fn(&RunReport) + Send + Sync + 'static,
    ) -> Self {
        self.before_finished = Some(BeforeFinished(Arc::new(work)));
        self
    }
}

/// How one pair fared in a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairReport {
    /// The pair.
    pub pair: PairId,
    /// How it ended.
    pub result: RunResult,
    /// The unmet condition, or the guards, as codes.
    pub detail: Option<String>,
    /// The guards that stopped it. Hand them back in
    /// [`Approval::Guards`] to approve.
    pub guards: Vec<Guard>,
    /// The numbers of its first plan.
    pub summary: PlanSummary,
    /// How many times it was planned and applied.
    pub passes: u32,
    /// Items done.
    pub done: u64,
    /// Items that failed.
    pub failed: u64,
    /// Items skipped.
    pub skipped: u64,
    /// Conflicts raised or met again.
    pub conflicts: u64,
    /// Conflicts left open for the user.
    pub open_conflicts: u64,
    /// Files the sync cannot handle (SPEC §6.5).
    pub issues: u64,
    /// Whether the pair changed the hub (SPEC §6.11).
    pub changed_hub: bool,
}

/// How one target fared in a run that is over, as the history keeps it
/// (SPEC §6.11). [`Engine::pair_outcomes`] reads these back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairOutcome {
    /// The pair.
    pub pair: PairId,
    /// How it ended.
    pub result: RunResult,
    /// The unmet condition, or the guards, as codes.
    pub detail: Option<String>,
    /// The guards that stopped it.
    pub guards: Vec<Guard>,
    /// The numbers of its plan. `None` when it ended before it was
    /// planned (waiting, or failed to open).
    pub summary: Option<PlanSummary>,
    /// Items done.
    pub done: u64,
    /// Items that failed.
    pub failed: u64,
    /// Items skipped.
    pub skipped: u64,
    /// Conflicts raised or met again.
    pub conflicts: u64,
    /// Conflicts left open for the user.
    pub open_conflicts: u64,
    /// Files the sync cannot handle (SPEC §6.5).
    pub issues: u64,
}

impl PairReport {
    /// The row the history keeps for this pair of `run`.
    fn row(&self, run: RunId, position: usize) -> RunPair {
        RunPair {
            run_id: run,
            pair_id: self.pair,
            position: i64::try_from(position).unwrap_or(i64::MAX),
            result: self.result,
            detail: self.detail.clone(),
            guards: serde_json::to_value(&self.guards).unwrap_or_else(|_| serde_json::json!([])),
            // A pair that was never planned has no numbers, which is not
            // the same as a plan of nothing.
            summary: (self.passes > 0 || self.summary != PlanSummary::default())
                .then(|| serde_json::to_value(self.summary).ok())
                .flatten(),
            done: self.done,
            failed: self.failed,
            skipped: self.skipped,
            conflicts: self.conflicts,
            open_conflicts: self.open_conflicts,
            issues: self.issues,
        }
    }

    fn new(pair: PairId) -> Self {
        Self {
            pair,
            result: RunResult::Done,
            detail: None,
            guards: Vec::new(),
            summary: PlanSummary::default(),
            passes: 0,
            done: 0,
            failed: 0,
            skipped: 0,
            conflicts: 0,
            open_conflicts: 0,
            issues: 0,
            changed_hub: false,
        }
    }

    fn ended(pair: PairId, result: RunResult, detail: impl Into<String>) -> Self {
        Self {
            result,
            detail: Some(detail.into()),
            ..Self::new(pair)
        }
    }
}

/// What a run came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    /// The run's row, as it ended.
    pub run: Run,
    /// Each pair, in the order of the sync's targets.
    pub pairs: Vec<PairReport>,
}

impl RunReport {
    /// The approval that lets this run's plan through: every guard that
    /// stopped a pair, as reported.
    #[must_use]
    pub fn approval(&self) -> Approval {
        Approval::Guards(
            self.pairs
                .iter()
                .flat_map(|pair| pair.guards.iter().map(|guard| (pair.pair, guard.clone())))
                .collect(),
        )
    }
}

/// What a run would do to one pair, without doing it.
#[derive(Clone, Debug)]
pub struct PairPreview {
    /// The pair.
    pub pair: PairId,
    /// The plan, or why there is none: the pair is waiting, with the unmet
    /// condition's code.
    pub plan: std::result::Result<Plan, String>,
}

/// A run in progress, started with [`Engine::start`].
#[derive(Debug)]
pub struct RunHandle {
    cancel: CancelToken,
    task: tokio::task::JoinHandle<Result<RunReport>>,
}

impl RunHandle {
    /// Cancels the run. It stops between files, or between chunks of the
    /// file in flight, and ends as failed with the code `cancelled`.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Waits for the run to end.
    ///
    /// # Errors
    ///
    /// As [`Engine::run`].
    pub async fn join(self) -> Result<RunReport> {
        self.task
            .await
            .map_err(|error| Error::Task(error.to_string()))?
    }
}

pub(crate) struct Inner {
    pub(crate) db: Db,
    pub(crate) stores: Arc<dyn Stores>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) config: EngineConfig,
    pub(crate) events: broadcast::Sender<Event>,
    slots: Semaphore,
    busy: Mutex<Vec<Location>>,
    freed: Notify,
    /// The `.syncignore` files read so far (SPEC §6.14).
    ignore_texts: Mutex<skip::IgnoreCache>,
}

impl Inner {
    pub(crate) fn emit(&self, event: Event) {
        // Nobody listening is not an error.
        let _ = self.events.send(event);
    }
}

/// Holds locations for one run. Only one run at a time touches a given
/// location (SPEC §6.12).
struct Held<'a> {
    inner: &'a Inner,
    locations: Vec<LocationId>,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut busy = self
            .inner
            .busy
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        busy.retain(|busy| !self.locations.contains(&busy.id));
        drop(busy);
        self.inner.freed.notify_waiters();
    }
}

/// The sync engine.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("config", &self.inner.config)
            .finish_non_exhaustive()
    }
}

/// Everything one run of one sync shares between its pairs.
pub(crate) struct RunCtx<'a> {
    pub(crate) sync: &'a SyncRow,
    pub(crate) hub_location: &'a Location,
    pub(crate) hub: Arc<dyn Store>,
    pub(crate) run: Option<RunId>,
    pub(crate) options: &'a RunOptions,
    pub(crate) conditions: Conditions,
    pub(crate) started: i64,
}

impl Engine {
    /// An engine over a database and a source of stores.
    #[must_use]
    pub fn new(db: Db, stores: Arc<dyn Stores>, config: EngineConfig) -> Self {
        let (events, _) = broadcast::channel(1024);
        Self {
            inner: Arc::new(Inner {
                db,
                stores,
                clock: Arc::clone(&config.clock),
                slots: Semaphore::new(config.max_runs.max(1)),
                config,
                events,
                busy: Mutex::default(),
                freed: Notify::new(),
                ignore_texts: Mutex::default(),
            }),
        }
    }

    /// The database.
    #[must_use]
    pub fn db(&self) -> &Db {
        &self.inner.db
    }

    /// The stream of progress events (ARCHITECTURE §5.2). A subscriber
    /// that falls more than a thousand events behind loses the oldest.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.inner.events.subscribe()
    }

    /// Crash recovery, called once at start-up before anything runs
    /// (SPEC §6.13): every run that was left open ends as failed with the
    /// code `interrupted`. Nothing is lost by that: what completed is in
    /// the snapshot, and the next run plans the rest again and removes the
    /// temporary files the interrupted one left.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn recover(&self) -> Result<Vec<Run>> {
        Ok(self
            .inner
            .db
            .close_interrupted_runs(self.inner.clock.now())?)
    }

    /// The syncs that should run now, each with the trigger that says so
    /// (SPEC §5.3). Pure over the database's contents and the arguments;
    /// the platform decides when to ask.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn due(
        &self,
        happening: Happening,
        utc_offset_minutes: i32,
    ) -> Result<Vec<(SyncId, RunTrigger)>> {
        let mut out = Vec::new();
        for sync in self.inner.db.syncs()? {
            if !sync.enabled {
                continue;
            }
            let standing = self.standing_of(&sync, happening, None, utc_offset_minutes)?;
            if let Some(trigger) = standing.due {
                out.push((sync.id, trigger));
            }
        }
        Ok(out)
    }

    /// Where a sync stands against its triggers now: what is owed, since
    /// when, when it is overdue and when to try again
    /// ([`crate::schedule::standing`]). `changed_at` is when a file in
    /// one of its folders last changed by other means than the sync,
    /// when the caller knows. A sync that is switched off owes nothing.
    ///
    /// # Errors
    ///
    /// If the database cannot be read, or there is no such sync.
    pub fn standing(
        &self,
        sync: SyncId,
        happening: Happening,
        changed_at: Option<i64>,
        local: impl Into<LocalTime>,
    ) -> Result<Standing> {
        let sync = self.inner.db.sync(sync)?;
        if !sync.enabled {
            return Ok(Standing::default());
        }
        self.standing_of(&sync, happening, changed_at, local)
    }

    fn standing_of(
        &self,
        sync: &SyncRow,
        happening: Happening,
        changed_at: Option<i64>,
        local: impl Into<LocalTime>,
    ) -> Result<Standing> {
        let triggers = Triggers::from_json(&sync.triggers).unwrap_or_default();
        // Enough to count a long row of waits; the delay stops growing
        // after five.
        let runs = self
            .inner
            .db
            .runs(sync.id, PageRequest::first(STANDING_HISTORY))?
            .items;
        let mut history: Vec<Attempt> = runs.iter().map(Attempt::from).collect();
        if let (Some(newest), Some(run)) = (history.first_mut(), runs.first())
            && newest.left_over
        {
            // What the store cannot do it cannot do the next time either.
            // Nor does it answer a question that is for a person.
            let for_good = [
                ErrorKind::Unsupported.code(),
                ErrorKind::Cancelled.code(),
                ferry_store::Reason::FilesAnotherWay.code(),
            ];
            newest.left_over = self.inner.db.has_failed_item(run.id, &for_good)?;
        }
        Ok(standing(
            &triggers,
            &history,
            happening,
            changed_at,
            self.inner.clock.now(),
            local,
        ))
    }

    /// The condition that holds a sync back now, when every one of its
    /// enabled targets is held by one (SPEC §5.4): what can be known
    /// before anything is opened. `None` when at least one target may
    /// proceed, which is when a run is worth starting.
    ///
    /// # Errors
    ///
    /// If the database cannot be read, or there is no such sync.
    pub fn held_by(&self, sync: SyncId, environment: &Environment) -> Result<Option<Unmet>> {
        let sync = self.inner.db.sync(sync)?;
        let hub = self.inner.db.location(sync.hub_location_id)?;
        let conditions = self.conditions(&sync)?;
        let mut first = None;
        for pair in self.enabled_pairs(sync.id)? {
            let target = self.inner.db.location(pair.target_location_id)?;
            match pair_unmet(&conditions, environment, &hub, &target) {
                None => return Ok(None),
                Some(unmet) => first = first.or(Some(unmet)),
            }
        }
        Ok(first)
    }

    /// When a sync's schedule next asks for a run, in Unix milliseconds,
    /// or `None` when that cannot be known: the sync is switched off, or
    /// none of its triggers is a schedule (SPEC §5.3). A time that is not
    /// in the future means the run is owed now: it is the time the run
    /// has been owed since ([`crate::schedule::standing`]).
    ///
    /// # Errors
    ///
    /// If the database cannot be read, or there is no such sync.
    pub fn next_run(&self, sync: SyncId, utc_offset_minutes: i32) -> Result<Option<i64>> {
        let standing = self.standing(sync, Happening::Tick, None, utc_offset_minutes)?;
        Ok(match standing.owed {
            Some(RunTrigger::Scheduled) => standing.owed_since,
            _ => standing.next_fire,
        })
    }

    /// How each target fared in a run, in the order of the sync's targets
    /// (SPEC §6.11): what [`RunReport::pairs`] said when the run ended,
    /// read back from the history. Empty for a run that never got as far
    /// as its pairs, and for a run recorded before this was kept.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn pair_outcomes(&self, run: RunId) -> Result<Vec<PairOutcome>> {
        Ok(self
            .inner
            .db
            .run_pairs(run)?
            .into_iter()
            .map(|row| PairOutcome {
                pair: row.pair_id,
                result: row.result,
                detail: row.detail,
                // Guards this build does not know are left out: an older
                // build reading a newer file shows the rest.
                guards: match row.guards {
                    serde_json::Value::Array(guards) => guards
                        .into_iter()
                        .filter_map(|guard| serde_json::from_value(guard).ok())
                        .collect(),
                    _ => Vec::new(),
                },
                summary: row
                    .summary
                    .and_then(|summary| serde_json::from_value(summary).ok()),
                done: row.done,
                failed: row.failed,
                skipped: row.skipped,
                conflicts: row.conflicts,
                open_conflicts: row.open_conflicts,
                issues: row.issues,
            })
            .collect())
    }

    /// Starts a run in the background and returns a handle that can
    /// cancel it.
    #[must_use]
    pub fn start(&self, sync: SyncId, options: RunOptions) -> RunHandle {
        let cancel = options.cancel.clone();
        let engine = self.clone();
        let task = tokio::spawn(async move { engine.run(sync, options).await });
        RunHandle { cancel, task }
    }

    /// What a run of this sync would do now, pair by pair, without doing
    /// any of it: nothing is written to a store, the snapshot or the
    /// journal.
    ///
    /// # Errors
    ///
    /// When the sync does not exist or the database fails. A side that
    /// cannot be reached is not an error: that pair's preview says so.
    pub async fn preview(
        &self,
        sync: SyncId,
        environment: &Environment,
    ) -> Result<Vec<PairPreview>> {
        let inner = &*self.inner;
        let sync = inner.db.sync(sync)?;
        let pairs = self.enabled_pairs(sync.id)?;
        let hub_location = inner.db.location(sync.hub_location_id)?;
        let _held = self.hold(&hub_location, &pairs).await;
        let options = RunOptions::manual().with_environment(environment.clone());
        let hub = match inner.stores.open(&hub_location).await {
            Ok(hub) => hub,
            Err(error) => {
                return Ok(pairs
                    .iter()
                    .map(|pair| PairPreview {
                        pair: pair.id,
                        plan: Err(error.code().to_owned()),
                    })
                    .collect());
            }
        };
        if let Some(detail) = prepare::skipping_unreadable(&hub, Side::Hub) {
            return Ok(pairs
                .iter()
                .map(|pair| PairPreview {
                    pair: pair.id,
                    plan: Err(detail.clone()),
                })
                .collect());
        }
        let ctx = RunCtx {
            sync: &sync,
            hub_location: &hub_location,
            hub,
            run: None,
            options: &options,
            conditions: self.conditions(&sync)?,
            started: inner.clock.now(),
        };
        let mut hub_scan = None;
        let mut out = Vec::new();
        for pair in &pairs {
            let plan = match self.prepare(&ctx, pair, &mut hub_scan, false).await {
                Ok(prepared) => Ok(prepared.plan),
                Err(PairSetup::Ended(report)) => Err(report.detail.unwrap_or_default()),
                Err(PairSetup::Error(error)) => return Err(error),
            };
            out.push(PairPreview {
                pair: pair.id,
                plan,
            });
        }
        Ok(out)
    }

    /// Runs a sync once: check conditions, scan, plan, apply (SPEC §5.5).
    ///
    /// The run ends in exactly one of five results, in the returned
    /// report and in the database. A guard that trips ends it as *stopped
    /// by a guard* before anything is applied, with its plan in the
    /// journal; call [`Engine::approve`] with the report to go ahead.
    ///
    /// # Errors
    ///
    /// When the sync does not exist, is disabled or has no enabled target,
    /// or when the database fails. Everything else is a result, not an
    /// error. A run that had started by then ends as *failed* for everyone
    /// else: every [`Event::RunStarted`] is followed by exactly one
    /// [`Event::RunFinished`], after an error or a panic too. Only a run
    /// whose future is dropped says nothing: that is a process that died,
    /// and [`Engine::recover`] closes it.
    pub async fn run(&self, sync: SyncId, options: RunOptions) -> Result<RunReport> {
        let inner = &*self.inner;
        let sync = inner.db.sync(sync)?;
        if !sync.enabled {
            return Err(Error::invalid("sync_disabled", "the sync is switched off"));
        }
        let pairs = self.enabled_pairs(sync.id)?;
        if pairs.is_empty() {
            return Err(Error::invalid(
                "no_target",
                "the sync has no enabled target",
            ));
        }
        let hub_location = inner.db.location(sync.hub_location_id)?;
        // SPEC §6.12: one run per folder, and so many at once. The folders
        // first: a run that waits for one takes no place from the others.
        let _held = self.hold(&hub_location, &pairs).await?;
        let _slot = inner
            .slots
            .acquire()
            .await
            .map_err(|error| Error::Task(error.to_string()))?;

        let started = inner.clock.now();
        let run = inner.db.start_run(sync.id, options.trigger, started)?;
        inner.emit(Event::RunStarted {
            run: run.id,
            sync: sync.id,
            trigger: options.trigger,
        });
        let ended = AssertUnwindSafe(self.run_to_end(
            &sync,
            &hub_location,
            &pairs,
            run.id,
            &options,
            started,
        ))
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(Error::Task("the run panicked".to_owned())));
        let (report, error) = match ended {
            Ok(report) => (report, None),
            Err(error) => (self.failed(run, &error), Some(error)),
        };
        if let Some(BeforeFinished(work)) = &options.before_finished {
            // Whatever goes wrong in there, the end is announced.
            let _ = std::panic::catch_unwind(AssertUnwindSafe(|| work(&report)));
        }
        inner.emit(Event::RunFinished {
            run: report.run.id,
            sync: sync.id,
            result: report.run.result.unwrap_or(RunResult::Failed),
            counts: report.run.counts,
        });
        error.map_or(Ok(report), Err)
    }

    /// Closes a run that an error ended. When the database will not have
    /// even that, the report says so all the same, and the row is closed
    /// at the next start ([`Engine::recover`]).
    fn failed(&self, run: Run, error: &Error) -> RunReport {
        let now = self.inner.clock.now();
        let closed =
            self.inner
                .db
                .finish_run(run.id, RunResult::Failed, None, Some(error.code()), now);
        RunReport {
            run: closed.unwrap_or_else(|_| Run {
                ended_at: Some(now),
                result: Some(RunResult::Failed),
                error_code: Some(error.code().to_owned()),
                ..run
            }),
            pairs: Vec::new(),
        }
    }

    /// The whole of a started run but the announcing of its end.
    async fn run_to_end(
        &self,
        sync: &SyncRow,
        hub_location: &Location,
        pairs: &[SyncPair],
        run: RunId,
        options: &RunOptions,
        started: i64,
    ) -> Result<RunReport> {
        let inner = &*self.inner;
        let mut reports = self
            .run_pairs(sync, hub_location, pairs, run, options, started)
            .await?;
        let now = inner.clock.now();
        // SPEC §15.1: the system's deadline is not a failure and not a
        // person's doing. Whatever it cut off is waiting.
        let cut_off = options.out_of_time.load(Ordering::Relaxed) && cut_short(&mut reports);
        let (result, detail, code) = if cut_off {
            (RunResult::Waiting, Some(OUT_OF_TIME.to_owned()), None)
        } else {
            overall(&reports)
        };
        for (position, report) in reports.iter().enumerate() {
            inner.db.record_pair_result(
                report.pair,
                run,
                report.result,
                report.detail.as_deref(),
                now,
            )?;
            // The same, kept with the run: the pair's own row holds only
            // its latest result (SPEC §6.11).
            inner.db.record_run_pair(&report.row(run, position))?;
            inner.emit(Event::PairFinished {
                run,
                pair: report.pair,
                result: report.result,
                detail: report.detail.clone(),
            });
        }
        let approved = options.approval != Approval::Ask
            && reports
                .iter()
                .all(|r| matches!(r.result, RunResult::Done | RunResult::DoneWithIssues));
        if approved && sync.needs_preview {
            // SPEC §6.18: the previewed plan was approved and applied.
            inner.db.set_sync_needs_preview(sync.id, false)?;
        }
        let run = inner
            .db
            .finish_run(run, result, detail.as_deref(), code.as_deref(), now)?;
        {
            let db = inner.db.clone();
            let _ = tokio::task::spawn_blocking(move || db.prune(now)).await;
        }
        Ok(RunReport {
            run,
            pairs: reports,
        })
    }

    /// Goes ahead with a run that a guard stopped (SPEC §6.9).
    ///
    /// The sync is scanned and planned afresh, because files may have
    /// changed since the plan was shown, and the fresh plan is applied if
    /// it trips no guard beyond the ones the stopped run reported: no new
    /// kind of guard, and no more deletions than were shown. Otherwise it
    /// stops again with the new plan. The approved run is a new run; the
    /// stopped one stays in the history as it ended.
    ///
    /// # Errors
    ///
    /// When no pair of `stopped` was stopped by a guard; otherwise as
    /// [`Engine::run`].
    pub async fn approve(&self, stopped: &RunReport, mut options: RunOptions) -> Result<RunReport> {
        // A run of several targets may have finished for some and been
        // held for one whose plan changed under it (SPEC §6.11).
        let held = stopped
            .pairs
            .iter()
            .any(|pair| pair.result == RunResult::StoppedByGuard);
        if stopped.run.result != Some(RunResult::StoppedByGuard) && !held {
            return Err(Error::invalid(
                "not_stopped",
                "only a run stopped by a guard can be approved",
            ));
        }
        options.approval = stopped.approval();
        self.run(stopped.run.sync_id, options).await
    }

    // ---- inside a run ------------------------------------------------------

    fn enabled_pairs(&self, sync: SyncId) -> Result<Vec<SyncPair>> {
        Ok(self
            .inner
            .db
            .pairs(sync)?
            .into_iter()
            .filter(|pair| pair.enabled)
            .collect())
    }

    pub(crate) fn conditions(&self, sync: &SyncRow) -> Result<Conditions> {
        let stored = match &sync.conditions {
            Some(own) => own.clone(),
            None => self.inner.db.setting(&keys::SYNC_CONDITIONS)?,
        };
        Ok(Conditions::from_json(&stored).unwrap_or_default())
    }

    /// Waits until no other run holds the folder of the hub or of any
    /// target, one inside it or one around it, then holds them all
    /// (SPEC §6.12).
    async fn hold(&self, hub: &Location, pairs: &[SyncPair]) -> Result<Held<'_>> {
        let mut wanted = vec![hub.clone()];
        for pair in pairs {
            wanted.push(self.inner.db.location(pair.target_location_id)?);
        }
        loop {
            let freed = self.inner.freed.notified();
            {
                let mut busy = self
                    .inner
                    .busy
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let free = |wanted: &Location| {
                    busy.iter()
                        .all(|busy| overlap(wanted, busy) == Overlap::Apart)
                };
                if wanted.iter().all(free) {
                    let locations = wanted.iter().map(|location| location.id).collect();
                    busy.append(&mut wanted);
                    return Ok(Held {
                        inner: &self.inner,
                        locations,
                    });
                }
            }
            freed.await;
        }
    }

    async fn run_pairs(
        &self,
        sync: &SyncRow,
        hub_location: &Location,
        pairs: &[SyncPair],
        run: RunId,
        options: &RunOptions,
        started: i64,
    ) -> Result<Vec<PairReport>> {
        let inner = &*self.inner;
        // SPEC §16.3: a condition known before the run starts is named
        // before anything is opened. When every target is held by one,
        // no store is asked for at all, so a wake with no network costs
        // nothing and cannot hang on a server that is not there.
        let conditions = self.conditions(sync)?;
        let mut held = Vec::new();
        for pair in pairs {
            let target = inner.db.location(pair.target_location_id)?;
            match pair_unmet(&conditions, &options.environment, hub_location, &target) {
                Some(unmet) => {
                    held.push(PairReport::ended(pair.id, RunResult::Waiting, unmet.code()))
                }
                None => break,
            }
        }
        if held.len() == pairs.len() {
            return Ok(held);
        }
        let hub = match inner.stores.open(hub_location).await {
            Ok(hub) => hub,
            Err(error) => {
                // Without the hub nothing can be planned. Waiting when it
                // is a matter of reach or a lock; failed otherwise.
                let (result, detail) = unopened(&error);
                return Ok(pairs
                    .iter()
                    .map(|pair| PairReport::ended(pair.id, result, detail))
                    .collect());
            }
        };
        // SPEC §10.4: a hub that would leave entries out of its listing is
        // not planned from. Every pair waits.
        if let Some(detail) = prepare::skipping_unreadable(&hub, Side::Hub) {
            return Ok(pairs
                .iter()
                .map(|pair| PairReport::ended(pair.id, RunResult::Waiting, detail.clone()))
                .collect());
        }
        let ctx = RunCtx {
            sync,
            hub_location,
            hub,
            run: Some(run),
            options,
            conditions,
            started,
        };

        // Scan and plan every pair before applying anything, so that a
        // guard stops the run before any side is changed (SPEC §6.9).
        let mut hub_scan = None;
        let mut slots: Vec<std::result::Result<Prepared, PairReport>> = Vec::new();
        for pair in pairs {
            match self.prepare(&ctx, pair, &mut hub_scan, true).await {
                Ok(prepared) => slots.push(Ok(prepared)),
                Err(PairSetup::Ended(report)) => slots.push(Err(*report)),
                Err(PairSetup::Error(error)) => return Err(error),
            }
        }
        let any_guard = slots.iter().any(|slot| {
            slot.as_ref()
                .is_ok_and(|p| !options.approval.open_guards(p.pair.id, &p.plan).is_empty())
        });
        if any_guard {
            let mut reports = Vec::new();
            for slot in slots {
                match slot {
                    Err(report) => reports.push(report),
                    Ok(prepared) => {
                        let guards = options
                            .approval
                            .open_guards(prepared.pair.id, &prepared.plan);
                        self.journal(run, prepared.pair.id, &prepared.plan).await?;
                        let mut report = PairReport::new(prepared.pair.id);
                        report.result = RunResult::StoppedByGuard;
                        report.summary = prepared.plan.summary;
                        report.detail = Some(if guards.is_empty() {
                            // Its own plan is safe; it waits for the pair
                            // that asked.
                            "held".to_owned()
                        } else {
                            guard_codes(&guards)
                        });
                        report.guards = guards;
                        reports.push(report);
                    }
                }
            }
            return Ok(reports);
        }

        // Apply, pair by pair, in the order the targets are listed
        // (SPEC §6.11).
        let mut reports: Vec<Option<PairReport>> = vec![None; slots.len()];
        let mut hub_dirty = false;
        let mut last_bringer: Option<usize> = None;
        let mut abort: Option<(RunResult, String)> = None;
        for (index, slot) in slots.into_iter().enumerate() {
            let prepared = match slot {
                Err(report) => {
                    reports[index] = Some(report);
                    continue;
                }
                Ok(prepared) => prepared,
            };
            if let Some((result, detail)) = &abort {
                reports[index] = Some(PairReport::ended(prepared.pair.id, *result, detail.clone()));
                continue;
            }
            // An earlier pair changed the hub: this pair's plan is of a
            // hub that no longer is. Scan and plan it again.
            let prepared = if hub_dirty {
                hub_scan = None;
                match self
                    .prepare(&ctx, &prepared.pair, &mut hub_scan, true)
                    .await
                {
                    Ok(prepared) => prepared,
                    Err(PairSetup::Ended(report)) => {
                        reports[index] = Some(*report);
                        continue;
                    }
                    Err(PairSetup::Error(error)) => return Err(error),
                }
            } else {
                prepared
            };
            // The plan that was checked before anything was applied is
            // not this one any more. A guard holds for the plan that is
            // about to be applied (P9), so it is asked again.
            if hub_dirty {
                let guards = options
                    .approval
                    .open_guards(prepared.pair.id, &prepared.plan);
                if !guards.is_empty() {
                    reports[index] = Some(self.held_by_guard(run, &prepared, guards).await?);
                    continue;
                }
            }
            let (report, stop) = self.apply_pair(&ctx, prepared, &mut hub_scan).await?;
            if report.changed_hub {
                hub_dirty = true;
                last_bringer = Some(index);
            }
            abort = run_level(&stop);
            reports[index] = Some(report);
        }

        // SPEC §6.11: if a later pair brought changes into the hub, the
        // earlier pairs are run once more. At most one extra pass.
        if let (Some(last), None) = (last_bringer, &abort) {
            for (index, pair) in pairs.iter().enumerate().take(last) {
                let ran = reports[index].as_ref().is_some_and(|r| {
                    matches!(r.result, RunResult::Done | RunResult::DoneWithIssues)
                });
                if !ran {
                    continue;
                }
                hub_scan = None;
                let prepared = match self.prepare(&ctx, pair, &mut hub_scan, true).await {
                    Ok(prepared) => prepared,
                    Err(PairSetup::Ended(ended)) => {
                        // What the pair did in its first pass stays in
                        // its report; only how it ended changes.
                        if let Some(first) = reports[index].as_mut() {
                            merge(first, *ended);
                        }
                        continue;
                    }
                    Err(PairSetup::Error(error)) => return Err(error),
                };
                let guards = options
                    .approval
                    .open_guards(prepared.pair.id, &prepared.plan);
                if !guards.is_empty() {
                    let held = self.held_by_guard(run, &prepared, guards).await?;
                    if let Some(first) = reports[index].as_mut() {
                        merge(first, held);
                    }
                    continue;
                }
                let (extra, stop) = self.apply_pair(&ctx, prepared, &mut hub_scan).await?;
                if let Some(first) = reports[index].as_mut() {
                    merge(first, extra);
                }
                if run_level(&stop).is_some() {
                    break;
                }
            }
        }
        Ok(reports.into_iter().flatten().collect())
    }

    /// A pair whose plan, made again after an earlier pair changed the
    /// hub, trips a guard nobody approved: the plan is kept in the journal
    /// for approval and nothing of it is applied (SPEC §6.9).
    async fn held_by_guard(
        &self,
        run: RunId,
        prepared: &Prepared,
        guards: Vec<Guard>,
    ) -> Result<PairReport> {
        self.journal(run, prepared.pair.id, &prepared.plan).await?;
        let mut report = PairReport::new(prepared.pair.id);
        report.result = RunResult::StoppedByGuard;
        report.summary = prepared.plan.summary;
        report.detail = Some(guard_codes(&guards));
        report.guards = guards;
        Ok(report)
    }

    /// Writes a plan into the run's journal and returns the items' rows.
    async fn journal(&self, run: RunId, pair: PairId, plan: &Plan) -> Result<Vec<RunItemId>> {
        let rows: Vec<NewRunItem> = plan
            .items
            .iter()
            .map(|item| {
                let mut row =
                    NewRunItem::new(pair, item.key.clone(), item.journal_action(), item.side());
                row.bytes = item.bytes();
                row.detail = Some(item.reason.code().to_owned());
                if let crate::plan::Action::Rename { from, .. } = &item.action {
                    // The path as it is on the side being renamed.
                    row.from_path = Some(from.path.as_str().to_owned());
                }
                row
            })
            .collect();
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let db = self.inner.db.clone();
        if rows.len() < 512 {
            return Ok(db.plan_items(run, &rows)?);
        }
        // Proportional to the plan: off the async threads
        // (docs/handoff/db.md).
        tokio::task::spawn_blocking(move || db.plan_items(run, &rows))
            .await
            .map_err(|error| Error::Task(error.to_string()))?
            .map_err(Error::from)
    }

    /// Applies a prepared pair: journal, apply, and plan again while an
    /// item found its file changed or a conflict was settled by renaming.
    async fn apply_pair(
        &self,
        ctx: &RunCtx<'_>,
        mut prepared: Prepared,
        hub_scan: &mut Option<Arc<prepare::Scan>>,
    ) -> Result<(PairReport, Option<Stop>)> {
        let inner = &*self.inner;
        let run = ctx
            .run
            .ok_or_else(|| Error::invalid("no_run", "applying needs a run"))?;
        let pair = prepared.pair.id;
        let mut report = PairReport::new(pair);
        report.summary = prepared.plan.summary;
        let stores = PairStores {
            hub: Arc::clone(&ctx.hub),
            target: Arc::clone(&prepared.target),
            hub_location: ctx.hub_location.id,
            target_location: prepared.pair.target_location_id,
        };
        let date = date_stamp(ctx.started, inner.config.utc_offset_minutes);
        let mut stop: Option<Stop> = None;
        loop {
            report.passes += 1;
            let plan = &prepared.plan;
            let ids = self.journal(run, pair, plan).await?;
            if !plan.bookkeeping.is_empty() {
                let db = inner.db.clone();
                let changes = plan.bookkeeping.clone();
                tokio::task::spawn_blocking(move || db.apply_snapshot_changes(pair, &changes))
                    .await
                    .map_err(|error| Error::Task(error.to_string()))??;
            }
            if report.passes == 1 {
                report.issues = plan.issues.len() as u64;
                self.report_issues(run, pair, &plan.issues)?;
            }
            let applier = Applier::new(
                inner,
                &stores,
                run,
                pair,
                &ctx.options.cancel,
                ctx.options.environment.parallel_transfers(),
                ctx.sync.use_trash,
                ctx.sync.trash_days,
                date.clone(),
                ctx.started,
            )
            .knowing(&prepared.ignore_files);
            let applied: Applied = applier.apply(plan, &ids).await;
            if applied.replan || applied.failed > 0 {
                // Something was not as the listing said. Whatever is
                // kept of either side is not to be trusted (SPEC §6.23).
                self.distrust(ctx.hub_location);
                self.distrust(&prepared.target_location);
            }
            report.done += applied.done;
            report.failed += applied.failed;
            report.skipped += applied.skipped;
            report.conflicts += applied.conflicts;
            report.open_conflicts += applied.open_conflicts;
            report.changed_hub |= applied.hub_changed;
            if applied.hub_changed {
                *hub_scan = None;
            }
            if let Some(why) = applied.stop {
                stop = Some(why);
                break;
            }
            if plan.first_run {
                // SPEC §6.10: the first run has finished for the pair.
                // From here on its snapshot is trusted.
                self.establish(ctx, &prepared).await?;
            }
            let again = plan.needs_follow_up || applied.replan;
            if !again || report.passes >= inner.config.max_passes {
                break;
            }
            prepared = match self.prepare(ctx, &prepared.pair, hub_scan, true).await {
                Ok(next) => next,
                Err(PairSetup::Ended(ended)) => {
                    report.result = ended.result;
                    report.detail = ended.detail;
                    return Ok((report, None));
                }
                Err(PairSetup::Error(error)) => return Err(error),
            };
            let guards = ctx.options.approval.open_guards(pair, &prepared.plan);
            if !guards.is_empty() {
                // What follows would trip a guard that nobody approved.
                self.journal(run, pair, &prepared.plan).await?;
                report.result = RunResult::StoppedByGuard;
                report.detail = Some(guard_codes(&guards));
                report.guards = guards;
                return Ok((report, None));
            }
            if prepared.plan.items.is_empty() && prepared.plan.bookkeeping.is_empty() {
                break;
            }
        }
        match &stop {
            None => {
                let clean = report.failed == 0
                    && report.skipped == 0
                    && report.conflicts == 0
                    && report.issues == 0;
                report.result = if clean {
                    RunResult::Done
                } else {
                    RunResult::DoneWithIssues
                };
            }
            Some(Stop::Cancelled) => {
                report.result = RunResult::Failed;
                report.detail = Some("cancelled".to_owned());
            }
            Some(Stop::Auth(side)) => {
                // SPEC §6.13: the run stops; the connection needs sign-in.
                report.result = RunResult::Failed;
                report.detail = Some(format!("auth:{side}"));
            }
            Some(Stop::Waiting(side, code)) => {
                report.result = RunResult::Waiting;
                report.detail = Some(format!("{code}:{side}"));
            }
            Some(Stop::Fatal(message)) => {
                return Err(Error::Task(message.clone()));
            }
        }
        Ok((report, stop))
    }

    fn report_issues(&self, run: RunId, pair: PairId, issues: &[PlanIssue]) -> Result<()> {
        let db = &self.inner.db;
        let now = self.inner.clock.now();
        let rows: Vec<ferry_db::NewIssue> = issues
            .iter()
            .map(|issue| {
                let mut row = ferry_db::NewIssue::new(issue.path.clone(), issue.code.clone());
                row.side = issue.side;
                row
            })
            .collect();
        // SPEC §6.5: each skipped file appears once in the Issues list,
        // and leaves it when a run no longer meets it.
        db.report_issues(pair, Some(run), &rows, now)?;
        db.clear_issues_not_seen_in(pair, run)?;
        Ok(())
    }
}

/// How many of a sync's runs are read to say where it stands.
const STANDING_HISTORY: u32 = 12;

/// The first condition of SPEC §5.4 that holds one pair back, of those
/// known before anything is opened.
pub(crate) fn pair_unmet(
    conditions: &Conditions,
    environment: &Environment,
    hub: &Location,
    target: &Location,
) -> Option<Unmet> {
    let needs_network = [hub, target]
        .iter()
        .any(|l| matches!(l.kind, LocationKind::Remote));
    unmet(conditions, environment, needs_network)
        .first()
        .copied()
}

/// Turns every pair a cancellation ended into one that waits for time
/// (SPEC §15.1). True when there was one.
fn cut_short(reports: &mut [PairReport]) -> bool {
    let mut any = false;
    for report in reports {
        let cancelled = report.result == RunResult::Failed
            && report
                .detail
                .as_deref()
                .is_some_and(|d| d == "cancelled" || d.starts_with("cancelled:"));
        if cancelled {
            report.result = RunResult::Waiting;
            report.detail = Some(OUT_OF_TIME.to_owned());
            any = true;
        }
    }
    any
}

/// Whether a stop ends the whole run, not only its pair: a cancellation,
/// or trouble with the hub, which every pair shares.
fn run_level(stop: &Option<Stop>) -> Option<(RunResult, String)> {
    match stop {
        Some(Stop::Cancelled) => Some((RunResult::Failed, "cancelled".to_owned())),
        Some(Stop::Auth(Side::Hub)) => Some((RunResult::Failed, "auth:hub".to_owned())),
        Some(Stop::Waiting(Side::Hub, code)) => Some((RunResult::Waiting, format!("{code}:hub"))),
        _ => None,
    }
}

/// How a store that could not be opened ends its pair: waiting when it is
/// a matter of reach or a lock (SPEC §16.3), failed otherwise.
pub(crate) fn unopened(error: &ferry_store::Error) -> (RunResult, &'static str) {
    let kind = error.kind();
    if error.reason() == Some(ferry_store::Reason::TailscaleOff) {
        // SPEC §8.8: not "the server did not answer". The run waits for
        // Tailscale, and says so.
        (RunResult::Waiting, "tailscale_off")
    } else if error.reason() == Some(ferry_store::Reason::FolderNotPicked) {
        // SPEC §13: nothing was tried. The run waits for a person.
        (RunResult::Waiting, "folder_not_picked")
    } else if kind.is_waiting() {
        (RunResult::Waiting, kind.code())
    } else if kind == ErrorKind::Cancelled {
        (RunResult::Failed, "cancelled")
    } else {
        (RunResult::Failed, crate::error::code_of(error))
    }
}

fn guard_codes(guards: &[Guard]) -> String {
    let mut codes: Vec<&str> = guards.iter().map(Guard::code).collect();
    codes.dedup();
    codes.join(",")
}

fn merge(first: &mut PairReport, extra: PairReport) {
    first.passes += extra.passes;
    first.done += extra.done;
    first.failed += extra.failed;
    first.skipped += extra.skipped;
    first.conflicts += extra.conflicts;
    first.open_conflicts += extra.open_conflicts;
    first.changed_hub |= extra.changed_hub;
    // The Issues list is of the plan applied last (SPEC §6.5): a name
    // that collides only since a later target brought it to the hub is
    // first met in the extra pass. A pass that ended before it applied
    // anything reported no issues and changes no count.
    if extra.passes > 0 {
        first.issues = extra.issues;
    }
    if extra.result != RunResult::Done {
        first.result = extra.result;
        first.detail = extra.detail;
        first.guards = extra.guards;
    }
}

/// One result for the run from its pairs' (SPEC §5.5).
fn overall(reports: &[PairReport]) -> (RunResult, Option<String>, Option<String>) {
    let has = |result: RunResult| reports.iter().any(|r| r.result == result);
    let all = |result: RunResult| reports.iter().all(|r| r.result == result);
    let detail_of = |result: RunResult| {
        reports
            .iter()
            .find(|r| r.result == result)
            .and_then(|r| r.detail.clone())
    };
    if has(RunResult::StoppedByGuard) && !has(RunResult::Done) && !has(RunResult::DoneWithIssues) {
        // The plan is kept for approval. The detail names every guard.
        let mut codes: Vec<String> = Vec::new();
        for report in reports {
            for guard in &report.guards {
                let code = guard.code().to_owned();
                if !codes.contains(&code) {
                    codes.push(code);
                }
            }
        }
        return (RunResult::StoppedByGuard, Some(codes.join(",")), None);
    }
    if has(RunResult::Failed)
        && (all(RunResult::Failed) || detail_of(RunResult::Failed).as_deref() == Some("cancelled"))
    {
        let detail = detail_of(RunResult::Failed);
        let code = detail
            .as_deref()
            .map(|d| d.split(':').next().unwrap_or(d).to_owned());
        return (RunResult::Failed, detail, code);
    }
    if all(RunResult::Waiting) {
        return (RunResult::Waiting, detail_of(RunResult::Waiting), None);
    }
    if all(RunResult::Done) {
        return (RunResult::Done, None, None);
    }
    // Some pairs ran; some are waiting, stopped or failed. The run did
    // work and has something to say (SPEC §6.11).
    if has(RunResult::Done) || has(RunResult::DoneWithIssues) {
        return (RunResult::DoneWithIssues, None, None);
    }
    if has(RunResult::Failed) {
        let detail = detail_of(RunResult::Failed);
        let code = detail
            .as_deref()
            .map(|d| d.split(':').next().unwrap_or(d).to_owned());
        return (RunResult::Failed, detail, code);
    }
    (RunResult::Waiting, detail_of(RunResult::Waiting), None)
}
