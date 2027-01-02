//! The transfer queue (SPEC §9.2).
//!
//! Everything the user does by hand that can take time is a *job*: a row in
//! the `transfer` table, so it outlives the app. Two jobs run at once; the
//! rest wait. A job is in one of the states of
//! [`TransferState`](ferry_db::TransferState):
//!
//! ```text
//! queued ──▶ running ──▶ done | failed | cancelled
//!    ▲          │  ▲
//!    │          ▼  │ resume
//!    └───── paused | interrupted (the app closed) | failed (retry)
//! ```
//!
//! **Resuming repeats the job from the top and skips what is already
//! done.** Nothing about single files is journalled. A copy finds the files
//! it finished by their size and modified time (SPEC §9.2); a move finds
//! its finished files gone from the source; a delete finds them gone. That
//! is what makes an interruption at any instant safe: there is no record
//! that can disagree with the stores.

mod copy;
mod delete;
mod hold;
mod import;
mod mobile;
mod verify;

pub use hold::Held;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ferry_db::{
    ClashPolicy, LED_ELSEWHERE, LocationId, NewTransfer, Page, PageRequest, Transfer, TransferId,
    TransferKind, TransferState,
};
use ferry_store::{CancelToken, Entry, Error, ErrorKind, RelPath, Result, StoreExt};
use futures_util::stream::{FuturesUnordered, StreamExt};
use tokio::sync::oneshot;

use crate::error::{DbResultExt, OpsError, OpsResult, rel, stops_the_job};
use crate::event::OpsEvent;
use crate::names::numbered_name;
use crate::ops::{Ops, Slot};
use crate::transfer::ProgressSink;
use crate::types::{Item, ItemKind, ItemRef};

pub use mobile::MobileDataQuestion;
pub use verify::{Difference, DifferenceKind};

/// What a job is doing right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobPhase {
    /// Not running: queued, paused, interrupted or finished.
    Idle,
    /// Looking at what there is to do and counting it.
    Preparing,
    /// Doing it.
    Working,
    /// Waiting for an answer: to a name clash, or to whether it may use
    /// mobile data.
    Asking,
}

/// One job in the Transfers sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The row. Stable for the life of the job.
    pub id: TransferId,
    /// Copy, move, delete, compress, extract or verify.
    pub kind: TransferKind,
    /// Where it is in its life.
    pub state: TransferState,
    /// What it is doing, while it runs.
    pub phase: JobPhase,
    /// Where the selection is.
    pub source: Option<LocationId>,
    /// The selected paths. For an extract: the zip, then the chosen entries.
    pub source_paths: Vec<String>,
    /// Where it goes.
    pub dest: Option<LocationId>,
    /// The folder it goes into; for a compress, the zip it makes.
    pub dest_path: Option<String>,
    /// What it does when a name is taken.
    pub clash: ClashPolicy,
    /// Bytes moved.
    pub bytes_done: u64,
    /// Bytes to move, once counted.
    pub bytes_total: Option<u64>,
    /// Files handled.
    pub files_done: u64,
    /// Files to handle, once counted.
    pub files_total: Option<u64>,
    /// The item being worked on.
    pub current: Option<String>,
    /// The question it is waiting on, when its phase is
    /// [`Asking`](JobPhase::Asking).
    pub question: Option<ClashQuestion>,
    /// What it would send and receive over mobile data, when it is waiting
    /// to be told that it may. [`Ops::use_mobile_data`] says so.
    pub mobile_data: Option<MobileDataQuestion>,
    /// Why it failed, as a stable code.
    pub error_code: Option<String>,
    /// The path it failed on.
    pub error_path: Option<String>,
    /// When it was queued, Unix milliseconds.
    pub created_at: i64,
    /// When it first ran.
    pub started_at: Option<i64>,
    /// When it finished.
    pub finished_at: Option<i64>,
}

impl Job {
    fn from_row(row: &Transfer) -> Self {
        Self {
            id: row.id,
            kind: row.kind,
            state: row.state,
            phase: JobPhase::Idle,
            source: row.source_location,
            source_paths: row.source_paths.clone(),
            dest: row.dest_location,
            dest_path: row.dest_path.clone(),
            clash: row.clash,
            bytes_done: row.bytes_done,
            bytes_total: row.bytes_total,
            files_done: row.files_done,
            files_total: row.files_total,
            current: None,
            question: None,
            mobile_data: None,
            error_code: row.error_code.clone(),
            error_path: row.error_path.clone(),
            created_at: row.created_at,
            started_at: row.started_at,
            finished_at: row.finished_at,
        }
    }

    /// Whether the job can be resumed: it is paused, was interrupted by
    /// the app closing, or failed.
    #[must_use]
    pub fn can_resume(&self) -> bool {
        if self.was_led_elsewhere() && self.kind != TransferKind::Upload {
            return false;
        }
        matches!(
            self.state,
            TransferState::Paused | TransferState::Interrupted | TransferState::Failed
        )
    }
}

impl Job {
    /// Whether it was ended because its location came to lead elsewhere.
    fn was_led_elsewhere(&self) -> bool {
        self.error_code.as_deref() == Some(LED_ELSEWHERE)
    }
}

/// How far a running job has got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobProgress {
    /// The job.
    pub job: TransferId,
    /// What it is doing.
    pub phase: JobPhase,
    /// Bytes moved, including the files in flight.
    pub bytes_done: u64,
    /// Bytes to move, once counted.
    pub bytes_total: Option<u64>,
    /// Files handled.
    pub files_done: u64,
    /// Files to handle, once counted.
    pub files_total: Option<u64>,
    /// The item being worked on.
    pub current: Option<String>,
}

/// The queue as a whole, for a badge or a summary line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueueSummary {
    /// Jobs running.
    pub running: u32,
    /// Jobs waiting their turn.
    pub queued: u32,
    /// Jobs paused or interrupted.
    pub held: u32,
    /// Bytes moved by the running and waiting jobs.
    pub bytes_done: u64,
    /// Bytes they will move in all; `None` while any is still counting.
    pub bytes_total: Option<u64>,
    /// Files they have handled.
    pub files_done: u64,
    /// Files they will handle; `None` while any is still counting.
    pub files_total: Option<u64>,
}

/// One item a job could not handle. The job went on (SPEC §9.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemFailure {
    /// The item, in the source location (or in the archive).
    pub path: String,
    /// Why.
    pub error: OpsError,
}

/// The question a job asks when a name is taken and its rule is to ask
/// (SPEC §9.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClashQuestion {
    /// The job that asks.
    pub job: TransferId,
    /// The item being brought in.
    pub incoming: Item,
    /// The item that already has the name.
    pub existing: Item,
}

/// An answer to a [`ClashQuestion`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashChoice {
    /// Replace the item that is there.
    Replace,
    /// Keep both: the incoming one gets a numbered name.
    KeepBoth,
    /// Leave this one out.
    Skip,
}

impl ClashChoice {
    fn as_policy(self) -> ClashPolicy {
        match self {
            Self::Replace => ClashPolicy::Replace,
            Self::KeepBoth => ClashPolicy::KeepBoth,
            Self::Skip => ClashPolicy::Skip,
        }
    }
}

/// What a job did, in more detail than its row holds. Kept in memory for
/// the most recent jobs of this launch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobReport {
    /// Files copied, moved, deleted, packed, unpacked or compared.
    pub handled: u64,
    /// Files left out: skipped by the clash rule, or already there.
    pub skipped: u64,
    /// Items that failed, in all.
    pub failure_count: u64,
    /// The first of them, up to [`JobReport::KEPT`].
    pub failures: Vec<ItemFailure>,
    /// For a verify: differences found, in all.
    pub difference_count: u64,
    /// The first of them, up to [`JobReport::KEPT`].
    pub differences: Vec<Difference>,
    /// For a verify: files found the same.
    pub same: u64,
    /// What the job made: the new zip, or the folder extracted into.
    pub created: Option<ItemRef>,
}

impl JobReport {
    /// How many failures and differences a report keeps in full.
    pub const KEPT: usize = 500;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Pause,
    Cancel,
    Shutdown,
}

/// The live half of a running job.
pub(crate) struct JobControl {
    pub(crate) id: TransferId,
    pub(crate) token: CancelToken,
    stop: Mutex<Option<Stop>>,
    bytes_done: AtomicU64,
    bytes_live: AtomicU64,
    /// The most ever reported, so the bar never runs backwards while a
    /// finished file passes from "in flight" to "done".
    bytes_shown: AtomicU64,
    files_done: AtomicU64,
    bytes_total: AtomicU64,
    files_total: AtomicU64,
    phase: Mutex<JobPhase>,
    current: Mutex<Option<String>>,
    policy: tokio::sync::Mutex<ClashPolicy>,
    pending: Mutex<Option<Pending>>,
    mobile: Mutex<Option<mobile::Asked>>,
    report: Mutex<JobReport>,
    last_event: Mutex<Instant>,
    last_saved: Mutex<Instant>,
}

struct Pending {
    question: ClashQuestion,
    answer: oneshot::Sender<(ClashChoice, bool)>,
}

const UNKNOWN: u64 = u64::MAX;

fn known(value: u64) -> Option<u64> {
    (value != UNKNOWN).then_some(value)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl JobControl {
    fn new(row: &Transfer) -> Self {
        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(60))
            .unwrap_or_else(Instant::now);
        Self {
            id: row.id,
            token: CancelToken::new(),
            stop: Mutex::new(None),
            bytes_done: AtomicU64::new(0),
            bytes_live: AtomicU64::new(0),
            bytes_shown: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(UNKNOWN),
            files_total: AtomicU64::new(UNKNOWN),
            phase: Mutex::new(JobPhase::Preparing),
            current: Mutex::new(None),
            policy: tokio::sync::Mutex::new(row.clash),
            pending: Mutex::new(None),
            mobile: Mutex::new(None),
            report: Mutex::new(JobReport::default()),
            last_event: Mutex::new(long_ago),
            last_saved: Mutex::new(Instant::now()),
        }
    }

    pub(crate) fn set_totals(&self, files: u64, bytes: u64) {
        self.files_total.store(files, Ordering::Relaxed);
        self.bytes_total.store(bytes, Ordering::Relaxed);
    }

    pub(crate) fn set_phase(&self, phase: JobPhase) {
        *lock(&self.phase) = phase;
    }

    pub(crate) fn set_current(&self, path: &RelPath) {
        *lock(&self.current) = Some(path.as_str().to_owned());
    }

    /// One file is finished, one way or another: it counts towards the
    /// total whether it was moved, skipped or failed, so the bar ends full.
    pub(crate) fn file_finished(&self, bytes: u64) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        self.bytes_done.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn handled(&self) {
        lock(&self.report).handled += 1;
    }

    pub(crate) fn skipped(&self) {
        lock(&self.report).skipped += 1;
    }

    pub(crate) fn created(&self, place: ItemRef) {
        lock(&self.report).created = Some(place);
    }

    pub(crate) fn with_report<T>(&self, change: impl FnOnce(&mut JobReport) -> T) -> T {
        change(&mut lock(&self.report))
    }

    fn snapshot(&self) -> JobProgress {
        let bytes_total = known(self.bytes_total.load(Ordering::Relaxed));
        let done =
            self.bytes_done.load(Ordering::Relaxed) + self.bytes_live.load(Ordering::Relaxed);
        let done = bytes_total.map_or(done, |total| done.min(total));
        let done = done.max(self.bytes_shown.fetch_max(done, Ordering::Relaxed));
        JobProgress {
            job: self.id,
            phase: *lock(&self.phase),
            // Bytes in flight can run past the count when a file grew after
            // it was counted; never show more than all of it.
            bytes_done: done,
            bytes_total,
            files_done: self.files_done.load(Ordering::Relaxed),
            files_total: known(self.files_total.load(Ordering::Relaxed)),
            current: lock(&self.current).clone(),
        }
    }

    fn overlay(&self, job: &mut Job) {
        let progress = self.snapshot();
        job.phase = progress.phase;
        job.bytes_done = progress.bytes_done;
        job.bytes_total = progress.bytes_total.or(job.bytes_total);
        job.files_done = progress.files_done;
        job.files_total = progress.files_total.or(job.files_total);
        job.current = progress.current;
        job.question = lock(&self.pending).as_ref().map(|p| p.question.clone());
        job.mobile_data = lock(&self.mobile).as_ref().map(|asked| asked.question);
    }
}

/// Feeds a job's byte count from a transfer in flight.
pub(crate) struct JobSink {
    pub(crate) ops: Ops,
    pub(crate) control: Arc<JobControl>,
}

impl ProgressSink for JobSink {
    fn moved(&self, delta: i64) {
        let live = &self.control.bytes_live;
        if delta >= 0 {
            live.fetch_add(delta.unsigned_abs(), Ordering::Relaxed);
        } else {
            // Saturating: a count is never driven below nothing.
            let mut now = live.load(Ordering::Relaxed);
            loop {
                let less = now.saturating_sub(delta.unsigned_abs());
                match live.compare_exchange_weak(now, less, Ordering::Relaxed, Ordering::Relaxed) {
                    Ok(_) => break,
                    Err(actual) => now = actual,
                }
            }
        }
        self.ops.progress(&self.control, false);
    }
}

/// The queue's memory: which jobs run, and what the recent ones did.
#[derive(Default)]
pub(crate) struct QueueState {
    running: Mutex<HashMap<TransferId, Arc<JobControl>>>,
    reports: Mutex<VecDeque<(TransferId, JobReport)>>,
    /// The paths of jobs that touch a location whose names are private
    /// (SPEC §10.5). Their rows in the database hold no path at all.
    sealed: Mutex<HashMap<TransferId, SealedNames>>,
    /// Locations no job may start on now ([`Ops::hold`]).
    held: Mutex<HashMap<u64, Vec<LocationId>>>,
    /// Asks before a job that carries more than this ([`Ops::ask_above`]).
    ask_above: tokio::sync::watch::Sender<Option<u64>>,
    /// The jobs a person let use mobile data, in this launch.
    agreed: Mutex<HashSet<TransferId>>,
}

/// What a sealed job's row would have held, had it been allowed to.
#[derive(Clone, Default)]
struct SealedNames {
    source_paths: Vec<String>,
    dest_path: Option<String>,
    error_path: Option<String>,
}

/// The "location" of files on the device that belong to no location: what
/// an import ([`Ops::import`]) reads from. A [`ClashQuestion`] of an import
/// names its incoming item with this and the file's name.
pub const DEVICE_FILES: LocationId = LocationId(0);

/// The error code of a job whose names did not outlive the launch that
/// queued it.
pub const NAMES_NOT_KEPT: &str = "names_not_kept";

/// A row stored without its paths. Every other job has at least one.
/// The folders a job may change, from its row alone: where it writes, and
/// for a move or a delete the folders its selection is in.
fn touched_by(row: &Transfer) -> Vec<(LocationId, String)> {
    let parent = |path: &str| {
        path.rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_owned()
    };
    let mut touched = Vec::new();
    if let (Some(location), Some(path)) = (row.dest_location, row.dest_path.as_deref()) {
        match row.kind {
            // The destination is a folder.
            TransferKind::Copy | TransferKind::Move | TransferKind::Upload => {
                touched.push((location, path.to_owned()));
            }
            // The destination is the archive, or the folder made for it.
            TransferKind::Compress | TransferKind::Extract => {
                touched.push((location, parent(path)));
            }
            _ => {}
        }
    }
    if let Some(location) = row.source_location {
        match row.kind {
            TransferKind::Move | TransferKind::Delete => {
                touched.extend(row.source_paths.iter().map(|path| (location, parent(path))));
            }
            // Beside the archive, when the row names no other place.
            TransferKind::Compress | TransferKind::Extract if row.dest_path.is_none() => {
                touched.extend(row.source_paths.iter().map(|path| (location, parent(path))));
            }
            _ => {}
        }
    }
    touched.sort();
    touched.dedup();
    touched
}

fn is_sealed(row: &Transfer) -> bool {
    row.source_paths.is_empty()
}

const REPORTS_KEPT: usize = 50;

/// What a clash was settled as, for the code doing the work.
pub(crate) enum Settled {
    /// A free numbered name.
    Renamed(RelPath),
    /// A resumed job found its own earlier copy under this name.
    AlreadyThere(RelPath),
}

/// The queue: starting jobs, and watching and steering them
/// (ARCHITECTURE §9.2: Operations).
impl Ops {
    /// Picks the queue up after a launch. Jobs that were running when the
    /// app last closed are marked interrupted and announced; they wait to
    /// be resumed (SPEC §9.2). Queued jobs start. Working copies past
    /// their time and thumbnail files nobody owns are swept.
    ///
    /// Call once, from inside the runtime.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn start(&self) -> OpsResult<()> {
        let db = &self.inner.db;
        let was_running: Vec<TransferId> = db
            .unfinished_transfers()?
            .into_iter()
            .filter(|t| t.state == TransferState::Running)
            .map(|t| t.id)
            .collect();
        db.interrupt_running_transfers()?;
        // A job on a vault kept its paths in memory only (SPEC §10.5), and
        // that memory is gone: it cannot be picked up, and says so.
        for row in db.unfinished_transfers()? {
            if is_sealed(&row) {
                db.fail_transfer(row.id, NAMES_NOT_KEPT, None, self.now())?;
            }
        }
        for id in was_running {
            self.emit(OpsEvent::JobChanged(self.job(id)?));
        }
        self.move_working_copies();
        let _ = self.clean_working_copies();
        let _ = self.sweep_thumbnails();
        self.pump();
        Ok(())
    }

    /// Stops every running job and marks it interrupted, as if the app had
    /// closed; each can be resumed. For the moment the system says the app
    /// is about to be suspended. Returns when the jobs have stopped.
    pub async fn shutdown(&self) {
        let running: Vec<Arc<JobControl>> =
            lock(&self.inner.queue.running).values().cloned().collect();
        for control in &running {
            *lock(&control.stop) = Some(Stop::Shutdown);
            control.token.cancel();
        }
        for _ in 0..500 {
            if lock(&self.inner.queue.running).is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Queues a copy of `paths` into the folder `dest_dir`
    /// (SPEC §9.1). Inside one location the store's own copy is used;
    /// across two, the bytes stream through the device.
    ///
    /// # Errors
    ///
    /// `Unsupported` for an empty selection or a malformed path;
    /// `NotFound` for a location that does not exist.
    pub fn copy(
        &self,
        source: LocationId,
        paths: Vec<String>,
        dest: LocationId,
        dest_dir: &str,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        self.enqueue(
            TransferKind::Copy,
            source,
            paths,
            Some((dest, dest_dir)),
            clash,
        )
    }

    /// Queues a move. Inside one location it is a rename. Across two, each
    /// file is copied, verified, and only then deleted from the source
    /// (SPEC §9.2).
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`].
    pub fn move_items(
        &self,
        source: LocationId,
        paths: Vec<String>,
        dest: LocationId,
        dest_dir: &str,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        self.enqueue(
            TransferKind::Move,
            source,
            paths,
            Some((dest, dest_dir)),
            clash,
        )
    }

    /// Queues a permanent delete (SPEC §9.1). The app has already shown
    /// the confirmation with the count; [`Ops::measure`] gives the count.
    /// Folders are emptied file by file, so an interrupted delete says
    /// exactly what is left (ARCHITECTURE §6.1).
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`]. Deleting a location's root is refused.
    pub fn delete(&self, location: LocationId, paths: Vec<String>) -> OpsResult<Job> {
        if paths.iter().any(String::is_empty) {
            return Err(OpsError::new(
                ErrorKind::Unsupported,
                "a location's root cannot be deleted",
            ));
        }
        self.enqueue(
            TransferKind::Delete,
            location,
            paths,
            None,
            ClashPolicy::Skip,
        )
    }

    /// Queues a comparison of two folders by content (SPEC §9.1). Changes
    /// nothing. The differences are in the job's [`JobReport`].
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`].
    pub fn verify(&self, first: &ItemRef, second: &ItemRef) -> OpsResult<Job> {
        self.enqueue(
            TransferKind::Verify,
            first.location,
            vec![first.path.clone()],
            Some((second.location, &second.path)),
            ClashPolicy::Skip,
        )
    }

    /// Makes a copy of one item beside it, under a numbered name
    /// (SPEC §9.1: duplicate). A job like any other, with the rule already
    /// set to keep both.
    ///
    /// # Errors
    ///
    /// As [`Ops::copy`].
    pub fn duplicate(&self, location: LocationId, path: &str) -> OpsResult<Job> {
        let parent = rel(path)?.parent().unwrap_or_default();
        self.enqueue(
            TransferKind::Copy,
            location,
            vec![path.to_owned()],
            Some((location, parent.as_str())),
            ClashPolicy::KeepBoth,
        )
    }

    pub(crate) fn enqueue(
        &self,
        kind: TransferKind,
        source: LocationId,
        paths: Vec<String>,
        dest: Option<(LocationId, &str)>,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        for path in &paths {
            rel(path)?;
        }
        self.enqueue_from(kind, Some(source), paths, dest, clash)
    }

    /// [`Ops::enqueue`] for a job whose selection may be outside every
    /// location (`source` is `None`): its paths are taken as they are.
    pub(crate) fn enqueue_from(
        &self,
        kind: TransferKind,
        source: Option<LocationId>,
        paths: Vec<String>,
        dest: Option<(LocationId, &str)>,
        clash: ClashPolicy,
    ) -> OpsResult<Job> {
        if paths.is_empty() {
            return Err(OpsError::new(ErrorKind::Unsupported, "nothing is selected"));
        }
        // A job that touches the inside of a vault stores no path: not
        // the vault's, and not the other side's either, which would name
        // what is in the vault just as well (SPEC §10.5).
        let stores = &self.inner.stores;
        let private = source.is_some_and(|location| stores.keeps_names_private(location))
            || dest.is_some_and(|(location, _)| stores.keeps_names_private(location));
        let sealed = private.then(|| SealedNames {
            source_paths: paths.clone(),
            dest_path: dest.map(|(_, path)| path.to_owned()),
            error_path: None,
        });
        let mut new = NewTransfer {
            kind,
            source_location: source,
            source_paths: if private { Vec::new() } else { paths },
            dest_location: None,
            dest_path: None,
            clash: ClashPolicy::Ask,
            bytes_total: None,
            files_total: None,
        };
        if let Some((location, path)) = dest {
            rel(path)?;
            new = new.to(location, if private { "" } else { path });
        }
        new.clash = clash;
        let row =
            self.inner
                .db
                .enqueue_transfer(&new, self.now())
                .map_err(|error| match error {
                    ferry_db::Error::InUse(_) => {
                        OpsError::new(ErrorKind::NotFound, "no such location")
                    }
                    other => OpsError::from(other),
                })?;
        if let Some(names) = sealed {
            lock(&self.inner.queue.sealed).insert(row.id, names);
        }
        let job = self.live(&row);
        self.emit(OpsEvent::JobChanged(job.clone()));
        self.pump();
        self.emit_queue();
        // The job may already be running; say so.
        self.job(job.id)
    }

    /// One job, with its live progress when it is running.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is none with this ID.
    pub fn job(&self, id: TransferId) -> OpsResult<Job> {
        let row = self.inner.db.transfer(id)?;
        Ok(self.live(&row))
    }

    /// A page of jobs, newest first: the Transfers sheet
    /// (ARCHITECTURE §9.2: list jobs).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn jobs(&self, page: PageRequest) -> OpsResult<Page<Job>> {
        let rows = self.inner.db.transfers(page)?;
        Ok(Page {
            items: rows.items.iter().map(|row| self.live(row)).collect(),
            next: rows.next,
        })
    }

    /// What a job did, item by item, when this launch still remembers it:
    /// the failed items, a verify's differences, what was made.
    #[must_use]
    pub fn job_report(&self, id: TransferId) -> Option<JobReport> {
        if let Some(control) = lock(&self.inner.queue.running).get(&id) {
            return Some(lock(&control.report).clone());
        }
        lock(&self.inner.queue.reports)
            .iter()
            .find(|(job, _)| *job == id)
            .map(|(_, report)| report.clone())
    }

    /// The queue as a whole.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn queue_summary(&self) -> OpsResult<QueueSummary> {
        let mut summary = QueueSummary {
            bytes_total: Some(0),
            files_total: Some(0),
            ..QueueSummary::default()
        };
        for row in self.inner.db.unfinished_transfers()? {
            let job = self.live(&row);
            match job.state {
                TransferState::Running => summary.running += 1,
                TransferState::Queued => summary.queued += 1,
                _ => {
                    summary.held += 1;
                    continue;
                }
            }
            summary.bytes_done += job.bytes_done;
            summary.files_done += job.files_done;
            summary.bytes_total = summary.bytes_total.zip(job.bytes_total).map(|(a, b)| a + b);
            summary.files_total = summary.files_total.zip(job.files_total).map(|(a, b)| a + b);
        }
        Ok(summary)
    }

    /// Pauses a job. A running job stops at the next piece of the file it
    /// is on; what it has finished stays finished.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job has already finished.
    pub fn pause(&self, id: TransferId) -> OpsResult<Job> {
        self.stop_job(id, Stop::Pause)
    }

    /// Cancels a job. Files already copied stay; the file in flight leaves
    /// nothing behind.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job has already finished.
    pub fn cancel(&self, id: TransferId) -> OpsResult<Job> {
        self.stop_job(id, Stop::Cancel)
    }

    /// Puts a paused, interrupted or failed job back in the queue. It
    /// starts again from the top and skips what is already done
    /// (SPEC §9.2).
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job is not one that can be resumed.
    pub fn resume(&self, id: TransferId) -> OpsResult<Job> {
        let job = self.job(id)?;
        if !job.can_resume() {
            let why = if job.was_led_elsewhere() {
                "the location of this job leads elsewhere now: start it again there".to_owned()
            } else {
                format!("a {} job cannot be resumed", job.state)
            };
            return Err(OpsError::new(ErrorKind::Conflict, why));
        }
        if job.source_paths.is_empty() {
            // Its paths were in memory only, and an earlier launch's.
            return Err(OpsError::new(
                ErrorKind::Conflict,
                "this job was on a vault, whose file names are never stored: start it again",
            ));
        }
        self.inner
            .db
            .set_transfer_state(id, TransferState::Queued, self.now())?;
        self.emit(OpsEvent::JobChanged(self.job(id)?));
        self.pump();
        self.emit_queue();
        self.job(id)
    }

    /// Answers the name-clash question a job is waiting on. With
    /// `apply_to_rest`, the answer becomes the job's rule and it does not
    /// ask again (SPEC §9.2).
    ///
    /// # Errors
    ///
    /// `NotFound` when the job is not running; `Conflict` when it is not
    /// asking anything.
    pub fn answer_clash(
        &self,
        id: TransferId,
        choice: ClashChoice,
        apply_to_rest: bool,
    ) -> OpsResult<()> {
        let control = lock(&self.inner.queue.running)
            .get(&id)
            .cloned()
            .ok_or_else(|| OpsError::new(ErrorKind::NotFound, "this job is not running"))?;
        let pending = lock(&control.pending)
            .take()
            .ok_or_else(|| OpsError::new(ErrorKind::Conflict, "this job is not asking anything"))?;
        // The job may have been cancelled a moment ago; then nobody listens.
        let _ = pending.answer.send((choice, apply_to_rest));
        Ok(())
    }

    /// Takes a finished job off the list.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the job has not finished: cancel it
    /// first.
    pub fn remove_job(&self, id: TransferId) -> OpsResult<()> {
        let job = self.job(id)?;
        if !job.state.is_finished() {
            return Err(OpsError::new(
                ErrorKind::Conflict,
                "the job has not finished",
            ));
        }
        self.inner.db.delete_transfer(id)?;
        lock(&self.inner.queue.sealed).remove(&id);
        lock(&self.inner.queue.agreed).remove(&id);
        Ok(())
    }

    /// Clears every finished job from the list. Returns how many went.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_finished_jobs(&self) -> OpsResult<u64> {
        let cleared = self.inner.db.clear_finished_transfers(None)?;
        let db = &self.inner.db;
        lock(&self.inner.queue.sealed).retain(|id, _| db.transfer(*id).is_ok());
        Ok(cleared)
    }

    /// Counts what is below some paths: files, folders and bytes. For the
    /// delete confirmation, which states the count (SPEC §9.1), and for
    /// Get Info on a folder.
    ///
    /// # Errors
    ///
    /// The store's error; `Cancelled` when the token is raised.
    pub async fn measure(
        &self,
        location: LocationId,
        paths: &[String],
        token: &CancelToken,
    ) -> OpsResult<Measure> {
        let store = self.store(location).await?;
        let mut measure = Measure::default();
        for path in paths {
            let entry = token.run(store.stat(&rel(path)?)).await?;
            measure.count(&entry);
            if entry.is_folder() {
                let mut walk = token.guard_entries(token.run(store.walk(&entry.path)).await?);
                while let Some(below) = futures_util::StreamExt::next(&mut walk).await {
                    measure.count(&below?);
                }
            }
        }
        Ok(measure)
    }

    // ------------------------------------------------------------ internals

    /// A row with the paths it was stored without, while this launch
    /// still has them.
    fn unsealed(&self, mut row: Transfer) -> Transfer {
        if is_sealed(&row)
            && let Some(names) = lock(&self.inner.queue.sealed).get(&row.id)
        {
            row.source_paths.clone_from(&names.source_paths);
            row.dest_path.clone_from(&names.dest_path);
            if row.error_code.is_some() {
                row.error_path.clone_from(&names.error_path);
            }
        }
        row
    }

    /// Records a job as failed. The path it failed on is stored unless
    /// the job is sealed, when it is kept in memory beside the others.
    fn record_failure(&self, id: TransferId, code: &str, path: Option<&str>, now: i64) {
        let mut sealed = lock(&self.inner.queue.sealed);
        let stored = match sealed.get_mut(&id) {
            Some(names) => {
                names.error_path = path.map(str::to_owned);
                None
            }
            None => path,
        };
        let _ = self.inner.db.fail_transfer(id, code, stored, now);
    }

    fn live(&self, row: &Transfer) -> Job {
        let row = &self.unsealed(row.clone());
        let mut job = Job::from_row(row);
        if let Some(control) = lock(&self.inner.queue.running).get(&row.id) {
            control.overlay(&mut job);
        }
        job
    }

    fn stop_job(&self, id: TransferId, stop: Stop) -> OpsResult<Job> {
        let job = self.job(id)?;
        if job.state.is_finished() {
            return Err(OpsError::new(
                ErrorKind::Conflict,
                "the job has already finished",
            ));
        }
        let running = lock(&self.inner.queue.running).get(&id).cloned();
        if let Some(control) = running {
            // The runner sees the token, stops, and records the state.
            let mut slot = lock(&control.stop);
            if *slot != Some(Stop::Cancel) {
                *slot = Some(stop);
            }
            drop(slot);
            control.token.cancel();
            return self.job(id);
        }
        let state = match stop {
            Stop::Pause => TransferState::Paused,
            Stop::Cancel => TransferState::Cancelled,
            Stop::Shutdown => TransferState::Interrupted,
        };
        self.inner.db.set_transfer_state(id, state, self.now())?;
        let job = self.job(id)?;
        self.emit(OpsEvent::JobChanged(job.clone()));
        self.emit_queue();
        Ok(job)
    }

    /// Starts queued jobs while there is room (SPEC §9.2: two at once).
    pub(crate) fn pump(&self) {
        let mut running = lock(&self.inner.queue.running);
        while running.len() < self.inner.config.jobs_at_once.max(1) {
            let Some(row) = self.next_to_run() else {
                break;
            };
            let row = self.unsealed(row);
            if is_sealed(&row) {
                // Queued by an earlier launch, on a vault: nothing says
                // what it was to copy. It ends here, and says why.
                let _ = self
                    .inner
                    .db
                    .fail_transfer(row.id, NAMES_NOT_KEPT, None, self.now());
                continue;
            }
            if self
                .inner
                .db
                .set_transfer_state(row.id, TransferState::Running, self.now())
                .is_err()
            {
                break;
            }
            let control = Arc::new(JobControl::new(&row));
            running.insert(row.id, Arc::clone(&control));
            let ops = self.clone();
            let touched = touched_by(&row);
            tokio::spawn(async move {
                let id = row.id;
                // The work runs in its own task so that a panic in it ends
                // one job, with a record, and not the queue.
                let work = tokio::spawn({
                    let (ops, control) = (ops.clone(), Arc::clone(&control));
                    async move { ops.execute(&row, &control).await }
                });
                let outcome = match work.await {
                    Ok(outcome) => outcome,
                    Err(_) => Err(Error::internal("the job stopped unexpectedly")),
                };
                let short = outcome.is_err() || lock(&control.report).failure_count > 0;
                if short {
                    // A job that ended early, or left some of its items
                    // undone, may have written before it did, and left by
                    // a road that announces nothing. The folders it was to
                    // change are taken as changed, so no list goes on
                    // showing them as they were.
                    for (location, folder) in &touched {
                        ops.folder_changed(*location, folder);
                    }
                }
                ops.finish(id, &control, outcome);
            });
        }
    }

    /// The queued job that has waited longest and is on nothing held.
    fn next_to_run(&self) -> Option<Transfer> {
        let held: Vec<LocationId> = lock(&self.inner.queue.held)
            .values()
            .flatten()
            .copied()
            .collect();
        if held.is_empty() {
            return self.inner.db.next_queued_transfer().ok().flatten();
        }
        let waiting = self.inner.db.unfinished_transfers().ok()?;
        waiting
            .into_iter()
            .find(|row| row.state == TransferState::Queued && !row.is_on(&held))
    }

    async fn execute(&self, row: &Transfer, control: &Arc<JobControl>) -> Result<()> {
        if let Ok(job) = self.job(row.id) {
            self.emit(OpsEvent::JobChanged(job));
        }
        // A job that has run before skips what it already did.
        let resumed = row.started_at.is_some();
        match row.kind {
            TransferKind::Copy => self.run_copy(row, control, false, resumed).await,
            TransferKind::Move => self.run_copy(row, control, true, resumed).await,
            TransferKind::Delete => self.run_delete(row, control).await,
            TransferKind::Verify => self.run_verify(row, control).await,
            TransferKind::Compress => self.run_compress(row, control).await,
            TransferKind::Extract => self.run_extract(row, control, resumed).await,
            TransferKind::Upload => self.run_import(row, control, resumed).await,
            other => Err(Error::unsupported(format!(
                "{other} jobs do not run through the queue"
            ))),
        }
    }

    fn finish(&self, id: TransferId, control: &Arc<JobControl>, outcome: Result<()>) {
        let now = self.now();
        let db = &self.inner.db;
        let progress = control.snapshot();
        let _ = db.note_transfer_progress(
            id,
            control.bytes_done.load(Ordering::Relaxed),
            progress.files_done,
            progress.bytes_total,
            progress.files_total,
        );
        let stop = *lock(&control.stop);
        let report = lock(&control.report).clone();
        let cancelled = outcome
            .as_ref()
            .is_err_and(|error| error.kind() == ErrorKind::Cancelled);
        let state = match (&outcome, stop) {
            (Err(_), Some(Stop::Pause)) if cancelled => TransferState::Paused,
            (Err(_), Some(Stop::Shutdown)) if cancelled => TransferState::Interrupted,
            (Err(_), _) if cancelled => TransferState::Cancelled,
            (Err(_), _) => TransferState::Failed,
            (Ok(()), _) if report.failure_count > 0 => TransferState::Failed,
            (Ok(()), _) => TransferState::Done,
        };
        match (&outcome, state) {
            (Err(error), TransferState::Failed) => {
                let error = OpsError::from(error);
                self.record_failure(id, &error.code, error.path.as_deref(), now);
            }
            (Ok(()), TransferState::Failed) => {
                // Finished, but not everything could be done. The first
                // failure names the job's error; the report has the rest.
                let first = report.failures.first();
                self.record_failure(
                    id,
                    first.map_or("internal", |f| f.error.code.as_str()),
                    first.map(|f| f.path.as_str()),
                    now,
                );
            }
            _ => drop(db.set_transfer_state(id, state, now)),
        }
        lock(&self.inner.queue.running).remove(&id);
        {
            let mut reports = lock(&self.inner.queue.reports);
            reports.retain(|(job, _)| *job != id);
            reports.push_back((id, report));
            while reports.len() > REPORTS_KEPT {
                reports.pop_front();
            }
        }
        if let Ok(job) = self.job(id) {
            self.emit(OpsEvent::JobChanged(job));
        }
        self.pump();
        self.emit_queue();
    }

    fn emit_queue(&self) {
        if let Ok(summary) = self.queue_summary() {
            self.emit(OpsEvent::QueueProgress(summary));
        }
    }

    /// Sends a progress event unless one went out a moment ago, and saves
    /// the numbers to the row now and then (the row is for a restart; the
    /// display runs on events).
    pub(crate) fn progress(&self, control: &JobControl, force: bool) {
        {
            let mut last = lock(&control.last_event);
            if !force && last.elapsed() < self.inner.config.progress_interval {
                return;
            }
            *last = Instant::now();
        }
        let progress = control.snapshot();
        let save = {
            let mut last = lock(&control.last_saved);
            let due = last.elapsed() >= Duration::from_secs(2);
            if due {
                *last = Instant::now();
            }
            due
        };
        if save {
            let _ = self.inner.db.note_transfer_progress(
                control.id,
                progress.bytes_done,
                progress.files_done,
                progress.bytes_total,
                progress.files_total,
            );
        }
        self.emit(OpsEvent::JobProgress(progress));
    }

    /// Records that one item failed and the job goes on; or, when the
    /// failure is one that will meet every remaining item too, hands it
    /// back to stop the job.
    pub(crate) fn item_failed(
        &self,
        control: &JobControl,
        path: &RelPath,
        error: Error,
    ) -> Result<()> {
        if stops_the_job(&error) {
            return Err(error.or_path(path));
        }
        let failure = ItemFailure {
            path: path.as_str().to_owned(),
            error: OpsError::from(error.or_path(path)),
        };
        {
            let mut report = lock(&control.report);
            report.failure_count += 1;
            if report.failures.len() < JobReport::KEPT {
                report.failures.push(failure.clone());
            }
        }
        self.emit(OpsEvent::JobItemFailed {
            job: control.id,
            failure,
        });
        Ok(())
    }

    /// Settles a name clash by the job's rule, asking when the rule is to
    /// ask (SPEC §9.2). Questions are asked one at a time; an answer given
    /// "for the rest" settles the ones that were waiting behind it.
    pub(crate) async fn settle_clash(
        &self,
        control: &JobControl,
        incoming: &Entry,
        incoming_location: LocationId,
        existing: &Entry,
        existing_location: LocationId,
    ) -> Result<ClashChoice> {
        let mut policy = control.policy.lock().await;
        let choice = match *policy {
            ClashPolicy::Replace => ClashChoice::Replace,
            ClashPolicy::KeepBoth => ClashChoice::KeepBoth,
            ClashPolicy::Skip => ClashChoice::Skip,
            ClashPolicy::Ask => {
                let question = ClashQuestion {
                    job: control.id,
                    incoming: Item::from_entry(incoming_location, incoming),
                    existing: Item::from_entry(existing_location, existing),
                };
                let (answer, asked) = oneshot::channel();
                *lock(&control.pending) = Some(Pending {
                    question: question.clone(),
                    answer,
                });
                let before = std::mem::replace(&mut *lock(&control.phase), JobPhase::Asking);
                self.emit(OpsEvent::JobNeedsAnswer(question));
                self.progress(control, true);
                let answered = control
                    .token
                    .run(async { asked.await.map_err(|_| Error::cancelled()) })
                    .await;
                *lock(&control.pending) = None;
                control.set_phase(before);
                let (choice, for_the_rest) = answered?;
                if for_the_rest {
                    *policy = choice.as_policy();
                    self.inner
                        .db
                        .set_transfer_clash(control.id, choice.as_policy())
                        .store_err()?;
                }
                choice
            }
        };
        Ok(choice)
    }

    /// Whether any job is running, or anything else is in the middle of
    /// putting a file in place.
    pub(crate) fn is_working(&self) -> bool {
        !lock(&self.inner.queue.running).is_empty()
            || self.inner.placing.load(Ordering::Relaxed) > 0
    }

    /// Finds a numbered name that is free beside `wanted` (SPEC §9.2: keep
    /// both). A resumed job may find the copy it made before the
    /// interruption under one of those names; `is_mine` says so.
    pub(crate) async fn free_name(
        &self,
        store: &dyn ferry_store::Store,
        wanted: &RelPath,
        is_folder: bool,
        token: &CancelToken,
        is_mine: impl Fn(&Entry) -> bool,
    ) -> Result<Settled> {
        let parent = wanted.parent().unwrap_or_default();
        for n in 2..10_000u32 {
            let candidate = parent.join(numbered_name(wanted.name(), is_folder, n))?;
            match token.run(store.try_stat(&candidate)).await? {
                None => return Ok(Settled::Renamed(candidate)),
                Some(found) if is_mine(&found) => return Ok(Settled::AlreadyThere(candidate)),
                Some(_) => {}
            }
        }
        Err(Error::conflict("no free name was found").with_path(wanted))
    }

    /// Waits for a transfer slot on each connection a file touches
    /// (ARCHITECTURE §6.4). Slots are taken in a fixed order, so two jobs
    /// copying in opposite directions cannot wait on each other for ever.
    pub(crate) async fn transfer_slots(
        &self,
        a: LocationId,
        b: LocationId,
        token: &CancelToken,
    ) -> Result<Vec<Slot>> {
        // Files on the device that belong to no location (an import) are
        // on no connection: only the other side has a limit.
        let mut limits = Vec::with_capacity(2);
        for location in [a, b] {
            if location == DEVICE_FILES {
                continue;
            }
            let limit = self.limit_for(location)?;
            if limits.iter().all(|(key, _)| *key != limit.0) {
                limits.push(limit);
            }
        }
        limits.sort_by_key(|(key, _)| *key);
        let mut permits = Vec::with_capacity(limits.len());
        for (_, limit) in limits {
            let permit = token
                .run(async {
                    limit
                        .slot()
                        .await
                        .ok_or_else(|| Error::internal("the transfer limit was closed"))
                })
                .await?;
            permits.push(permit);
        }
        Ok(permits)
    }
}

/// The next piece of a job's work to finish, with as many in flight as
/// `width` allows now: it is asked again each time, so a job that is
/// running follows a change of the network or the setting (SPEC §9.7).
pub(crate) async fn next_done<F: Future>(
    running: &mut FuturesUnordered<F>,
    waiting: &mut impl Iterator<Item = F>,
    width: usize,
) -> Option<F::Output> {
    while running.len() < width.max(1) {
        let Some(work) = waiting.next() else {
            break;
        };
        running.push(work);
    }
    running.next().await
}

/// What is below a selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Files, and links and other things that are not folders.
    pub files: u64,
    /// Folders, the selected ones included.
    pub folders: u64,
    /// Bytes in the files.
    pub bytes: u64,
}

impl Measure {
    fn count(&mut self, entry: &Entry) {
        if entry.is_folder() {
            self.folders += 1;
        } else {
            self.files += 1;
            self.bytes += entry.size.unwrap_or(0);
        }
    }
}

/// What a walk found below one selected item.
pub(crate) struct Tree {
    pub(crate) root: Entry,
    /// Everything below the root, each folder before its contents.
    pub(crate) below: Vec<Entry>,
}

impl Tree {
    pub(crate) fn files(&self) -> impl Iterator<Item = &Entry> {
        std::iter::once(&self.root)
            .chain(&self.below)
            .filter(|entry| !entry.is_folder())
    }
}

/// Whether an item is one this crate can carry: links are reported, never
/// followed (SPEC §6.3), a damaged entry cannot be read (SPEC §10.4), and
/// things with no content have nothing to carry.
///
/// A damaged entry is refused by name, `corrupt.damaged`, before a byte
/// of it is asked for: copying, moving, downloading, duplicating and
/// compressing all come through here. Deleting does not, and works.
pub(crate) fn uncarriable(entry: &Entry) -> Option<Error> {
    if entry.damaged {
        return Some(
            Error::corrupt("the file is damaged and cannot be read: it can only be deleted")
                .with_reason(ferry_store::Reason::Damaged)
                .with_path(&entry.path),
        );
    }
    match ItemKind::from(entry.kind) {
        ItemKind::File | ItemKind::Folder => None,
        ItemKind::Link => Some(
            Error::unsupported("links are not copied")
                .with_reason(ferry_store::Reason::IsALink)
                .with_path(&entry.path),
        ),
        ItemKind::Other => {
            Some(Error::unsupported("this item has no content to copy").with_path(&entry.path))
        }
    }
}
