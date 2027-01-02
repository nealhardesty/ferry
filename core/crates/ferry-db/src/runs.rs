//! Runs and the run journal: `run`, `run_item`.
//!
//! A run is one pass over one sync (SPEC §5.5). Its plan is written here as
//! run items before anything is applied, and each item is closed as its
//! action finishes. That is the journal.
//!
//! # The one transaction that matters
//!
//! **An item is marked done and its snapshot row is written in one
//! transaction** (SPEC §6.6 step 7, ARCHITECTURE §8). After a crash every
//! completed action is in the snapshot and every incomplete one is not, so
//! the next run simply plans again (P4).
//!
//! The API makes the rule impossible to break rather than merely
//! documented: the only way to mark an item done is [`Db::complete_item`],
//! and it takes the item's [`ItemOutcome`], which carries the snapshot
//! change. There is no call that sets the state to done by itself, and the
//! snapshot change is applied to the item's own pair, read from the item,
//! so it cannot land in another pair's snapshot either.
//!
//! # The life of an item
//!
//! ```text
//!            begin_item            complete_item (+ snapshot, trash, conflict)
//! planned ───────────────► running ───────────────────────────────► done
//!    │                      │  ▲
//!    │            fail_item │  │ begin_item (a retry)
//!    │                      ▼  │
//!    │                     failed
//!    └──────────────┬───────┘
//!                   ▼ skip_item
//!                skipped
//! ```
//!
//! # After a crash
//!
//! At start-up call [`Db::close_interrupted_runs`]. Every run that was
//! still open ends as failed with the code [`INTERRUPTED`]; items that were
//! in flight are marked failed with the same code, and items that had not
//! started stay planned, as the record of what the run did not reach.
//! [`Db::leftover_temp_files`] names the temporary files those items may
//! have left behind. Then run again: the planner reads the snapshot, which
//! holds exactly the actions that completed.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::conflicts::{ConflictResolution, NewConflict};
use crate::db::Db;
use crate::error::{Error, Result};
use crate::snapshot::{SnapshotChange, SnapshotEntry};
use crate::trash::NewTrashEntry;
use crate::types::{
    AsJson, Cols, ConflictId, Page, PageRequest, PairId, RunId, RunItemId, Side, SyncId,
    UnixMillis, int, text_enum,
};

/// The error code of a run, or an item, that was cut short by the app
/// being suspended or killed (SPEC §6.13).
pub const INTERRUPTED: &str = "interrupted";

text_enum!(
    /// What started a run (SPEC §5.3).
    RunTrigger {
        /// Pull to refresh, the Sync button, or Run Now.
        Manual => "manual",
        /// The app came to the foreground.
        OnOpen => "on_open",
        /// A file was saved, or a change feed reported something.
        OnChange => "on_change",
        /// The schedule.
        Scheduled => "scheduled",
        /// A Shortcuts action or an automation app (SPEC §21).
        Automation => "automation",
    }
);

text_enum!(
    /// How a run ended. Exactly one of five (SPEC §5.5).
    RunResult {
        /// Everything planned was applied.
        Done => "done",
        /// Applied, with conflicts, skipped files or failed items.
        DoneWithIssues => "done_with_issues",
        /// A condition was not met, or a side could not be reached. Not a
        /// failure (SPEC §16.3).
        Waiting => "waiting",
        /// A guard tripped (SPEC §6.9). The plan is kept for approval.
        StoppedByGuard => "stopped_by_guard",
        /// It could not finish.
        Failed => "failed",
    }
);

text_enum!(
    /// What a run item does. With [`RunItem::side`], the side it writes to,
    /// this is the whole vocabulary of SPEC §6.2.
    ItemAction {
        /// Copy the file to `side` from the other side. Also "restore".
        Copy => "copy",
        /// Move `side`'s copy to that side's trash.
        Trash => "trash",
        /// Delete `side`'s copy outright: only the remove step of an
        /// exclusion does this (SPEC §6.15).
        Delete => "delete",
        /// Rename `from_path` to `path` on `side` (SPEC §6.4).
        Rename => "rename",
        /// Create the folder on `side`.
        CreateDir => "create_dir",
        /// Remove the empty folder on `side`.
        RemoveDir => "remove_dir",
        /// Both sides already hold the same content: record it, copy
        /// nothing.
        Record => "record",
        /// The path is gone from both sides, or the mode says to let go:
        /// drop it from the snapshot.
        Forget => "forget",
        /// Raise a conflict, and apply the sync's rule for it (SPEC §6.7).
        Conflict => "conflict",
        /// Nothing can be done with the path; it is in the plan so that
        /// the run's report lists it (links, SPEC §6.3).
        Skip => "skip",
    }
);

text_enum!(
    /// Where a run item is in its life.
    ItemState {
        /// In the plan; not started.
        Planned => "planned",
        /// Started. After a crash this means "was in flight".
        Running => "running",
        /// Finished, and its snapshot change is committed.
        Done => "done",
        /// Gave up. The snapshot is untouched, so the next run tries again
        /// (SPEC §6.13).
        Failed => "failed",
        /// Deliberately not done; `detail` holds the reason code.
        Skipped => "skipped",
    }
);

impl ItemState {
    /// True while the item can still be worked on.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Planned | Self::Running | Self::Failed)
    }
}

/// The numbers in a run's history line ("14 down, 2 up, 1 conflict").
/// Computed from the journal when the run ends, so they survive the
/// journal being pruned.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCounts {
    /// Files copied to a target.
    pub files_to_target: u64,
    /// Files copied to the hub.
    pub files_to_hub: u64,
    /// Files moved to trash or deleted.
    pub trashed: u64,
    /// Renames applied.
    pub renamed: u64,
    /// Conflicts this run raised or met again.
    pub conflicts: u64,
    /// Items skipped.
    pub skipped: u64,
    /// Items that failed.
    pub failed: u64,
    /// Bytes copied to targets.
    pub bytes_to_target: u64,
    /// Bytes copied to the hub.
    pub bytes_to_hub: u64,
}

/// One run of a sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// The row.
    pub id: RunId,
    /// The sync.
    pub sync_id: SyncId,
    /// What started it.
    pub trigger: RunTrigger,
    /// When it started.
    pub started_at: UnixMillis,
    /// When it ended. `None` while it is open.
    pub ended_at: Option<UnixMillis>,
    /// How it ended. `None` while it is open.
    pub result: Option<RunResult>,
    /// The unmet condition, or the guard that tripped, as a code.
    pub detail: Option<String>,
    /// The error code, when it failed.
    pub error_code: Option<String>,
    /// What it did. Zero until it ends.
    pub counts: RunCounts,
    /// True once retention has removed the per-file detail (SPEC §5.6).
    pub items_pruned: bool,
}

impl Run {
    /// True while the run has not ended.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.ended_at.is_none()
    }

    /// How long it took, once it has ended.
    #[must_use]
    pub fn duration_ms(&self) -> Option<i64> {
        self.ended_at.map(|end| end - self.started_at)
    }
}

const RUN_COLS: &str = "id, sync_id, trigger, started_at, ended_at, result, detail, error_code, files_to_target, \
     files_to_hub, trashed, renamed, conflicts, skipped, failed, bytes_to_target, bytes_to_hub, items_pruned";

fn run_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let mut c = Cols::new(row);
    Ok(Run {
        id: c.get()?,
        sync_id: c.get()?,
        trigger: c.get()?,
        started_at: c.get()?,
        ended_at: c.get()?,
        result: c.get()?,
        detail: c.get()?,
        error_code: c.get()?,
        counts: RunCounts {
            files_to_target: c.get()?,
            files_to_hub: c.get()?,
            trashed: c.get()?,
            renamed: c.get()?,
            conflicts: c.get()?,
            skipped: c.get()?,
            failed: c.get()?,
            bytes_to_target: c.get()?,
            bytes_to_hub: c.get()?,
        },
        items_pruned: c.get()?,
    })
}

fn get_run(c: &Sqlite, id: RunId) -> Result<Run> {
    c.prepare_cached(&format!("SELECT {RUN_COLS} FROM run WHERE id = ?1"))?
        .query_row([id], run_row)
        .optional()?
        .ok_or_else(|| Error::not_found("run", id))
}

pub(crate) fn newest_run(c: &Sqlite, sync: SyncId) -> Result<Option<Run>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {RUN_COLS} FROM run WHERE sync_id = ?1 ORDER BY id DESC LIMIT 1"
    ))?
    .query_row([sync], run_row)
    .optional()?)
}

/// One action to put in a run's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRunItem {
    /// The pair it acts in.
    pub pair_id: PairId,
    /// The path, as the snapshot keys it.
    pub path: String,
    /// A rename's old path.
    pub from_path: Option<String>,
    /// What to do.
    pub action: ItemAction,
    /// The side the action writes to. `None` for actions that touch no
    /// file: record, forget, skip.
    pub side: Option<Side>,
    /// The bytes it will transfer, for progress and the space check
    /// (SPEC §6.17).
    pub bytes: u64,
    /// A reason code, for a skip or a conflict.
    pub detail: Option<String>,
}

impl NewRunItem {
    /// An action with no bytes and no detail.
    #[must_use]
    pub fn new(
        pair: PairId,
        path: impl Into<String>,
        action: ItemAction,
        side: Option<Side>,
    ) -> Self {
        Self {
            pair_id: pair,
            path: path.into(),
            from_path: None,
            action,
            side,
            bytes: 0,
            detail: None,
        }
    }

    /// A copy of `bytes` bytes to `to`.
    #[must_use]
    pub fn copy(pair: PairId, path: impl Into<String>, to: Side, bytes: u64) -> Self {
        Self {
            bytes,
            ..Self::new(pair, path, ItemAction::Copy, Some(to))
        }
    }

    /// A rename on `side`.
    #[must_use]
    pub fn rename(
        pair: PairId,
        from: impl Into<String>,
        to: impl Into<String>,
        side: Side,
    ) -> Self {
        Self {
            from_path: Some(from.into()),
            ..Self::new(pair, to, ItemAction::Rename, Some(side))
        }
    }

    /// Adds a reason code.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// One planned action in a run: a line of the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunItem {
    /// The row.
    pub id: RunItemId,
    /// The run.
    pub run_id: RunId,
    /// The pair it acts in.
    pub pair_id: PairId,
    /// Its place in the plan.
    pub seq: i64,
    /// The path.
    pub path: String,
    /// A rename's old path.
    pub from_path: Option<String>,
    /// What it does.
    pub action: ItemAction,
    /// The side it writes to.
    pub side: Option<Side>,
    /// Where it is in its life.
    pub state: ItemState,
    /// The bytes it was planned to transfer.
    pub bytes: u64,
    /// The bytes it has transferred.
    pub bytes_done: u64,
    /// How many times it was started.
    pub attempts: u32,
    /// Why it failed, as a code.
    pub error_code: Option<String>,
    /// A reason code, for a skip or a conflict.
    pub detail: Option<String>,
    /// The temporary file it is writing, while that file may exist
    /// (SPEC §6.6): a name in the destination's folder.
    pub temp_name: Option<String>,
    /// When it was last started.
    pub started_at: Option<UnixMillis>,
    /// When it was closed.
    pub finished_at: Option<UnixMillis>,
}

const ITEM_COLS: &str = "id, run_id, pair_id, seq, path, from_path, action, side, state, bytes, bytes_done, \
     attempts, error_code, detail, temp_name, started_at, finished_at";

fn item_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunItem> {
    let mut c = Cols::new(row);
    Ok(RunItem {
        id: c.get()?,
        run_id: c.get()?,
        pair_id: c.get()?,
        seq: c.get()?,
        path: c.get()?,
        from_path: c.get()?,
        action: c.get()?,
        side: c.get()?,
        state: c.get()?,
        bytes: c.get()?,
        bytes_done: c.get()?,
        attempts: c.get()?,
        error_code: c.get()?,
        detail: c.get()?,
        temp_name: c.get()?,
        started_at: c.get()?,
        finished_at: c.get()?,
    })
}

/// Everything that becomes true when an action finishes. Handed to
/// [`Db::complete_item`], which commits all of it with the item's new
/// state, or none of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemOutcome {
    /// The snapshot changes, applied in order to the item's pair. Usually
    /// one: the row for the path as both sides now are.
    pub snapshot: Vec<SnapshotChange>,
    /// Files the action moved to trash (SPEC §6.6 step 6).
    pub trash: Vec<NewTrashEntry>,
    /// A conflict the action raised.
    pub conflict: Option<NewConflict>,
    /// A conflict the action settled.
    pub resolves: Option<(ConflictId, ConflictResolution)>,
    /// The bytes actually transferred.
    pub bytes_done: u64,
}

impl ItemOutcome {
    /// The action left this row true: a copy, a record, a created folder.
    #[must_use]
    pub fn put(entry: SnapshotEntry) -> Self {
        Self {
            snapshot: vec![SnapshotChange::Put(entry)],
            ..Self::default()
        }
    }

    /// The path is no longer synced: trashed on the other side, or gone
    /// from both.
    #[must_use]
    pub fn forget(path: impl Into<String>) -> Self {
        Self {
            snapshot: vec![SnapshotChange::Forget(path.into())],
            ..Self::default()
        }
    }

    /// A rename or move was applied (SPEC §6.4). Covers a folder's whole
    /// subtree.
    #[must_use]
    pub fn moved(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self {
            snapshot: vec![SnapshotChange::Move {
                from: from.into(),
                to: to.into(),
            }],
            ..Self::default()
        }
    }

    /// The action finished and the snapshot stays as it is: a conflict
    /// raised and left open, where neither side was changed.
    #[must_use]
    pub fn unchanged() -> Self {
        Self::default()
    }

    /// Adds a snapshot change after the ones already there.
    #[must_use]
    pub fn and(mut self, change: SnapshotChange) -> Self {
        self.snapshot.push(change);
        self
    }

    /// Adds a file the action moved to trash.
    #[must_use]
    pub fn with_trash(mut self, entry: NewTrashEntry) -> Self {
        self.trash.push(entry);
        self
    }

    /// Adds the conflict the action raised.
    #[must_use]
    pub fn with_conflict(mut self, conflict: NewConflict) -> Self {
        self.conflict = Some(conflict);
        self
    }

    /// Adds the conflict the action settled.
    #[must_use]
    pub fn resolving(mut self, conflict: ConflictId, resolution: ConflictResolution) -> Self {
        self.resolves = Some((conflict, resolution));
        self
    }

    /// Sets the bytes transferred.
    #[must_use]
    pub fn with_bytes(mut self, bytes: u64) -> Self {
        self.bytes_done = bytes;
        self
    }
}

/// Which items of a run a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFilter {
    /// Only items in this state.
    pub state: Option<ItemState>,
    /// Only items of this pair.
    pub pair: Option<PairId>,
}

/// How far a run has got, from its journal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunProgress {
    /// Items not started.
    pub planned: u64,
    /// Items in flight.
    pub running: u64,
    /// Items finished.
    pub done: u64,
    /// Items that failed.
    pub failed: u64,
    /// Items skipped.
    pub skipped: u64,
    /// Bytes the plan will transfer in all.
    pub bytes_total: u64,
    /// Bytes transferred so far.
    pub bytes_done: u64,
}

impl RunProgress {
    /// Every item in the plan.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.planned + self.running + self.done + self.failed + self.skipped
    }
}

/// What an item's row says before it is changed.
struct ItemHead {
    run: RunId,
    pair: PairId,
    state: ItemState,
    run_ended: bool,
}

fn item_head(c: &Sqlite, item: RunItemId) -> Result<ItemHead> {
    c.prepare_cached(
        "SELECT i.run_id, i.pair_id, i.state, r.ended_at IS NOT NULL FROM run_item i JOIN run r ON r.id = i.run_id \
         WHERE i.id = ?1",
    )?
    .query_row([item], |r| Ok(ItemHead { run: r.get(0)?, pair: r.get(1)?, state: r.get(2)?, run_ended: r.get(3)? }))
    .optional()?
    .ok_or_else(|| Error::not_found("run_item", item))
}

/// The item must be open, in a run that is open.
fn open_item(c: &Sqlite, item: RunItemId, allowed: &[ItemState]) -> Result<ItemHead> {
    let head = item_head(c, item)?;
    if head.run_ended {
        return Err(Error::RunEnded(head.run.0));
    }
    if !allowed.contains(&head.state) {
        return Err(Error::ItemNotOpen {
            item: item.0,
            state: head.state.as_str().to_owned(),
        });
    }
    Ok(head)
}

fn open_run(c: &Sqlite, run: RunId) -> Result<Run> {
    let r = get_run(c, run)?;
    if r.is_open() {
        Ok(r)
    } else {
        Err(Error::RunEnded(run.0))
    }
}

/// Ends a run on the caller's transaction, computing its counts from the
/// journal.
fn end_run(
    c: &Sqlite,
    run: RunId,
    result: RunResult,
    detail: Option<&str>,
    error_code: Option<&str>,
    now: UnixMillis,
) -> Result<()> {
    c.prepare_cached(
        "UPDATE run SET ended_at = ?2, result = ?3, detail = ?4, error_code = ?5, \
         (files_to_target, files_to_hub, trashed, renamed, skipped, failed, bytes_to_target, bytes_to_hub) = \
         (SELECT ifnull(sum(state = 'done' AND action = 'copy' AND side = 'target'), 0), \
                 ifnull(sum(state = 'done' AND action = 'copy' AND side = 'hub'), 0), \
                 ifnull(sum(state = 'done' AND action IN ('trash', 'delete')), 0), \
                 ifnull(sum(state = 'done' AND action = 'rename'), 0), \
                 ifnull(sum(state = 'skipped'), 0), \
                 ifnull(sum(state = 'failed'), 0), \
                 ifnull(sum(CASE WHEN state = 'done' AND action = 'copy' AND side = 'target' THEN bytes_done END), 0), \
                 ifnull(sum(CASE WHEN state = 'done' AND action = 'copy' AND side = 'hub' THEN bytes_done END), 0) \
            FROM run_item WHERE run_id = ?1), \
         conflicts = (SELECT count(*) FROM conflict WHERE run_id = ?1) \
         WHERE id = ?1",
    )?
    .execute(params![run, now, result, detail, error_code])?;
    Ok(())
}

/// Runs.
impl Db {
    /// Opens a run of a sync.
    ///
    /// This crate does not decide whether a run may start: that only one
    /// run touches a location at a time (SPEC §6.12) is the engine's rule.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the sync does not exist.
    pub fn start_run(&self, sync: SyncId, trigger: RunTrigger, now: UnixMillis) -> Result<Run> {
        self.write(|tx| {
            tx.prepare_cached(
                "INSERT INTO run (sync_id, trigger, started_at) VALUES (?1, ?2, ?3)",
            )?
            .execute(params![sync, trigger, now])
            .map_err(|e| Error::from(e).on("run"))?;
            get_run(tx, RunId(tx.last_insert_rowid()))
        })
    }

    /// One run.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn run(&self, id: RunId) -> Result<Run> {
        self.read(|c| get_run(c, id))
    }

    /// A page of a sync's history, newest first (SPEC §5.6).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn runs(&self, sync: SyncId, page: PageRequest) -> Result<Page<Run>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<Run> = c
                .prepare_cached(&format!(
                    "SELECT {RUN_COLS} FROM run WHERE sync_id = ?1 AND (?2 IS NULL OR id < ?2) ORDER BY id DESC LIMIT ?3"
                ))?
                .query_map(params![sync, page.after, limit + 1], run_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |r| r.id.0))
        })
    }

    /// What a run last did with one path of a pair, of the runs that are
    /// remembered. What was only planned is not counted.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn last_item_at(&self, pair: PairId, path: &str) -> Result<Option<RunItem>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {ITEM_COLS} FROM run_item WHERE pair_id = ?1 AND path = ?2 \
                 AND state != 'planned' ORDER BY id DESC LIMIT 1"
            ))?
            .query_row(params![pair, path], item_row)
            .optional()?)
        })
    }

    /// A sync's newest run, open or ended.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn last_run(&self, sync: SyncId) -> Result<Option<Run>> {
        self.read(|c| newest_run(c, sync))
    }

    /// Every run that has not ended, oldest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn open_runs(&self) -> Result<Vec<Run>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {RUN_COLS} FROM run WHERE ended_at IS NULL ORDER BY id"
                ))?
                .query_map([], run_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Ends a run with its result. Its counts are computed from the
    /// journal here, in the same transaction.
    ///
    /// A run that ends as [`RunResult::StoppedByGuard`] or
    /// [`RunResult::Waiting`] keeps its plan: its items stay planned, and
    /// [`Db::reopen_run`] takes it up again.
    ///
    /// # Errors
    ///
    /// [`Error::RunEnded`] if it has already ended.
    pub fn finish_run(
        &self,
        run: RunId,
        result: RunResult,
        detail: Option<&str>,
        error_code: Option<&str>,
        now: UnixMillis,
    ) -> Result<Run> {
        self.write(|tx| {
            open_run(tx, run)?;
            end_run(tx, run, result, detail, error_code, now)?;
            get_run(tx, run)
        })
    }

    /// Opens an ended run again, to apply the plan it kept: the user
    /// approved a run stopped by a guard (SPEC §6.9), or a waiting run's
    /// connection came back (SPEC §6.13). Failed items become planned
    /// again; done and skipped ones stay closed.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID;
    /// [`Error::Invalid`] if its journal has been pruned.
    pub fn reopen_run(&self, run: RunId) -> Result<Run> {
        self.write(|tx| {
            let r = get_run(tx, run)?;
            if r.is_open() {
                return Ok(r);
            }
            if r.items_pruned {
                return Err(Error::Invalid("the run's journal has been pruned; it cannot be taken up again"));
            }
            tx.execute("UPDATE run SET ended_at = NULL, result = NULL, detail = NULL, error_code = NULL WHERE id = ?1", [run])?;
            tx.execute(
                "UPDATE run_item SET state = 'planned', error_code = NULL, finished_at = NULL \
                 WHERE run_id = ?1 AND state IN ('failed', 'running')",
                [run],
            )?;
            get_run(tx, run)
        })
    }

    /// Crash recovery, called once at start-up before anything runs: ends
    /// every run that was left open. Each ends as failed with the code
    /// [`INTERRUPTED`]; its in-flight items are marked failed with the same
    /// code and keep their temporary-file names
    /// ([`Db::leftover_temp_files`]).
    ///
    /// Nothing is lost by this (SPEC §6.13): every action that completed
    /// is in the snapshot, and the next run plans the rest again.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn close_interrupted_runs(&self, now: UnixMillis) -> Result<Vec<Run>> {
        self.write(|tx| {
            let open: Vec<RunId> = tx
                .prepare("SELECT id FROM run WHERE ended_at IS NULL ORDER BY id")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut closed = Vec::with_capacity(open.len());
            for run in open {
                tx.prepare_cached(
                    "UPDATE run_item SET state = 'failed', error_code = ?2, finished_at = ?3 \
                     WHERE run_id = ?1 AND state = 'running'",
                )?
                .execute(params![run, INTERRUPTED, now])?;
                end_run(tx, run, RunResult::Failed, None, Some(INTERRUPTED), now)?;
                closed.push(get_run(tx, run)?);
            }
            Ok(closed)
        })
    }
}

/// The journal.
impl Db {
    /// Appends actions to a run's plan, in order, in one transaction, and
    /// returns their IDs in the same order.
    ///
    /// # Errors
    ///
    /// [`Error::RunEnded`] if the run has ended; [`Error::InUse`] if an
    /// item names a pair that does not exist.
    pub fn plan_items(&self, run: RunId, items: &[NewRunItem]) -> Result<Vec<RunItemId>> {
        self.write(|tx| {
            open_run(tx, run)?;
            let mut seq: i64 = tx
                .prepare_cached("SELECT ifnull(max(seq), 0) FROM run_item WHERE run_id = ?1")?
                .query_row([run], |r| r.get(0))?;
            let mut ids = Vec::with_capacity(items.len());
            let mut insert = tx.prepare_cached(
                "INSERT INTO run_item (run_id, pair_id, seq, path, from_path, action, side, bytes, detail) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for item in items {
                seq += 1;
                insert
                    .execute(params![
                        run,
                        item.pair_id,
                        seq,
                        item.path,
                        item.from_path,
                        item.action,
                        item.side,
                        int(item.bytes)?,
                        item.detail
                    ])
                    .map_err(|e| Error::from(e).on("run_item"))?;
                ids.push(RunItemId(tx.last_insert_rowid()));
            }
            Ok(ids)
        })
    }

    /// Marks an item started, and records the temporary file it is about
    /// to write (SPEC §6.6 step 2), so that a crash leaves the name behind.
    /// Starting a failed item again is a retry (SPEC §6.13); each start
    /// counts as an attempt.
    ///
    /// # Errors
    ///
    /// [`Error::ItemNotOpen`] if the item is done or skipped;
    /// [`Error::RunEnded`] if its run has ended.
    pub fn begin_item(
        &self,
        item: RunItemId,
        temp_name: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            open_item(tx, item, &[ItemState::Planned, ItemState::Running, ItemState::Failed])?;
            tx.prepare_cached(
                "UPDATE run_item SET state = 'running', attempts = attempts + 1, temp_name = ifnull(?2, temp_name), \
                 error_code = NULL, started_at = ?3, finished_at = NULL WHERE id = ?1",
            )?
            .execute(params![item, temp_name, now])?;
            Ok(())
        })
    }

    /// Records how far an item's transfer has got, so that an interrupted
    /// large download can be resumed (SPEC §6.13). Call it sparingly: each
    /// call is a write.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is no such item.
    pub fn note_item_progress(&self, item: RunItemId, bytes_done: u64) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .prepare_cached(
                    "UPDATE run_item SET bytes_done = ?2 WHERE id = ?1 AND state = 'running'",
                )?
                .execute(params![item, int(bytes_done)?])?;
            if n == 0 {
                item_head(tx, item)?;
            }
            Ok(())
        })
    }

    /// **The transaction that matters.** Marks the item done and makes
    /// everything in `outcome` true, together or not at all: the snapshot
    /// changes, the trash records, the conflict raised or settled
    /// (SPEC §6.6 step 7).
    ///
    /// The snapshot changes are applied to the item's own pair. The item's
    /// temporary-file name is cleared: by now the file has been renamed
    /// into place.
    ///
    /// Call this only after the action is complete and verified in the
    /// stores. If the app dies before this returns, the item is not done
    /// and the snapshot does not have the row, so the next run plans the
    /// path again and finds the two sides already equal.
    ///
    /// # Errors
    ///
    /// [`Error::ItemNotOpen`] if the item is already done, failed without
    /// being begun again, or skipped: an item is completed once.
    /// [`Error::RunEnded`] if its run has ended. On any error nothing is
    /// changed.
    pub fn complete_item(
        &self,
        item: RunItemId,
        outcome: &ItemOutcome,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let head = open_item(tx, item, &[ItemState::Planned, ItemState::Running])?;
            tx.prepare_cached(
                "UPDATE run_item SET state = 'done', bytes_done = ?2, error_code = NULL, temp_name = NULL, \
                 finished_at = ?3 WHERE id = ?1",
            )?
            .execute(params![item, int(outcome.bytes_done)?, now])?;

            #[cfg(test)]
            failpoint::hit()?;

            crate::snapshot::apply_changes(tx, head.pair, &outcome.snapshot)?;
            crate::trash::record(tx, head.pair, &outcome.trash, Some(head.run), now)?;
            if let Some(conflict) = &outcome.conflict {
                crate::conflicts::raise(tx, head.pair, conflict, Some(head.run), now)?;
            }
            if let Some((conflict, resolution)) = outcome.resolves {
                crate::conflicts::resolve(tx, conflict, resolution, now)?;
            }
            Ok(())
        })
    }

    /// Marks an item failed, with an error code. **The snapshot is not
    /// touched**, so the next run tries the path again (SPEC §6.13). The
    /// item can be begun again within the same run.
    ///
    /// The temporary-file name is kept: remove the file, then call
    /// [`Db::clear_item_temp`].
    ///
    /// # Errors
    ///
    /// [`Error::ItemNotOpen`] if the item is done or skipped;
    /// [`Error::RunEnded`] if its run has ended.
    pub fn fail_item(&self, item: RunItemId, error_code: &str, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            open_item(tx, item, &[ItemState::Planned, ItemState::Running, ItemState::Failed])?;
            tx.prepare_cached("UPDATE run_item SET state = 'failed', error_code = ?2, finished_at = ?3 WHERE id = ?1")?
                .execute(params![item, error_code, now])?;
            Ok(())
        })
    }

    /// Closes an item without doing it, with a reason code: the path was
    /// re-classified, a name cannot be held, the user cancelled. **The
    /// snapshot is not touched.**
    ///
    /// # Errors
    ///
    /// [`Error::ItemNotOpen`] if the item is done or already skipped;
    /// [`Error::RunEnded`] if its run has ended.
    pub fn skip_item(&self, item: RunItemId, reason: &str, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            open_item(tx, item, &[ItemState::Planned, ItemState::Running, ItemState::Failed])?;
            tx.prepare_cached(
                "UPDATE run_item SET state = 'skipped', detail = ?2, error_code = NULL, finished_at = ?3 WHERE id = ?1",
            )?
            .execute(params![item, reason, now])?;
            Ok(())
        })
    }

    /// Forgets an item's temporary-file name, once the file is gone.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is no such item.
    pub fn clear_item_temp(&self, item: RunItemId) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .prepare_cached("UPDATE run_item SET temp_name = NULL WHERE id = ?1")?
                .execute([item])?;
            crate::accounts::changed_one(n, "run_item", item)
        })
    }

    /// One item.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn run_item(&self, item: RunItemId) -> Result<RunItem> {
        self.read(|c| {
            c.prepare_cached(&format!("SELECT {ITEM_COLS} FROM run_item WHERE id = ?1"))?
                .query_row([item], item_row)
                .optional()?
                .ok_or_else(|| Error::not_found("run_item", item))
        })
    }

    /// A page of a run's items in plan order: the per-file detail one tap
    /// below a history line (SPEC §5.6). The page's `next` is a position
    /// in the plan.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn run_items(
        &self,
        run: RunId,
        filter: ItemFilter,
        page: PageRequest,
    ) -> Result<Page<RunItem>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<RunItem> = c
                .prepare_cached(&format!(
                    "SELECT {ITEM_COLS} FROM run_item WHERE run_id = ?1 AND (?2 IS NULL OR state = ?2) \
                     AND (?3 IS NULL OR pair_id = ?3) AND seq > ifnull(?4, 0) ORDER BY seq LIMIT ?5"
                ))?
                .query_map(params![run, filter.state, filter.pair, page.after, limit + 1], item_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |i| i.seq))
        })
    }

    /// Every item of a run that is still to do, in plan order: planned,
    /// in flight, or failed and waiting for a retry. This is what a
    /// reopened run applies.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn unfinished_items(&self, run: RunId) -> Result<Vec<RunItem>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {ITEM_COLS} FROM run_item WHERE run_id = ?1 AND state IN ('planned', 'running', 'failed') \
                     ORDER BY seq"
                ))?
                .query_map([run], item_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Whether an item of a run failed for another reason than these codes.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn has_failed_item(&self, run: RunId, but_for: &[&str]) -> Result<bool> {
        self.read(|c| {
            let mut found = c.prepare_cached(
                "SELECT DISTINCT error_code FROM run_item WHERE run_id = ?1 AND state = 'failed'",
            )?;
            let mut codes = found.query([run])?;
            while let Some(row) = codes.next()? {
                let code: Option<String> = row.get(0)?;
                if code.is_none_or(|code| !but_for.contains(&code.as_str())) {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// How far a run has got.
    ///
    /// The live display is driven by events (ARCHITECTURE §5.2); this is
    /// for a screen that opens in the middle of a run.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn run_progress(&self, run: RunId) -> Result<RunProgress> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT ifnull(sum(state = 'planned'), 0), ifnull(sum(state = 'running'), 0), \
                 ifnull(sum(state = 'done'), 0), ifnull(sum(state = 'failed'), 0), ifnull(sum(state = 'skipped'), 0), \
                 ifnull(sum(bytes), 0), ifnull(sum(bytes_done), 0) FROM run_item WHERE run_id = ?1",
            )?
            .query_row([run], |r| {
                Ok(RunProgress {
                    planned: r.get(0)?,
                    running: r.get(1)?,
                    done: r.get(2)?,
                    failed: r.get(3)?,
                    skipped: r.get(4)?,
                    bytes_total: r.get(5)?,
                    bytes_done: r.get(6)?,
                })
            })?)
        })
    }

    /// The items of a pair, in any run, that never finished and may have
    /// left a temporary file behind (SPEC §6.6). The engine removes each
    /// file, or resumes into it (SPEC §6.13), and calls
    /// [`Db::clear_item_temp`]. Newest first, so a resumable download is
    /// found before its older attempts.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn leftover_temp_files(&self, pair: PairId) -> Result<Vec<RunItem>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {ITEM_COLS} FROM run_item WHERE pair_id = ?1 AND temp_name IS NOT NULL AND state != 'done' \
                     ORDER BY id DESC"
                ))?
                .query_map([pair], item_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }
}

/// A switch that makes [`Db::complete_item`] stop between marking the item
/// done and writing the snapshot, to prove the two cannot come apart.
/// How a run went for one target (SPEC §6.11): the run's result is one
/// word for all of them, and this is each one's own.
///
/// `guards` and `summary` are JSON the engine owns: the guards that
/// stopped the pair, with their numbers, and the numbers of its plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunPair {
    /// The run.
    pub run_id: RunId,
    /// The pair.
    pub pair_id: PairId,
    /// Its place among the sync's targets in that run.
    pub position: i64,
    /// How it ended for this pair.
    pub result: RunResult,
    /// The unmet condition, or the guards, as codes.
    pub detail: Option<String>,
    /// The guards that stopped it: a JSON array in the engine's form.
    /// Empty when none did.
    pub guards: serde_json::Value,
    /// The numbers of its plan, in the engine's form. `None` when the
    /// pair never got as far as a plan.
    pub summary: Option<serde_json::Value>,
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

const RUN_PAIR_COLS: &str = "run_id, pair_id, position, result, detail, guards, summary, done, failed, skipped, \
     conflicts, open_conflicts, issues";

fn run_pair_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RunPair> {
    let mut c = Cols::new(row);
    Ok(RunPair {
        run_id: c.get()?,
        pair_id: c.get()?,
        position: c.get()?,
        result: c.get()?,
        detail: c.get()?,
        guards: c.json()?,
        summary: c.opt_json()?,
        done: c.get()?,
        failed: c.get()?,
        skipped: c.get()?,
        conflicts: c.get()?,
        open_conflicts: c.get()?,
        issues: c.get()?,
    })
}

/// A run, target by target.
impl Db {
    /// Records how a run went for one pair. Recording the same pair of
    /// the same run again replaces what was recorded.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if there is no such run or pair.
    pub fn record_run_pair(&self, outcome: &RunPair) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached(&format!(
                "INSERT OR REPLACE INTO run_pair ({RUN_PAIR_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, \
                 ?11, ?12, ?13)"
            ))?
            .execute(params![
                outcome.run_id,
                outcome.pair_id,
                outcome.position,
                outcome.result,
                outcome.detail,
                AsJson(&outcome.guards),
                outcome.summary.as_ref().map(AsJson),
                outcome.done,
                outcome.failed,
                outcome.skipped,
                outcome.conflicts,
                outcome.open_conflicts,
                outcome.issues,
            ])
            .map_err(|e| Error::from(e).on("run_pair"))?;
            Ok(())
        })
    }

    /// How a run went for each of its targets, in the order they ran.
    /// Empty for a run made before this was recorded (schema 1), and for
    /// one still open.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn run_pairs(&self, run: RunId) -> Result<Vec<RunPair>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {RUN_PAIR_COLS} FROM run_pair WHERE run_id = ?1 ORDER BY position, pair_id"
                ))?
                .query_map([run], run_pair_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }
}

#[cfg(test)]
pub(crate) mod failpoint {
    use std::cell::Cell;

    use crate::error::{Error, Result};

    #[derive(Clone, Copy)]
    pub(crate) enum Stop {
        /// Return an error, as a failed statement would.
        Error,
        /// End the process on the spot, as the system killing the app would.
        Abort,
    }

    thread_local! {
        static ARMED: Cell<Option<Stop>> = const { Cell::new(None) };
    }

    pub(crate) fn arm(stop: Stop) {
        ARMED.with(|a| a.set(Some(stop)));
    }

    pub(crate) fn hit() -> Result<()> {
        match ARMED.with(Cell::take) {
            None => Ok(()),
            Some(Stop::Error) => Err(Error::Invalid("failpoint")),
            Some(Stop::Abort) => std::process::abort(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::conflicts::ConflictKind;
    use crate::exclusions::{NewExclusion, NewIssue};
    use crate::syncs::tests::{entry, fixture};
    use crate::types::{EntryKind, SideState};

    #[test]
    fn a_run_is_remembered_target_by_target() {
        let db = Db::open_in_memory().unwrap();
        let (sync, first) = fixture(&db);
        let other = db
            .create_location(
                &crate::locations::LocationSpec::device("Other", "/other"),
                1,
            )
            .unwrap();
        let second = db.add_pair(sync.id, other.id, 2).unwrap();
        let run = db.start_run(sync.id, RunTrigger::Manual, 10).unwrap();
        assert!(db.run_pairs(run.id).unwrap().is_empty());

        let mut waited = RunPair {
            run_id: run.id,
            pair_id: second.id,
            position: 1,
            result: RunResult::Waiting,
            detail: Some("locked".into()),
            guards: serde_json::json!([]),
            summary: None,
            done: 0,
            failed: 0,
            skipped: 0,
            conflicts: 0,
            open_conflicts: 0,
            issues: 0,
        };
        let stopped = RunPair {
            pair_id: first.id,
            position: 0,
            result: RunResult::StoppedByGuard,
            detail: Some("too_many_deletes".into()),
            guards: serde_json::json!([{ "too_many_deletes": { "side": "target", "removes": 40, "files": 50, "percent": 25 } }]),
            summary: Some(serde_json::json!({ "removes_on_target": 40 })),
            issues: 2,
            ..waited.clone()
        };
        db.record_run_pair(&waited).unwrap();
        db.record_run_pair(&stopped).unwrap();
        assert_eq!(
            db.run_pairs(run.id).unwrap(),
            [stopped.clone(), waited.clone()]
        );

        // Recording the same pair again replaces its row.
        waited.result = RunResult::Done;
        waited.detail = None;
        waited.done = 7;
        db.record_run_pair(&waited).unwrap();
        assert_eq!(db.run_pairs(run.id).unwrap(), [stopped, waited.clone()]);

        // A run or a pair that does not exist is refused, not invented.
        let stray = RunPair {
            run_id: RunId(999),
            ..waited.clone()
        };
        assert!(matches!(
            db.record_run_pair(&stray),
            Err(Error::InUse("run_pair"))
        ));

        // The rows go with the pair, and with the run.
        db.remove_pair(second.id, 15).unwrap();
        assert_eq!(db.run_pairs(run.id).unwrap().len(), 1);
        db.finish_run(run.id, RunResult::StoppedByGuard, None, None, 20)
            .unwrap();
        db.clear_history(sync.id, 30).unwrap();
        assert!(db.run_pairs(run.id).unwrap().is_empty());
    }

    /// Gives a sync one of everything it can own, through the public API.
    pub(crate) fn populate(db: &Db, sync: SyncId, pair: PairId) {
        db.apply_snapshot_changes(pair, &[SnapshotChange::Put(entry("seen", 1))])
            .unwrap();
        let run = db.start_run(sync, RunTrigger::Manual, 100).unwrap();
        let ids = db
            .plan_items(
                run.id,
                &[
                    NewRunItem::copy(pair, "copied", Side::Target, 7),
                    NewRunItem::new(pair, "left", ItemAction::Skip, None),
                ],
            )
            .unwrap();
        db.begin_item(ids[0], Some(".copied.~tmp-1"), 101).unwrap();
        let outcome = ItemOutcome::put(entry("copied", 7))
            .with_bytes(7)
            .with_trash(NewTrashEntry::file(
                Side::Target,
                "copied",
                ".sync-trash/d/copied",
                Some(3),
                102,
                30,
            ))
            .with_conflict(NewConflict::new(
                "clash",
                ConflictKind::BothChanged,
                SideState::default(),
                SideState::default(),
            ));
        db.complete_item(ids[0], &outcome, 102).unwrap();
        db.report_issues(
            pair,
            Some(run.id),
            &[NewIssue::new("bad:name", "name_not_allowed")],
            103,
        )
        .unwrap();
        db.add_exclusion(
            &NewExclusion {
                sync_id: sync,
                pair_id: Some(pair),
                path: "movies".into(),
                kind: EntryKind::Folder,
                store_id: None,
                kept_copies: false,
            },
            104,
        )
        .unwrap();
        db.finish_run(run.id, RunResult::DoneWithIssues, None, None, 105)
            .unwrap();
    }

    fn planned(db: &Db) -> (SyncId, PairId, RunId, Vec<RunItemId>) {
        let (sync, pair) = fixture(db);
        let run = db.start_run(sync.id, RunTrigger::Manual, 100).unwrap();
        let ids = db
            .plan_items(
                run.id,
                &[
                    NewRunItem::copy(pair.id, "a.txt", Side::Target, 10),
                    NewRunItem::copy(pair.id, "b.txt", Side::Hub, 20),
                    NewRunItem::new(pair.id, "c.txt", ItemAction::Trash, Some(Side::Target)),
                    NewRunItem::rename(pair.id, "old", "new", Side::Target),
                    NewRunItem::new(pair.id, "link", ItemAction::Skip, None).with_detail("link"),
                ],
            )
            .unwrap();
        (sync.id, pair.id, run.id, ids)
    }

    #[test]
    fn a_plan_is_journalled_in_order() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair, run, ids) = planned(&db);
        let r = db.run(run).unwrap();
        assert!(r.is_open());
        assert_eq!(
            (r.sync_id, r.trigger, r.started_at, r.result),
            (sync, RunTrigger::Manual, 100, None)
        );
        assert_eq!(db.open_runs().unwrap(), vec![r.clone()]);
        assert_eq!(db.last_run(sync).unwrap(), Some(r));

        let items = db
            .run_items(run, ItemFilter::default(), PageRequest::first(100))
            .unwrap()
            .items;
        assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), ids);
        assert_eq!(
            items.iter().map(|i| i.seq).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        assert!(
            items
                .iter()
                .all(|i| i.state == ItemState::Planned && i.pair_id == pair && i.attempts == 0)
        );
        assert_eq!(
            (items[3].from_path.as_deref(), items[3].path.as_str()),
            (Some("old"), "new")
        );
        assert_eq!(
            (items[1].action, items[1].side, items[1].bytes),
            (ItemAction::Copy, Some(Side::Hub), 20)
        );
        assert_eq!(items[4].detail.as_deref(), Some("link"));
        assert_eq!(db.run_item(ids[2]).unwrap(), items[2]);

        // A second batch continues the numbering.
        let more = db
            .plan_items(run, &[NewRunItem::new(pair, "d", ItemAction::Forget, None)])
            .unwrap();
        assert_eq!(db.run_item(more[0]).unwrap().seq, 6);

        let p = db.run_progress(run).unwrap();
        assert_eq!(
            (p.planned, p.total(), p.bytes_total, p.bytes_done),
            (6, 6, 30, 0)
        );

        assert!(matches!(
            db.plan_items(
                run,
                &[NewRunItem::new(PairId(404), "x", ItemAction::Forget, None)]
            ),
            Err(Error::InUse("run_item"))
        ));
        assert!(matches!(
            db.start_run(SyncId(404), RunTrigger::Manual, 1),
            Err(Error::InUse("run"))
        ));
        assert!(db.run(RunId(404)).unwrap_err().is_not_found());
        assert!(db.run_item(RunItemId(404)).unwrap_err().is_not_found());
    }

    #[test]
    fn completing_an_item_writes_its_snapshot_row_trash_and_conflict_together() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair, run, ids) = planned(&db);
        db.begin_item(ids[0], Some(".a.txt.~tmp-9"), 110).unwrap();
        let running = db.run_item(ids[0]).unwrap();
        assert_eq!(
            (running.state, running.attempts, running.started_at),
            (ItemState::Running, 1, Some(110))
        );
        assert_eq!(running.temp_name.as_deref(), Some(".a.txt.~tmp-9"));
        db.note_item_progress(ids[0], 4).unwrap();
        assert_eq!(db.run_item(ids[0]).unwrap().bytes_done, 4);

        let outcome = ItemOutcome::put(entry("a.txt", 10))
            .with_bytes(10)
            .with_trash(NewTrashEntry::file(
                Side::Target,
                "a.txt",
                ".sync-trash/d/a.txt",
                Some(8),
                120,
                30,
            ))
            .with_conflict(NewConflict::new(
                "a.txt",
                ConflictKind::BothChanged,
                SideState::file(1, 1),
                SideState::file(2, 2),
            ));
        db.complete_item(ids[0], &outcome, 120).unwrap();

        let done = db.run_item(ids[0]).unwrap();
        assert_eq!(
            (done.state, done.bytes_done, done.finished_at),
            (ItemState::Done, 10, Some(120))
        );
        assert_eq!(
            done.temp_name, None,
            "the temporary file was renamed into place"
        );
        assert_eq!(
            db.snapshot_entry(pair, "a.txt").unwrap(),
            Some(entry("a.txt", 10))
        );
        let trash = db
            .trash_entries(pair, PageRequest::default())
            .unwrap()
            .items;
        assert_eq!(
            (trash.len(), trash[0].run_id, trash[0].trashed_at),
            (1, Some(run), 120)
        );
        let conflict = db.open_conflict_at(pair, "a.txt").unwrap().unwrap();
        assert_eq!(conflict.run_id, Some(run));

        // An item is completed once.
        assert!(matches!(
            db.complete_item(ids[0], &ItemOutcome::unchanged(), 130),
            Err(Error::ItemNotOpen { .. })
        ));
        assert!(matches!(
            db.begin_item(ids[0], None, 130),
            Err(Error::ItemNotOpen { .. })
        ));
        assert!(matches!(
            db.fail_item(ids[0], "x", 130),
            Err(Error::ItemNotOpen { .. })
        ));
        assert!(matches!(
            db.skip_item(ids[0], "x", 130),
            Err(Error::ItemNotOpen { .. })
        ));
        assert!(
            db.complete_item(RunItemId(404), &ItemOutcome::unchanged(), 1)
                .unwrap_err()
                .is_not_found()
        );

        // An item can be completed without being begun: a record needs no transfer.
        db.complete_item(
            ids[1],
            &ItemOutcome::put(entry("b.txt", 20)).with_bytes(20),
            131,
        )
        .unwrap();

        // A later item settles the conflict, in its own transaction.
        db.complete_item(
            ids[2],
            &ItemOutcome::forget("c.txt").resolving(conflict.id, ConflictResolution::KeepHub),
            132,
        )
        .unwrap();
        assert_eq!(db.open_conflict_count(None).unwrap(), 0);
    }

    #[test]
    fn a_rename_moves_the_snapshot_rows_in_the_items_transaction() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair, _, ids) = planned(&db);
        db.apply_snapshot_changes(
            pair,
            &[
                SnapshotChange::Put(entry("old", 1)),
                SnapshotChange::Put(entry("old/x", 2)),
            ],
        )
        .unwrap();
        db.complete_item(
            ids[3],
            &ItemOutcome::moved("old", "new").and(SnapshotChange::Put(entry("new/x", 3))),
            1,
        )
        .unwrap();
        let rows = db.load_snapshot(pair).unwrap();
        assert_eq!(
            rows.iter()
                .map(|e| (e.path.as_str(), e.hub.size))
                .collect::<Vec<_>>(),
            [("new", Some(1)), ("new/x", Some(3))]
        );
    }

    #[test]
    fn if_the_transaction_fails_midway_the_item_is_not_done_and_the_snapshot_has_no_row() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair, _, ids) = planned(&db);
        db.begin_item(ids[0], Some(".tmp"), 110).unwrap();
        let before = db.run_item(ids[0]).unwrap();

        failpoint::arm(failpoint::Stop::Error);
        let outcome = ItemOutcome::put(entry("a.txt", 10)).with_bytes(10);
        assert!(matches!(
            db.complete_item(ids[0], &outcome, 120),
            Err(Error::Invalid("failpoint"))
        ));
        assert_eq!(
            db.run_item(ids[0]).unwrap(),
            before,
            "the item is exactly as it was"
        );
        assert_eq!(db.snapshot_entry(pair, "a.txt").unwrap(), None);

        // A failure after the item was marked, in the outcome itself: the
        // same. Here the trash row cannot be stored.
        let bad = ItemOutcome::put(entry("a.txt", 10)).with_trash(NewTrashEntry {
            side: Side::Hub,
            original_path: "a.txt".into(),
            trash_path: "t".into(),
            kind: EntryKind::File,
            size: Some(u64::MAX),
            expires_at: 0,
        });
        assert!(matches!(
            db.complete_item(ids[0], &bad, 120),
            Err(Error::Unstorable(_))
        ));
        assert_eq!(db.run_item(ids[0]).unwrap(), before);
        assert_eq!(
            db.snapshot_entry(pair, "a.txt").unwrap(),
            None,
            "the snapshot change was rolled back with it"
        );

        // And it still completes afterwards.
        db.complete_item(ids[0], &outcome, 121).unwrap();
        assert_eq!(db.run_item(ids[0]).unwrap().state, ItemState::Done);
        assert!(db.snapshot_entry(pair, "a.txt").unwrap().is_some());
    }

    #[test]
    fn failing_and_skipping_leave_the_snapshot_alone_and_a_failed_item_can_be_retried() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair, run, ids) = planned(&db);
        db.begin_item(ids[0], Some(".tmp-1"), 110).unwrap();
        db.fail_item(ids[0], "unreachable", 111).unwrap();
        let failed = db.run_item(ids[0]).unwrap();
        assert_eq!(
            (
                failed.state,
                failed.error_code.as_deref(),
                failed.finished_at
            ),
            (ItemState::Failed, Some("unreachable"), Some(111))
        );
        assert_eq!(
            failed.temp_name.as_deref(),
            Some(".tmp-1"),
            "the name stays until the file is removed"
        );
        assert!(matches!(
            db.complete_item(ids[0], &ItemOutcome::unchanged(), 112),
            Err(Error::ItemNotOpen { .. })
        ));

        assert_eq!(
            db.leftover_temp_files(pair)
                .unwrap()
                .iter()
                .map(|i| i.id)
                .collect::<Vec<_>>(),
            [ids[0]]
        );
        db.clear_item_temp(ids[0]).unwrap();
        assert!(db.leftover_temp_files(pair).unwrap().is_empty());

        // Retry: begin again, then complete.
        db.begin_item(ids[0], None, 113).unwrap();
        let retry = db.run_item(ids[0]).unwrap();
        assert_eq!(
            (retry.state, retry.attempts, retry.error_code),
            (ItemState::Running, 2, None)
        );
        db.complete_item(ids[0], &ItemOutcome::put(entry("a.txt", 10)), 114)
            .unwrap();

        db.skip_item(ids[4], "link", 115).unwrap();
        db.fail_item(ids[1], "quota", 116).unwrap();
        db.skip_item(ids[1], "cancelled", 117).unwrap();
        assert!(matches!(
            db.skip_item(ids[1], "again", 118),
            Err(Error::ItemNotOpen { .. })
        ));
        assert_eq!(
            db.snapshot_count(pair).unwrap(),
            1,
            "only the completed item is in the snapshot"
        );

        let unfinished = db.unfinished_items(run).unwrap();
        assert_eq!(
            unfinished.iter().map(|i| i.id).collect::<Vec<_>>(),
            [ids[2], ids[3]]
        );
        let p = db.run_progress(run).unwrap();
        assert_eq!(
            (p.planned, p.running, p.done, p.failed, p.skipped),
            (2, 0, 1, 0, 2)
        );

        let skipped = ItemFilter {
            state: Some(ItemState::Skipped),
            ..Default::default()
        };
        assert_eq!(
            db.run_items(run, skipped, PageRequest::default())
                .unwrap()
                .items
                .len(),
            2
        );
        let other_pair = ItemFilter {
            pair: Some(PairId(404)),
            ..Default::default()
        };
        assert!(
            db.run_items(run, other_pair, PageRequest::default())
                .unwrap()
                .items
                .is_empty()
        );
        assert!(
            db.note_item_progress(RunItemId(404), 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.clear_item_temp(RunItemId(404))
                .unwrap_err()
                .is_not_found()
        );
    }

    #[test]
    fn finishing_a_run_counts_what_it_did() {
        let db = Db::open_in_memory().unwrap();
        let (sync, _, run, ids) = planned(&db);
        db.complete_item(
            ids[0],
            &ItemOutcome::put(entry("a.txt", 10)).with_bytes(10),
            1,
        )
        .unwrap();
        db.complete_item(
            ids[1],
            &ItemOutcome::put(entry("b.txt", 20)).with_bytes(19),
            1,
        )
        .unwrap();
        db.complete_item(
            ids[2],
            &ItemOutcome::forget("c.txt").with_conflict(NewConflict::new(
                "c.txt",
                ConflictKind::BothChanged,
                SideState::default(),
                SideState::default(),
            )),
            1,
        )
        .unwrap();
        db.fail_item(ids[3], "permission", 1).unwrap();
        db.skip_item(ids[4], "link", 1).unwrap();

        let r = db
            .finish_run(run, RunResult::DoneWithIssues, Some("1 failed"), None, 1100)
            .unwrap();
        assert_eq!(
            (r.result, r.ended_at, r.duration_ms()),
            (Some(RunResult::DoneWithIssues), Some(1100), Some(1000))
        );
        assert_eq!(
            r.counts,
            RunCounts {
                files_to_target: 1,
                files_to_hub: 1,
                trashed: 1,
                renamed: 0,
                conflicts: 1,
                skipped: 1,
                failed: 1,
                bytes_to_target: 10,
                bytes_to_hub: 19,
            }
        );
        assert!(db.open_runs().unwrap().is_empty());

        // An ended run is closed to the journal.
        assert!(matches!(
            db.finish_run(run, RunResult::Done, None, None, 1),
            Err(Error::RunEnded(_))
        ));
        assert!(matches!(db.plan_items(run, &[]), Err(Error::RunEnded(_))));
        assert!(matches!(
            db.begin_item(ids[3], None, 1),
            Err(Error::RunEnded(_))
        ));
        assert!(matches!(
            db.complete_item(ids[3], &ItemOutcome::unchanged(), 1),
            Err(Error::RunEnded(_))
        ));
        assert!(matches!(
            db.fail_item(ids[3], "x", 1),
            Err(Error::RunEnded(_))
        ));
        assert!(matches!(
            db.skip_item(ids[3], "x", 1),
            Err(Error::RunEnded(_))
        ));

        // History pages newest first.
        for t in 0..4 {
            let r = db.start_run(sync, RunTrigger::Scheduled, 2000 + t).unwrap();
            db.finish_run(r.id, RunResult::Done, None, None, 2001 + t)
                .unwrap();
        }
        let first = db.runs(sync, PageRequest::first(3)).unwrap();
        assert_eq!(
            first.items.iter().map(|r| r.started_at).collect::<Vec<_>>(),
            [2003, 2002, 2001]
        );
        let second = db
            .runs(sync, PageRequest::after(first.next.unwrap(), 3))
            .unwrap();
        assert_eq!(
            second
                .items
                .iter()
                .map(|r| r.started_at)
                .collect::<Vec<_>>(),
            [2000, 100]
        );
        assert_eq!(second.next, None);
    }

    #[test]
    fn a_run_stopped_by_a_guard_keeps_its_plan_for_approval() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair, run, ids) = planned(&db);
        let stopped = db
            .finish_run(
                run,
                RunResult::StoppedByGuard,
                Some("mass_change"),
                None,
                200,
            )
            .unwrap();
        assert_eq!(stopped.result, Some(RunResult::StoppedByGuard));
        assert_eq!(
            db.unfinished_items(run).unwrap().len(),
            5,
            "the plan is kept"
        );
        assert_eq!(db.snapshot_count(pair).unwrap(), 0, "nothing was applied");

        let reopened = db.reopen_run(run).unwrap();
        assert!(reopened.is_open());
        assert_eq!((reopened.result, reopened.detail.clone()), (None, None));
        assert_eq!(
            db.reopen_run(run).unwrap(),
            reopened,
            "reopening an open run changes nothing"
        );
        db.complete_item(ids[0], &ItemOutcome::put(entry("a.txt", 10)), 210)
            .unwrap();
        db.fail_item(ids[1], "unreachable", 211).unwrap();
        db.finish_run(run, RunResult::Waiting, Some("unreachable"), None, 212)
            .unwrap();

        // Taken up once more: the failed item is planned again, the done one stays done.
        db.reopen_run(run).unwrap();
        assert_eq!(db.run_item(ids[1]).unwrap().state, ItemState::Planned);
        assert_eq!(db.run_item(ids[0]).unwrap().state, ItemState::Done);
        assert!(db.reopen_run(RunId(404)).unwrap_err().is_not_found());
    }

    #[test]
    fn interrupted_runs_are_closed_at_start_up() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair, run, ids) = planned(&db);
        db.complete_item(
            ids[0],
            &ItemOutcome::put(entry("a.txt", 10)).with_bytes(10),
            110,
        )
        .unwrap();
        db.begin_item(ids[1], Some(".b.txt.~tmp-3"), 111).unwrap();
        let ended = db.start_run(sync, RunTrigger::Manual, 50).unwrap();
        db.finish_run(ended.id, RunResult::Done, None, None, 60)
            .unwrap();

        let closed = db.close_interrupted_runs(500).unwrap();
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].id, run);
        assert_eq!(
            (
                closed[0].result,
                closed[0].error_code.as_deref(),
                closed[0].ended_at
            ),
            (Some(RunResult::Failed), Some(INTERRUPTED), Some(500))
        );
        assert_eq!(
            (closed[0].counts.files_to_target, closed[0].counts.failed),
            (1, 1)
        );
        assert_eq!(
            db.run(ended.id).unwrap().result,
            Some(RunResult::Done),
            "ended runs are left alone"
        );

        let in_flight = db.run_item(ids[1]).unwrap();
        assert_eq!(
            (in_flight.state, in_flight.error_code.as_deref()),
            (ItemState::Failed, Some(INTERRUPTED))
        );
        assert_eq!(
            db.run_item(ids[2]).unwrap().state,
            ItemState::Planned,
            "never started: left as the record"
        );
        assert_eq!(
            db.leftover_temp_files(pair).unwrap()[0]
                .temp_name
                .as_deref(),
            Some(".b.txt.~tmp-3")
        );

        // What completed is in the snapshot; what did not is not.
        assert_eq!(db.load_snapshot(pair).unwrap(), vec![entry("a.txt", 10)]);
        assert!(db.close_interrupted_runs(600).unwrap().is_empty());
    }

    /// The real thing: a process that dies inside the transaction. The
    /// child is this test binary, run again with an environment variable
    /// naming the database; it marks the item done and is killed by
    /// `abort()` before the snapshot row is written or anything commits.
    #[test]
    fn a_process_killed_inside_the_transaction_leaves_neither_half() {
        const VAR: &str = "FERRY_DB_CRASH_CHILD";
        if let Ok(path) = std::env::var(VAR) {
            let db = Db::open(&path).unwrap();
            let run = db.open_runs().unwrap().remove(0);
            let items = db.unfinished_items(run.id).unwrap();
            // One item completes for real first, so the log holds a
            // committed transaction ahead of the torn one.
            db.complete_item(
                items[0].id,
                &ItemOutcome::put(entry("a.txt", 10)).with_bytes(10),
                150,
            )
            .unwrap();
            db.begin_item(items[1].id, Some(".b.txt.~tmp-1"), 151)
                .unwrap();
            failpoint::arm(failpoint::Stop::Abort);
            let _ = db.complete_item(
                items[1].id,
                &ItemOutcome::put(entry("b.txt", 20)).with_bytes(20),
                152,
            );
            unreachable!("the failpoint aborts the process");
        }

        let dir = crate::testutil::TempDir::new("crash");
        let path = dir.path().join("ferry.db");
        let (pair, run, ids) = {
            let db = Db::open(&path).unwrap();
            let (_, pair, run, ids) = planned(&db);
            (pair, run, ids)
            // The parent's handle closes here: one process at a time.
        };

        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runs::tests::a_process_killed_inside_the_transaction_leaves_neither_half",
                "--nocapture",
            ])
            .env(VAR, &path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "the child must have died: {status:?}");

        let db = Db::open(&path).unwrap();
        assert!(db.integrity_check().unwrap().is_ok());
        // The item that completed before the crash: both halves.
        assert_eq!(db.run_item(ids[0]).unwrap().state, ItemState::Done);
        assert_eq!(
            db.snapshot_entry(pair, "a.txt").unwrap(),
            Some(entry("a.txt", 10))
        );
        // The item that was mid-transaction: neither half.
        let torn = db.run_item(ids[1]).unwrap();
        assert_eq!((torn.state, torn.bytes_done), (ItemState::Running, 0));
        assert_eq!(db.snapshot_entry(pair, "b.txt").unwrap(), None);
        assert_eq!(db.snapshot_count(pair).unwrap(), 1);

        // Start-up recovery, then the next run finds the path unsynced.
        let closed = db.close_interrupted_runs(900).unwrap();
        assert_eq!(closed.iter().map(|r| r.id).collect::<Vec<_>>(), [run]);
        assert_eq!(db.leftover_temp_files(pair).unwrap()[0].id, ids[1]);
    }
}
