//! Running syncs and what runs leave behind: the plan and its preview,
//! history, issues, the conflict inbox, trash, exclusions, and the merged
//! listing of a target (SPEC §5.5, §6.7 to §6.10, §6.15, §6.16;
//! ARCHITECTURE §9.2, "Syncs").

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use ferry_db::{ConflictId, ExclusionId, PageRequest, PairId, RunId, SyncId};
use ferry_engine::plan::{Action, Guard, Plan, PlanItem};
use ferry_engine::trigger::{Environment, Network};
use ferry_engine::{Approval, PairPreview, Presence, RunOptions, RunReport};
use ferry_store::{CancelToken, RelPath};
use serde::{Deserialize, Serialize};

use crate::convert::rel_path;
use crate::core::{Core, DeviceEnvironment, NetworkKind, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::job::Job;
use crate::ops::mirror;
use crate::runtime;
use crate::syncs::SyncSide;

mirror!(
    /// What started a run (SPEC §5.3).
    RunTrigger = ferry_db::RunTrigger {
        /// The user.
        Manual,
        /// The app came to the foreground.
        OnOpen,
        /// A file changed.
        OnChange,
        /// A schedule.
        Scheduled,
        /// A Shortcuts action or an automation app.
        Automation,
    }
);

mirror!(
    /// How a run ended: exactly one of five (SPEC §5.5).
    RunResult = ferry_db::RunResult {
        /// Everything planned was done.
        Done,
        /// It finished, and some items failed, were skipped, or are in
        /// conflict.
        DoneWithIssues,
        /// It could not start: a condition is unmet, a store cannot be
        /// reached, a vault is locked. Nothing is wrong; it runs when it
        /// can.
        Waiting,
        /// A guard stopped it before anything changed. It waits for
        /// [`Core::approve_run`].
        StoppedByGuard,
        /// It could not be carried out.
        Failed,
    }
);

mirror!(
    /// What one item of a plan does.
    SyncAction = ferry_db::ItemAction {
        /// Copy a file to a side.
        Copy,
        /// Move a file to that side's trash.
        Trash,
        /// Delete a file for good: only where trash is switched off.
        Delete,
        /// Rename or move a file on a side.
        Rename,
        /// Make a folder.
        CreateDir,
        /// Remove an empty folder.
        RemoveDir,
        /// Note that the two sides already agree. No file is touched.
        Record,
        /// Forget a file that is gone from both sides.
        Forget,
        /// Raise or settle a conflict.
        Conflict,
        /// Leave the item alone, and say why.
        Skip,
    }
);

mirror!(
    /// Where one item of a run is.
    SyncItemState = ferry_db::ItemState {
        /// Not started.
        Planned,
        /// Under way.
        Running,
        /// Done.
        Done,
        /// Failed. `error_code` says why.
        Failed,
        /// Skipped. `error_code` says why.
        Skipped,
    }
);

mirror!(
    /// Why two versions are in conflict (SPEC §6.7).
    ConflictKind = ferry_db::ConflictKind {
        /// Both sides changed the file.
        BothChanged,
        /// A mirror's target holds a file Ferry did not put there.
        UnknownInMirror,
        /// A rule would have replaced a file with an empty one.
        EmptyReplacement,
        /// A file on one side, a folder on the other.
        TypeChanged,
    }
);

mirror!(
    /// How a conflict was settled.
    ConflictResolution = ferry_db::ConflictResolution {
        /// The hub's version was kept.
        KeepHub,
        /// The target's version was kept.
        KeepTarget,
        /// Both were kept.
        KeepBoth,
        /// The files it was about are gone.
        Gone,
    }
);

/// What the user chooses in the conflict inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ConflictChoice {
    /// The hub's version. The target's goes to trash.
    KeepHub,
    /// The target's version. In a two-way sync the hub's goes to trash;
    /// a mirror or add-only sync never changes the hub, so there the file
    /// is left out of the sync and stays as it is.
    KeepTarget,
    /// Both: the target's is renamed beside the hub's.
    KeepBoth,
}

/// Whether a row of a merged listing is really in the target
/// (SPEC §6.16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SyncPresence {
    /// In the target.
    Here,
    /// In the target, and left out of the sync.
    Kept,
    /// Only in the hub, and left out of the sync: Not on This Device.
    Excluded,
    /// Only in the hub; the next run brings it.
    NotYetSynced,
}

/// The numbers of a run's history line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct RunCounts {
    /// Files copied to targets.
    pub files_to_target: u64,
    /// Files copied to the hub.
    pub files_to_hub: u64,
    /// Files moved to trash.
    pub trashed: u64,
    /// Files renamed.
    pub renamed: u64,
    /// Conflicts.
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

impl From<ferry_db::RunCounts> for RunCounts {
    fn from(counts: ferry_db::RunCounts) -> Self {
        Self {
            files_to_target: counts.files_to_target,
            files_to_hub: counts.files_to_hub,
            trashed: counts.trashed,
            renamed: counts.renamed,
            conflicts: counts.conflicts,
            skipped: counts.skipped,
            failed: counts.failed,
            bytes_to_target: counts.bytes_to_target,
            bytes_to_hub: counts.bytes_to_hub,
        }
    }
}

/// One run: a line of a sync's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunRecord {
    /// Its ID.
    pub id: i64,
    /// Its sync.
    pub sync_id: i64,
    /// What started it.
    pub trigger: RunTrigger,
    /// When it started, in Unix milliseconds.
    pub started_ms: i64,
    /// When it ended. `None` while it runs.
    pub ended_ms: Option<i64>,
    /// How it ended.
    pub result: Option<RunResult>,
    /// The unmet condition or the guards, as codes.
    pub detail: Option<String>,
    /// Why it failed, as a code.
    pub error_code: Option<String>,
    /// Its numbers.
    pub counts: RunCounts,
    /// Its per-file detail has been pruned with age; the line remains.
    pub items_pruned: bool,
}

impl From<ferry_db::Run> for RunRecord {
    fn from(run: ferry_db::Run) -> Self {
        Self {
            id: run.id.0,
            sync_id: run.sync_id.0,
            trigger: run.trigger.into(),
            started_ms: run.started_at,
            ended_ms: run.ended_at,
            result: run.result.map(Into::into),
            detail: run.detail,
            error_code: run.error_code.map(crate::codes::stable),
            counts: run.counts.into(),
            items_pruned: run.items_pruned,
        }
    }
}

/// A reason a run stops and asks before changing anything (SPEC §6.9).
/// The numbers are set for the guards they belong to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SyncGuard {
    /// `first_run_conflicts`, `unrelated_folders`, `first_run`,
    /// `needs_preview`, `too_many_deletes`, `empty_side`, `identity` or
    /// `no_space`. [`crate::error_words`] has a sentence for each.
    pub code: String,
    /// The side it is about.
    pub side: Option<SyncSide>,
    /// `too_many_deletes`: how many files the plan removes.
    pub removes: Option<u64>,
    /// `too_many_deletes`: how many files that side holds.
    pub files: Option<u64>,
    /// `too_many_deletes`: the sync's limit, as a percentage.
    pub percent: Option<u8>,
    /// `no_space`: bytes the plan needs.
    pub needed: Option<u64>,
    /// `no_space`: bytes that side has free.
    pub available: Option<u64>,
    /// `first_run_conflicts`: how many conflicts the first run would
    /// raise (SPEC §6.10).
    #[uniffi(default = None)]
    #[serde(default)]
    pub conflicts: Option<u64>,
    /// `unrelated_folders`: how many files the first run would copy to
    /// the hub.
    #[uniffi(default = None)]
    #[serde(default)]
    pub to_hub: Option<u64>,
    /// `unrelated_folders`: how many it would copy to the target.
    #[uniffi(default = None)]
    #[serde(default)]
    pub to_target: Option<u64>,
    /// The guard in a sentence.
    pub message: String,
}

fn files(n: u64) -> String {
    if n == 1 {
        "1 file".to_owned()
    } else {
        format!("{n} files")
    }
}

fn side_word(side: ferry_db::Side) -> &'static str {
    match side {
        ferry_db::Side::Hub => "first folder",
        ferry_db::Side::Target => "other folder",
    }
}

impl From<&Guard> for SyncGuard {
    fn from(guard: &Guard) -> Self {
        let mut out = Self {
            code: guard.code().to_owned(),
            side: None,
            removes: None,
            files: None,
            percent: None,
            needed: None,
            available: None,
            conflicts: None,
            to_hub: None,
            to_target: None,
            message: String::new(),
        };
        match guard {
            Guard::FirstRun => {
                out.message = "This is the first run, and this sync reviews its first run. It \
                               deletes nothing; review the changes, then approve."
                    .to_owned();
            }
            Guard::FirstRunConflicts { conflicts } => {
                out.conflicts = Some(*conflicts);
                out.message = format!(
                    "The two folders have different versions of {}: this first run would raise a \
                     conflict for each. That can mean a wrong folder. Review the changes, then \
                     approve.",
                    files(*conflicts)
                );
            }
            Guard::UnrelatedFolders { to_hub, to_target } => {
                out.to_hub = Some(*to_hub);
                out.to_target = Some(*to_target);
                out.message = format!(
                    "The two folders have no file in common. This first run would copy {} to \
                     the first folder and {} to the other folder, merging them. Review the changes, \
                     then approve.",
                    files(*to_hub),
                    files(*to_target)
                );
            }
            Guard::NeedsPreview => {
                out.message =
                    "The sync changed since it last ran. Review the changes, then approve."
                        .to_owned();
            }
            Guard::TooManyDeletes {
                side,
                removes,
                files,
                percent,
            } => {
                out.side = Some((*side).into());
                out.removes = Some(*removes);
                out.files = Some(*files);
                out.percent = Some(*percent);
                out.message = format!(
                    "The run would remove {removes} of {files} files in the {}, more than the \
                     {percent}% this sync allows without asking.",
                    side_word(*side)
                );
            }
            Guard::EmptySide { side } => {
                out.side = Some((*side).into());
                out.message = format!(
                    "The {} is empty where it held files before. It may not be the folder it \
                     was.",
                    side_word(*side)
                );
            }
            Guard::Identity { side } => {
                out.side = Some((*side).into());
                out.message = format!(
                    "The {} does not look like the folder this sync used before. If the \
                     server was moved to new disks or restored from a backup, confirm it is \
                     the same folder.",
                    side_word(*side)
                );
            }
            Guard::NoSpace {
                side,
                needed,
                available,
            } => {
                out.side = Some((*side).into());
                out.needed = Some(*needed);
                out.available = Some(*available);
                out.message = format!(
                    "The {} needs {needed} bytes and has {available} free.",
                    side_word(*side)
                );
            }
            other => {
                out.message = format!("The run needs approval ({}).", other.code());
            }
        }
        out
    }
}

impl SyncGuard {
    fn to_engine(&self) -> Option<Guard> {
        let side = self.side.map(Into::into);
        Some(match self.code.as_str() {
            "first_run" => Guard::FirstRun,
            "first_run_conflicts" => Guard::FirstRunConflicts {
                conflicts: self.conflicts?,
            },
            "unrelated_folders" => Guard::UnrelatedFolders {
                to_hub: self.to_hub.unwrap_or(0),
                to_target: self.to_target.unwrap_or(0),
            },
            "needs_preview" => Guard::NeedsPreview,
            "too_many_deletes" => Guard::TooManyDeletes {
                side: side?,
                removes: self.removes?,
                files: self.files.unwrap_or(0),
                percent: self.percent.unwrap_or(0),
            },
            "empty_side" => Guard::EmptySide { side: side? },
            "identity" => Guard::Identity { side: side? },
            "no_space" => Guard::NoSpace {
                side: side?,
                needed: self.needed?,
                available: self.available.unwrap_or(0),
            },
            _ => return None,
        })
    }
}

/// The numbers of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct PlanSummary {
    /// Files to copy to the target.
    pub copy_to_target: u64,
    /// Files to copy to the hub.
    pub copy_to_hub: u64,
    /// Bytes to the target.
    pub bytes_to_target: u64,
    /// Bytes to the hub.
    pub bytes_to_hub: u64,
    /// Files to remove on the target.
    pub removes_on_target: u64,
    /// Files to remove on the hub.
    pub removes_on_hub: u64,
    /// Renames.
    pub renames: u64,
    /// Folders to make.
    pub create_dirs: u64,
    /// Folders to remove.
    pub remove_dirs: u64,
    /// Conflicts.
    pub conflicts: u64,
    /// Conflicts left for the user.
    pub open_conflicts: u64,
    /// Items skipped.
    pub skips: u64,
    /// Files on the hub.
    pub hub_files: u64,
    /// Files on the target.
    pub target_files: u64,
    /// Items that change a store. Zero: there is nothing to do.
    pub changes: u64,
}

impl From<&ferry_engine::plan::PlanSummary> for PlanSummary {
    fn from(summary: &ferry_engine::plan::PlanSummary) -> Self {
        Self {
            copy_to_target: summary.copy_to_target,
            copy_to_hub: summary.copy_to_hub,
            bytes_to_target: summary.bytes_to_target,
            bytes_to_hub: summary.bytes_to_hub,
            removes_on_target: summary.removes_on_target,
            removes_on_hub: summary.removes_on_hub,
            renames: summary.renames,
            create_dirs: summary.create_dirs,
            remove_dirs: summary.remove_dirs,
            conflicts: summary.conflicts,
            open_conflicts: summary.open_conflicts,
            skips: summary.skips,
            hub_files: summary.hub_files,
            target_files: summary.target_files,
            changes: summary.changes,
        }
    }
}

/// How one target fared in a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PairOutcome {
    /// The pair.
    pub pair_id: i64,
    /// How it ended.
    pub result: RunResult,
    /// The unmet condition, or the guards, as codes.
    pub detail: Option<String>,
    /// The guards that stopped it.
    pub guards: Vec<SyncGuard>,
    /// The numbers of its plan.
    pub summary: PlanSummary,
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

/// What a run came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunOutcome {
    /// The run, as it ended.
    pub run: RunRecord,
    /// Each target, in order.
    pub pairs: Vec<PairOutcome>,
    /// A guard stopped it, or held one of its targets: show the guards,
    /// then call [`Core::approve_run`] with this run's ID.
    pub needs_approval: bool,
}

impl From<&RunReport> for RunOutcome {
    fn from(report: &RunReport) -> Self {
        let pairs: Vec<PairOutcome> = report
            .pairs
            .iter()
            .map(|pair| PairOutcome {
                pair_id: pair.pair.0,
                result: pair.result.into(),
                detail: pair.detail.clone(),
                guards: pair.guards.iter().map(Into::into).collect(),
                summary: (&pair.summary).into(),
                done: pair.done,
                failed: pair.failed,
                skipped: pair.skipped,
                conflicts: pair.conflicts,
                open_conflicts: pair.open_conflicts,
                issues: pair.issues,
            })
            .collect();
        Self {
            needs_approval: pairs
                .iter()
                .any(|pair| pair.result == RunResult::StoppedByGuard),
            run: report.run.clone().into(),
            pairs,
        }
    }
}

/// A run in progress: cancel it, or wait for what it came to. Its
/// progress arrives as the `Sync…` cases of [`Event`], which carry the
/// run's and the sync's IDs; `sync_id()` and `run_id()` say which those
/// are for this handle.
///
/// The handle of every run under way is also to be had from
/// [`Core::running_syncs`], so a screen that did not start a run can
/// still cancel it.
#[derive(Debug, uniffi::Object)]
pub struct SyncRun {
    job: Job<RunOutcome>,
    sync_id: i64,
    trigger: RunTrigger,
    /// The run's row. Zero until the engine has made it.
    run_id: Arc<AtomicI64>,
    /// Set when it is the system's deadline that stops the run.
    out_of_time: Arc<std::sync::atomic::AtomicBool>,
}

#[uniffi::export]
impl SyncRun {
    /// The handle's number, unique within the process. Not the run's ID
    /// in the history: that is `run_id()`.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.job.id()
    }

    /// The sync this is a run of.
    #[must_use]
    pub fn sync_id(&self) -> i64 {
        self.sync_id
    }

    /// The run's ID in the history, as `SyncRunStarted` and every later
    /// event carry it. `None` until the run has a row: while it waits its
    /// turn behind another run (SPEC §6.12), and for a run that was
    /// refused before it began.
    #[must_use]
    pub fn run_id(&self) -> Option<i64> {
        match self.run_id.load(Ordering::Relaxed) {
            0 => None,
            id => Some(id),
        }
    }

    /// What started it.
    #[must_use]
    pub fn trigger(&self) -> RunTrigger {
        self.trigger
    }

    /// Asks the run to stop. It stops at its next check: between files,
    /// and between chunks inside a transfer.
    pub fn cancel(&self) {
        self.job.cancel();
    }

    /// The system is taking the time away (SPEC §15.1): what the
    /// expiration handler of a background or continued-processing task
    /// calls. The run stops as for `cancel`, and ends *waiting* with the
    /// detail `out_of_time`, not as cancelled: nothing is wrong, what it
    /// finished is kept, and its sync is still owed the rest.
    pub fn expire(&self) {
        self.out_of_time
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.job.cancel();
    }

    /// Whether the run was asked to stop, or the core stopped.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.job.is_cancelled()
    }

    /// Whether the run has ended, either way.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.job.is_finished()
    }

    /// Waits for the run to end and returns its report. May be called
    /// any number of times.
    ///
    /// # Errors
    ///
    /// `Cancelled` when the run was cancelled; otherwise whatever
    /// stopped it.
    pub async fn wait(&self) -> Result<RunOutcome, FerryError> {
        self.job.wait().await
    }
}

/// A run that a guard stopped, with everything needed to show why
/// (SPEC §6.9): [`Core::pending_approval_detail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PendingApproval {
    /// The stopped run. Its `id` is what [`Core::approve_run`] takes.
    pub run: RunRecord,
    /// Each target of that run, in order, with the guards that stopped it
    /// and their numbers: how many files would be removed, out of how
    /// many, against which percentage; how many bytes are needed and how
    /// many are free. A target that was not stopped has no guards.
    pub pairs: Vec<PairOutcome>,
    /// Every guard of the run in one list, each with the pair it stopped,
    /// for a screen that shows them without the targets between.
    pub guards: Vec<PendingGuard>,
}

/// One guard of a stopped run, and the target it stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PendingGuard {
    /// The pair.
    pub pair_id: i64,
    /// The pair's target location.
    pub location_id: Option<i64>,
    /// The guard, with its numbers and a sentence.
    pub guard: SyncGuard,
}

/// One item of a plan: what would be done to one path, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PlanItemRecord {
    /// The path, as the sync keys it.
    pub path: String,
    /// What would be done.
    pub action: SyncAction,
    /// The side that would be written to.
    pub side: Option<SyncSide>,
    /// Bytes it would transfer.
    pub bytes: u64,
    /// Why, as a stable code: `new_on_hub`, `deleted_on_target`, …
    pub reason_code: String,
    /// Why, in words.
    pub reason: String,
    /// For a rename: where the item is now.
    pub from_path: Option<String>,
    /// For a conflict: which kind.
    pub conflict_kind: Option<ConflictKind>,
    /// For a conflict the rule settles: how.
    pub resolution: Option<ConflictResolution>,
    /// For a skip: why, as a code.
    pub skip_code: Option<String>,
    /// Whether it changes a store. The rest is bookkeeping.
    pub is_change: bool,
}

impl From<&PlanItem> for PlanItemRecord {
    fn from(item: &PlanItem) -> Self {
        let mut out = Self {
            path: item.key.clone(),
            action: item.journal_action().into(),
            side: item.side().map(Into::into),
            bytes: item.bytes(),
            reason_code: item.reason.code().to_owned(),
            reason: item.reason.describe().to_owned(),
            from_path: None,
            conflict_kind: None,
            resolution: None,
            skip_code: None,
            is_change: item.is_change(),
        };
        match &item.action {
            Action::Rename { from, to, .. } => {
                out.from_path = Some(from.path.as_str().to_owned());
                out.path = to.as_str().to_owned();
            }
            Action::Conflict {
                kind, resolution, ..
            } => {
                out.conflict_kind = Some((*kind).into());
                out.resolution = resolution.map(Into::into);
            }
            Action::Skip { code, .. } => out.skip_code = Some(code.clone()),
            _ => {}
        }
        out
    }
}

/// What a run would do to one target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PairPlan {
    /// The pair.
    pub pair_id: i64,
    /// The target location.
    pub location_id: i64,
    /// Why there is no plan: the pair would wait, for this (`offline`,
    /// `locked`, `unreachable`, …). `None` when there is a plan.
    pub waiting: Option<String>,
    /// Its numbers.
    pub summary: PlanSummary,
    /// The guards a run would stop at.
    pub guards: Vec<SyncGuard>,
    /// Whether it is a first run.
    pub first_run: bool,
    /// How many items the plan has.
    pub items: u32,
    /// How many of them change a store.
    pub changes: u32,
    /// Files it cannot handle (SPEC §6.5).
    pub issues: u32,
}

/// A page of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PlanPage {
    /// The items.
    pub items: Vec<PlanItemRecord>,
    /// The `offset` of the next page. `None` on the last.
    pub next_offset: Option<u32>,
    /// How many items there are with this filter.
    pub total: u32,
}

/// What a run of a sync would do now. Nothing was changed to work it
/// out. Kept in memory: read its pages, then let it go.
#[derive(uniffi::Object)]
pub struct SyncPreview {
    sync_id: i64,
    pairs: Vec<(PairPlan, Option<Plan>)>,
}

impl std::fmt::Debug for SyncPreview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncPreview")
            .field("sync_id", &self.sync_id)
            .finish_non_exhaustive()
    }
}

#[uniffi::export]
impl SyncPreview {
    /// The sync.
    #[must_use]
    pub fn sync_id(&self) -> i64 {
        self.sync_id
    }

    /// Each target's plan in numbers, with its guards.
    #[must_use]
    pub fn pairs(&self) -> Vec<PairPlan> {
        self.pairs.iter().map(|(pair, _)| pair.clone()).collect()
    }

    /// Whether a run would change nothing anywhere.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pairs
            .iter()
            .all(|(pair, _)| pair.waiting.is_none() && pair.changes == 0)
    }

    /// A page of one target's plan, in the order it would be applied.
    /// `changes_only` leaves out the bookkeeping.
    #[must_use]
    pub fn items(&self, pair_id: i64, offset: u32, limit: u32, changes_only: bool) -> PlanPage {
        let Some(plan) = self
            .pairs
            .iter()
            .find(|(pair, _)| pair.pair_id == pair_id)
            .and_then(|(_, plan)| plan.as_ref())
        else {
            return PlanPage {
                items: Vec::new(),
                next_offset: None,
                total: 0,
            };
        };
        let wanted = |item: &&PlanItem| !changes_only || item.is_change();
        let total = plan.items.iter().filter(wanted).count();
        let items: Vec<PlanItemRecord> = plan
            .items
            .iter()
            .filter(wanted)
            .skip(offset as usize)
            .take(limit.clamp(1, 1000) as usize)
            .map(Into::into)
            .collect();
        let end = offset as usize + items.len();
        PlanPage {
            next_offset: (end < total).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            total: u32::try_from(total).unwrap_or(u32::MAX),
            items,
        }
    }
}

/// One item of a run, as the journal has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunItemRecord {
    /// Its ID.
    pub id: i64,
    /// The pair.
    pub pair_id: i64,
    /// The path.
    pub path: String,
    /// For a rename: where it was.
    pub from_path: Option<String>,
    /// What it does.
    pub action: SyncAction,
    /// The side written to.
    pub side: Option<SyncSide>,
    /// Where it is.
    pub state: SyncItemState,
    /// Bytes to transfer.
    pub bytes: u64,
    /// Bytes transferred.
    pub bytes_done: u64,
    /// How many times it was tried.
    pub attempts: u32,
    /// Why it failed or was skipped, as a code from the table of
    /// ARCHITECTURE §5.1.1.
    pub error_code: Option<String>,
    /// More about it: the reason of the plan.
    pub detail: Option<String>,
    /// When it started.
    pub started_ms: Option<i64>,
    /// When it finished.
    pub finished_ms: Option<i64>,
    /// `error_code` in plain English ([`crate::error_words`]): one short
    /// sentence to show under the row when the app has no string of its
    /// own for the code. `None` when there is no code, or the code is one
    /// this build does not know.
    #[uniffi(default = None)]
    pub error_message: Option<String>,
}

impl From<ferry_db::RunItem> for RunItemRecord {
    fn from(item: ferry_db::RunItem) -> Self {
        Self {
            id: item.id.0,
            pair_id: item.pair_id.0,
            path: item.path,
            from_path: item.from_path,
            action: item.action.into(),
            side: item.side.map(Into::into),
            state: item.state.into(),
            bytes: item.bytes,
            bytes_done: item.bytes_done,
            attempts: item.attempts,
            error_message: item
                .error_code
                .as_deref()
                .and_then(crate::codes::words_for)
                .map(str::to_owned),
            error_code: item.error_code,
            detail: item.detail,
            started_ms: item.started_at,
            finished_ms: item.finished_at,
        }
    }
}

/// A page of a run's items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunItemPage {
    /// The items, in plan order.
    pub items: Vec<RunItemRecord>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// A page of a sync's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunPage {
    /// The runs, newest first.
    pub runs: Vec<RunRecord>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// How far a run has got, from the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunProgress {
    /// Items not started.
    pub planned: u64,
    /// Items under way.
    pub running: u64,
    /// Items done.
    pub done: u64,
    /// Items that failed.
    pub failed: u64,
    /// Items skipped.
    pub skipped: u64,
    /// Bytes to transfer.
    pub bytes_total: u64,
    /// Bytes transferred.
    pub bytes_done: u64,
}

/// A file a sync cannot handle (SPEC §6.5): a name the other side cannot
/// hold, a link, a file too large for the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncIssue {
    /// Its ID.
    pub id: i64,
    /// The pair.
    pub pair_id: i64,
    /// The path.
    pub path: String,
    /// Why, as a code.
    pub code: String,
    /// The side it is about.
    pub side: Option<SyncSide>,
    /// More about it.
    pub detail: Option<String>,
    /// When a run first met it.
    pub first_seen_ms: i64,
    /// When a run last met it.
    pub last_seen_ms: i64,
}

/// A page of a sync's issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct IssuePage {
    /// The issues.
    pub issues: Vec<SyncIssue>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// One version of a file in conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ConflictVersion {
    /// Bytes. `None` when that side holds no file.
    pub size: Option<u64>,
    /// Modified, in Unix milliseconds.
    pub modified_ms: Option<i64>,
}

/// A conflict (SPEC §6.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ConflictRecord {
    /// Its ID.
    pub id: i64,
    /// The pair.
    pub pair_id: i64,
    /// The sync.
    pub sync_id: i64,
    /// The hub location.
    pub hub_location_id: i64,
    /// The target location.
    pub target_location_id: i64,
    /// The path, the same on both sides.
    pub path: String,
    /// Which kind.
    pub kind: ConflictKind,
    /// A folder is involved.
    pub is_folder: bool,
    /// The hub's version.
    pub hub: ConflictVersion,
    /// The target's version.
    pub target: ConflictVersion,
    /// The conflict copy that was made, when one was: a path on the
    /// target.
    pub kept_copy: Option<String>,
    /// Still waiting for the user.
    pub open: bool,
    /// How it was settled.
    pub resolution: Option<ConflictResolution>,
    /// The run that raised it.
    pub run_id: Option<i64>,
    /// When it was raised.
    pub raised_ms: i64,
    /// When it was settled.
    pub resolved_ms: Option<i64>,
    /// It cannot be settled now: one of its two sides is inside a vault
    /// unlocked to skip the entries it cannot read (SPEC §10.4), and
    /// [`Core::resolve_conflict`] would answer `Locked`, code
    /// `sync.locked.skipping_unreadable`. Always `false` for one that is
    /// already settled.
    #[uniffi(default = false)]
    pub skipping_unreadable: bool,
}

/// A page of conflicts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ConflictPage {
    /// The conflicts, newest first.
    pub conflicts: Vec<ConflictRecord>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// Something a run moved to trash (SPEC §6.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TrashRecord {
    /// Its ID.
    pub id: i64,
    /// The pair.
    pub pair_id: i64,
    /// The side whose trash holds it.
    pub side: SyncSide,
    /// Where it was.
    pub original_path: String,
    /// Where it is, under `.sync-trash`.
    pub trash_path: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Bytes.
    pub size: Option<u64>,
    /// When it was trashed.
    pub trashed_ms: i64,
    /// When it will be deleted for good.
    pub expires_ms: i64,
}

impl From<ferry_db::TrashEntry> for TrashRecord {
    fn from(entry: ferry_db::TrashEntry) -> Self {
        Self {
            id: entry.id.0,
            pair_id: entry.pair_id.0,
            side: entry.side.into(),
            original_path: entry.original_path,
            trash_path: entry.trash_path,
            is_folder: entry.kind == ferry_db::EntryKind::Folder,
            size: entry.size,
            trashed_ms: entry.trashed_at,
            expires_ms: entry.expires_at,
        }
    }
}

/// A page of a target's trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TrashPage {
    /// The entries, newest first.
    pub entries: Vec<TrashRecord>,
    /// Pass as `after` for the next page. `None` on the last.
    pub next: Option<i64>,
}

/// A sync's trash in two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TrashSummary {
    /// How many entries.
    pub entries: u64,
    /// Their bytes.
    pub bytes: u64,
}

/// A file or folder left out of a sync (SPEC §6.15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ExclusionRecord {
    /// Its ID.
    pub id: i64,
    /// The sync.
    pub sync_id: i64,
    /// The one target it applies to. `None`: all of them.
    pub pair_id: Option<i64>,
    /// The path.
    pub path: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// The targets' copies were kept when it was made.
    pub kept_copies: bool,
    /// When it was made.
    pub created_ms: i64,
}

impl From<ferry_db::Exclusion> for ExclusionRecord {
    fn from(exclusion: ferry_db::Exclusion) -> Self {
        Self {
            id: exclusion.id.0,
            sync_id: exclusion.sync_id.0,
            pair_id: exclusion.pair_id.map(|id| id.0),
            path: exclusion.path,
            is_folder: exclusion.kind == ferry_db::EntryKind::Folder,
            kept_copies: exclusion.kept_copies,
            created_ms: exclusion.created_at,
        }
    }
}

/// What leaving something out of a sync did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ExcludeOutcome {
    /// The exclusions made.
    pub exclusions: Vec<ExclusionRecord>,
    /// Copies removed from targets. They are not in trash: the hub has
    /// them.
    pub removed: u64,
    /// Bytes that freed.
    pub freed: u64,
    /// Copies that stay, because they hold changes not yet synced or
    /// could not be confirmed against the hub.
    pub kept: Vec<String>,
}

/// One row of a target's folder as a sync sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MergedRow {
    /// The name.
    pub name: String,
    /// The path, the same on the hub and the target.
    pub path: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Bytes: the target's own, or the hub's for a placeholder.
    pub size: Option<u64>,
    /// Modified, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// Whether it is really there.
    pub presence: SyncPresence,
}

/// A target's folder with what the hub holds that the target does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MergedListing {
    /// The rows.
    pub rows: Vec<MergedRow>,
    /// The hub was reached. When not, only what is really there is
    /// listed.
    pub hub_reached: bool,
}

/// A sync that should run now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DueSync {
    /// The sync.
    pub sync_id: i64,
    /// The trigger that says so.
    pub trigger: RunTrigger,
}

// ------------------------------------------------------------ approvals

/// The guards of a stopped run, kept so that it can be approved after
/// the app, or the command, that saw it has gone.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pending {
    run_id: i64,
    guards: Vec<(i64, SyncGuard)>,
}

fn approvals_file(shared: &Shared) -> PathBuf {
    PathBuf::from(&shared.config.support_dir).join("sync-approvals.json")
}

fn read_approvals(shared: &Shared) -> HashMap<String, Pending> {
    std::fs::read(approvals_file(shared))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_approvals(shared: &Shared, all: &HashMap<String, Pending>) {
    let path = approvals_file(shared);
    if all.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if let Ok(bytes) = serde_json::to_vec(all) {
        let _ = std::fs::write(path, bytes);
    }
}

/// Forgets a sync's stopped run.
pub(crate) fn forget_approval(shared: &Shared, sync_id: i64) {
    let mut all = read_approvals(shared);
    if all.remove(&sync_id.to_string()).is_some() {
        write_approvals(shared, &all);
    }
}

fn remember_outcome(shared: &Shared, sync_id: i64, outcome: &RunOutcome) {
    let mut all = read_approvals(shared);
    let key = sync_id.to_string();
    let guards: Vec<(i64, SyncGuard)> = outcome
        .pairs
        .iter()
        .flat_map(|pair| {
            pair.guards
                .iter()
                .map(|guard| (pair.pair_id, guard.clone()))
        })
        .collect();
    let changed = if outcome.needs_approval && !guards.is_empty() {
        all.insert(
            key,
            Pending {
                run_id: outcome.run.id,
                guards,
            },
        );
        true
    } else {
        // Any other ending supersedes the plan that was shown.
        all.remove(&key).is_some()
    };
    if changed {
        write_approvals(shared, &all);
    }
}

// -------------------------------------------------------------- running

/// Takes a run out of the list of running syncs when it is dropped.
struct Unlist(Arc<Shared>, u64);

impl Drop for Unlist {
    fn drop(&mut self) {
        self.0
            .syncs
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.1);
    }
}

impl Shared {
    /// The runs under way in this process, oldest first.
    pub(crate) fn running_runs(&self) -> Vec<Arc<SyncRun>> {
        let mut runs: Vec<Arc<SyncRun>> = self
            .syncs
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .filter(|run| !run.is_finished())
            .cloned()
            .collect();
        runs.sort_by_key(|run| run.id());
        runs
    }

    /// Whether a run of a sync is under way in this process.
    pub(crate) fn is_running(&self, sync_id: i64) -> bool {
        self.syncs
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .any(|run| run.sync_id == sync_id && !run.is_finished())
    }

    /// When a sync's schedule next asks for a run (SPEC §5.3), or `None`
    /// when that cannot be known.
    pub(crate) fn next_run_of(&self, sync: &ferry_db::Sync) -> Option<i64> {
        if !sync.spec.enabled {
            return None;
        }
        let triggers =
            ferry_engine::trigger::Triggers::from_json(&sync.spec.triggers).unwrap_or_default();
        let local = self.syncs.local_time();
        let last = self.db.last_run(sync.id).ok().flatten();
        let last = last.map(|run| run.started_at);
        let next = |trigger: ferry_engine::trigger::Trigger| {
            use ferry_engine::trigger::{Moment, Schedule, Trigger, Triggers, next_scheduled};
            let by_the_clock = !matches!(trigger, Trigger::Scheduled(Schedule::Every { .. }));
            let moment = Moment {
                now: crate::convert::now_ms(),
                utc_offset_minutes: local.utc_offset_minutes,
                last_run: if by_the_clock {
                    last.map(|at| local.as_shown(at))
                } else {
                    last
                },
            };
            next_scheduled(&Triggers(vec![trigger]), moment)
        };
        triggers.0.into_iter().filter_map(next).min()
    }

    /// How each target of a run fared, from the history.
    fn run_pairs(self: &Arc<Self>, run_id: i64) -> Result<Vec<PairOutcome>, FerryError> {
        Ok(self
            .engine()?
            .pair_outcomes(RunId(run_id))?
            .into_iter()
            .map(|pair| PairOutcome {
                pair_id: pair.pair.0,
                result: pair.result.into(),
                detail: pair.detail,
                guards: pair.guards.iter().map(Into::into).collect(),
                summary: (&pair.summary.unwrap_or_default()).into(),
                done: pair.done,
                failed: pair.failed,
                skipped: pair.skipped,
                conflicts: pair.conflicts,
                open_conflicts: pair.open_conflicts,
                issues: pair.issues,
            })
            .collect())
    }
}

pub(crate) fn environment(device: &DeviceEnvironment) -> Environment {
    let network = match device.network {
        NetworkKind::Offline => Network::Offline,
        NetworkKind::Wifi => Network::Wifi {
            name: device.wifi_name.clone(),
        },
        NetworkKind::Wired => Network::Wired,
        NetworkKind::Cellular => Network::Mobile,
        _ => Network::Unknown,
    };
    // Until the app has reported anything, nothing is known, and a
    // condition on what is not known counts as met: the command line.
    let known = device.network != NetworkKind::Unknown;
    Environment {
        network,
        charging: known.then_some(device.on_power),
        low_power: known.then_some(device.low_power_mode),
        tailscale: known.then_some(crate::backends::tailscale_up(&device.tailscale_addresses)),
    }
}

impl Shared {
    pub(crate) fn run_options(&self, trigger: RunTrigger, approval: Approval) -> RunOptions {
        let device = self
            .environment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        RunOptions::new(trigger.into())
            .with_environment(environment(&device))
            .with_approval(approval)
    }

    pub(crate) fn spawn_run(
        self: &Arc<Self>,
        sync_id: i64,
        options: RunOptions,
    ) -> Result<Arc<SyncRun>, FerryError> {
        let asked_at = self.syncs.gates.changes();
        self.spawn_run_asked_at(sync_id, options, asked_at)
    }

    /// As [`Shared::spawn_run`]. `asked_at` is how many changes of where
    /// sides lead there had been when the run was asked for or approved:
    /// after another one, what was approved then is asked again.
    fn spawn_run_asked_at(
        self: &Arc<Self>,
        sync_id: i64,
        options: RunOptions,
        asked_at: u64,
    ) -> Result<Arc<SyncRun>, FerryError> {
        let engine = self.engine()?.clone();
        // Refuse here what the engine would refuse later, so that the
        // caller hears it from the call and not from `wait()`.
        let sync = self.db.sync(SyncId(sync_id))?;
        if !sync.spec.enabled {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "sync.sync_disabled")
                    .with_message("the sync is switched off"),
            );
        }
        let trigger = RunTrigger::from(options.trigger);
        let out_of_time = Arc::clone(&options.out_of_time);
        let run_id = Arc::new(AtomicI64::new(0));
        let core = Arc::clone(self);
        let seen = Arc::clone(&run_id);
        // The run does not start until its handle is in the list of
        // running syncs, so that it cannot end before it was listed.
        let (listed, is_listed) = tokio::sync::oneshot::channel::<()>();
        let job = Job::spawn(&self.tasks, &self.root, move |job| async move {
            let _ = is_listed.await;
            // Taken out of the list however this ends, a panic included.
            let _unlist = Unlist(Arc::clone(&core), job.id());
            // Until this run has ended, no side of its sync is led
            // elsewhere (SPEC §6.19).
            let _entered = core.syncs.gates.enter(sync_id).await;
            let options = if core.syncs.gates.changes() == asked_at {
                options
            } else {
                options.with_approval(Approval::Ask)
            };
            // ARCHITECTURE §9.4: a run and the system never write the
            // same sync's files at once. What the system holds is taken
            // back first, and the run does not start until it is.
            core.withdraw_transfers(SyncId(sync_id)).await?;
            let cancel = CancelToken::new();
            // All that is noted of a run that ended, and its leaving the
            // list, come before the engine says that it ended: a screen
            // reads the syncs again on hearing that, and never later.
            let options = options.with_before_finished({
                let (core, seen, handle) = (Arc::clone(&core), Arc::clone(&seen), job.id());
                move |report| {
                    // Off the list last, and a panic in here included.
                    let _unlist = Unlist(Arc::clone(&core), handle);
                    core.forget_overlays();
                    let outcome = RunOutcome::from(report);
                    // Whatever the events said, this is the run it was.
                    seen.store(outcome.run.id, Ordering::Relaxed);
                    remember_outcome(&core, sync_id, &outcome);
                    core.run_ended(
                        sync_id,
                        outcome.run.started_ms,
                        matches!(
                            outcome.run.result,
                            Some(RunResult::Done | RunResult::DoneWithIssues)
                        ),
                    );
                    core.after_run(sync_id, trigger, &outcome);
                }
            });
            let mut events = engine.subscribe();
            let run = engine.run(SyncId(sync_id), options.with_cancel(cancel.clone()));
            tokio::pin!(run);
            let (mut stopping, mut listening) = (false, true);
            let report = loop {
                tokio::select! {
                    report = &mut run => break report,
                    () = job.token().cancelled(), if !stopping => {
                        // The engine stops between files and between
                        // chunks, and closes the run's row itself.
                        cancel.cancel();
                        stopping = true;
                    }
                    event = events.recv(), if listening => match event {
                        Ok(ferry_engine::Event::RunStarted { run, sync, .. })
                            if sync.0 == sync_id =>
                        {
                            seen.store(run.0, Ordering::Relaxed);
                            listening = false;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => listening = false,
                        _ => {}
                    },
                }
            };
            #[cfg(test)]
            drop(core.syncs.hold_ended_runs.read().await);
            Ok(RunOutcome::from(&report?))
        })?;
        let run = Arc::new(SyncRun {
            job,
            sync_id,
            trigger,
            run_id,
            out_of_time,
        });
        self.syncs
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(run.id(), Arc::clone(&run));
        let _ = listed.send(());
        Ok(run)
    }

    /// The marks and placeholders of one folder of a location that is a
    /// sync's target, for Browse (SPEC §6.16). `None` when the location
    /// is no sync's target.
    pub(crate) async fn overlay_for(
        self: &Arc<Self>,
        location_id: i64,
        path: &str,
        fresh: bool,
    ) -> Option<ferry_ops::Overlay> {
        const KEPT: Duration = Duration::from_secs(30);
        // The folder as a folder of a sync's target: the location itself,
        // or a folder of it that is a side by way of a hidden location
        // (SPEC §6.21). A hub has nothing to be shown in place of: its
        // rows are marked from the snapshot (`marks.rs`).
        let (pair, dir_in_side) =
            self.sides_at(location_id, path)
                .into_iter()
                .find_map(|side| {
                    let pair = self
                        .db
                        .pairs_at_location(side.location)
                        .ok()?
                        .into_iter()
                        .find(|pair| pair.enabled && pair.target_location_id == side.location)?;
                    Some((pair, side.dir))
                })?;
        let key = (location_id, path.to_owned());
        let forgotten = {
            let overlays = self
                .syncs
                .overlays
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !fresh
                && let Some((at, overlay)) = overlays.kept.get(&key)
                && at.elapsed() < KEPT
            {
                return Some(overlay.clone());
            }
            overlays.forgotten
        };
        let sync = self.db.sync(pair.sync_id).ok()?;
        let dir = RelPath::new(dir_in_side.as_str()).ok()?;
        let engine = self.engine().ok()?;
        let (rows, _) = engine.merged_listing(pair.id, &dir).await.ok()?;
        let conflicts: Vec<String> = self
            .db
            .open_conflict_paths(pair.id)
            .ok()?
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        let mut entries = Vec::new();
        for row in rows {
            let name = row.entry.path.name().to_owned();
            let in_conflict = conflicts.iter().any(|path| path == row.entry.path.as_str());
            let mark = match row.presence {
                Presence::Here if in_conflict => ferry_ops::Mark::Conflict,
                Presence::Here => continue,
                Presence::Kept => ferry_ops::Mark::KeptNotSyncing,
                Presence::Excluded => ferry_ops::Mark::NotOnThisDevice,
                Presence::NotYetSynced => ferry_ops::Mark::WaitingToDownload,
            };
            let placeholder = row.is_placeholder().then(|| ferry_ops::Placeholder {
                kind: if row.entry.kind == ferry_store::EntryKind::Folder {
                    ferry_ops::ItemKind::Folder
                } else {
                    ferry_ops::ItemKind::File
                },
                size: row.entry.size,
                modified: row.entry.modified.map(ferry_store::Timestamp::as_millis),
                source: ferry_ops::ItemRef::new(sync.spec.hub_location_id, row.entry.path.as_str()),
            });
            entries.push(ferry_ops::OverlayEntry {
                name,
                mark,
                placeholder,
            });
        }
        let overlay = ferry_ops::Overlay { entries };
        let mut overlays = self
            .syncs
            .overlays
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if overlays.forgotten == forgotten {
            overlays.kept.retain(|_, (at, _)| at.elapsed() < KEPT);
            overlays.kept.insert(key, (Instant::now(), overlay.clone()));
        }
        drop(overlays);
        Some(overlay)
    }
}

pub(crate) fn translate(event: ferry_engine::Event) -> Option<Event> {
    use ferry_engine::Event as Engine;
    Some(match event {
        Engine::RunStarted { run, sync, trigger } => Event::SyncRunStarted {
            run_id: run.0,
            sync_id: sync.0,
            trigger: trigger.into(),
        },
        Engine::PairScanning { run, pair } => Event::SyncPairScanning {
            run_id: run.0,
            pair_id: pair.0,
        },
        Engine::PairPlanned {
            run,
            pair,
            summary,
            guards,
        } => Event::SyncPairPlanned {
            run_id: run.0,
            pair_id: pair.0,
            summary: (&summary).into(),
            guards: guards.iter().map(Into::into).collect(),
        },
        Engine::ItemStarted {
            run,
            pair,
            item,
            key,
            action,
            side,
            bytes,
        } => Event::SyncItemStarted {
            run_id: run.0,
            pair_id: pair.0,
            item_id: item.0,
            path: key,
            action: action.into(),
            side: side.map(Into::into),
            bytes,
        },
        Engine::ItemProgress {
            run,
            item,
            bytes_done,
            bytes_total,
        } => Event::SyncItemProgress {
            run_id: run.0,
            item_id: item.0,
            bytes_done,
            bytes_total,
        },
        Engine::ItemFinished {
            run,
            pair,
            item,
            key,
            state,
            code,
        } => Event::SyncItemFinished {
            run_id: run.0,
            pair_id: pair.0,
            item_id: item.0,
            path: key,
            state: state.into(),
            code,
        },
        Engine::ConflictRaised {
            run,
            pair,
            key,
            kind,
            resolution,
        } => Event::SyncConflictRaised {
            run_id: run.0,
            pair_id: pair.0,
            path: key,
            kind: kind.into(),
            resolution: resolution.map(Into::into),
        },
        Engine::PairFinished {
            run,
            pair,
            result,
            detail,
        } => Event::SyncPairFinished {
            run_id: run.0,
            pair_id: pair.0,
            result: result.into(),
            detail,
        },
        Engine::RunFinished {
            run,
            sync,
            result,
            counts,
        } => Event::SyncRunFinished {
            run_id: run.0,
            sync_id: sync.0,
            result: result.into(),
            counts: counts.into(),
        },
        _ => return None,
    })
}

/// Makes a folder and the folders above it that are missing.
async fn make_folders(store: &dyn ferry_store::Store, folder: &RelPath) -> Result<(), FerryError> {
    let mut missing = Vec::new();
    let mut at = Some(folder.clone());
    while let Some(path) = at.filter(|path| !path.is_root()) {
        match store.stat(&path).await {
            Ok(_) => break,
            Err(error) if error.kind() == ferry_store::ErrorKind::NotFound => {
                at = path.parent();
                missing.push(path);
            }
            Err(error) => return Err(error.into()),
        }
    }
    for path in missing.iter().rev() {
        store.create_dir(path).await?;
    }
    Ok(())
}

fn page(after: Option<i64>, limit: u32) -> PageRequest {
    PageRequest {
        after,
        limit: limit.clamp(1, 1000),
    }
}

fn pair_plan(shared: &Shared, preview: PairPreview) -> (PairPlan, Option<Plan>) {
    let location_id = shared
        .db
        .pair(preview.pair)
        .map_or(0, |pair| pair.target_location_id.0);
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    match preview.plan {
        Ok(plan) => (
            PairPlan {
                pair_id: preview.pair.0,
                location_id,
                waiting: None,
                summary: (&plan.summary).into(),
                guards: plan.guards.iter().map(Into::into).collect(),
                first_run: plan.first_run,
                items: count(plan.items.len()),
                changes: count(plan.items.iter().filter(|item| item.is_change()).count()),
                issues: count(plan.issues.len()),
            },
            Some(plan),
        ),
        Err(code) => (
            PairPlan {
                pair_id: preview.pair.0,
                location_id,
                waiting: Some(code),
                summary: PlanSummary::default(),
                guards: Vec::new(),
                first_run: false,
                items: 0,
                changes: 0,
                issues: 0,
            },
            None,
        ),
    }
}

#[uniffi::export]
impl Core {
    // ------------------------------------------------------------- runs

    /// Works out what a run of a sync would do now, target by target,
    /// without doing any of it. Both sides are listed, so it takes as
    /// long as a run's first step.
    ///
    /// # Errors
    ///
    /// `NotFound`. A side that cannot be reached is not an error: that
    /// target's plan says what it waits for.
    pub async fn preview_sync(&self, sync_id: i64) -> Result<Arc<SyncPreview>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let device = shared
                .environment
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let engine = shared.engine()?.clone();
            let around = environment(&device);
            let previews = tokio::select! {
                () = shared.root.cancelled() => return Err(FerryError::cancelled()),
                previews = engine.preview(SyncId(sync_id), &around) => previews?,
            };
            Ok(Arc::new(SyncPreview {
                sync_id,
                pairs: previews
                    .into_iter()
                    .map(|preview| pair_plan(&shared, preview))
                    .collect(),
            }))
        })
        .await
    }

    /// Starts a run and returns its handle at once. A run that a guard
    /// stops has changed nothing: its outcome says `needs_approval`, and
    /// [`Core::approve_run`] goes ahead. A run that cannot start because
    /// a store is unreachable, a vault is locked or a condition is unmet
    /// ends as `Waiting`, not as failed.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported`, code `sync.sync_disabled`.
    pub fn start_sync(
        &self,
        sync_id: i64,
        trigger: RunTrigger,
    ) -> Result<Arc<SyncRun>, FerryError> {
        let options = self.shared.run_options(trigger, Approval::Ask);
        self.shared.spawn_run(sync_id, options)
    }

    /// Starts a run that stops at no guard. For the command line's
    /// `--yes` and for tests; the apps show the plan and approve it.
    ///
    /// # Errors
    ///
    /// As [`Core::start_sync`].
    pub fn start_sync_approved(
        &self,
        sync_id: i64,
        trigger: RunTrigger,
    ) -> Result<Arc<SyncRun>, FerryError> {
        let options = self.shared.run_options(trigger, Approval::Everything);
        self.shared.spawn_run(sync_id, options)
    }

    /// Goes ahead with a run that a guard stopped (SPEC §6.9). It is a
    /// new run, planned afresh, and it is applied only if it trips no
    /// guard beyond the ones that were shown, with no more deletions;
    /// otherwise it stops again with the new plan. The stopped run's
    /// guards are remembered across a restart.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `sync.not_stopped`, when that run is not the
    /// sync's stopped run any more.
    pub fn approve_run(&self, run_id: i64) -> Result<Arc<SyncRun>, FerryError> {
        // Read before the plan that waits, which a change of where a side
        // leads removes before it counts itself.
        let asked_at = self.shared.syncs.gates.changes();
        let run = self.shared.db.run(RunId(run_id))?;
        let pending = read_approvals(&self.shared)
            .remove(&run.sync_id.0.to_string())
            .filter(|pending| pending.run_id == run_id)
            .ok_or_else(|| {
                FerryError::new(ErrorKind::Conflict, "sync.not_stopped").with_message(
                    "only the sync's latest run, when it needs approval, can be approved",
                )
            })?;
        let guards: Vec<(PairId, Guard)> = pending
            .guards
            .iter()
            .filter_map(|(pair, guard)| Some((PairId(*pair), guard.to_engine()?)))
            .collect();
        let options = self
            .shared
            .run_options(RunTrigger::Manual, Approval::Guards(guards));
        self.shared
            .spawn_run_asked_at(run.sync_id.0, options, asked_at)
    }

    /// The run of a sync that is waiting for approval, if there is one.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn pending_approval(&self, sync_id: i64) -> Result<Option<RunRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let Some(pending) = read_approvals(&shared).remove(&sync_id.to_string()) else {
                return Ok(None);
            };
            Ok(Some(shared.db.run(RunId(pending.run_id))?.into()))
        })
        .await
    }

    /// The run of a sync that is waiting for approval, with the guards
    /// that stopped it and their numbers (SPEC §6.9): what the approval
    /// screen shows before [`Core::approve_run`]. `None` when no run of
    /// the sync is waiting. Read from the history and from what the core
    /// kept when the run stopped, so it is the same after a restart, and
    /// no store is touched.
    ///
    /// # Errors
    ///
    /// `NotFound` when the run's row has been pruned.
    pub async fn pending_approval_detail(
        &self,
        sync_id: i64,
    ) -> Result<Option<PendingApproval>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let Some(pending) = read_approvals(&shared).remove(&sync_id.to_string()) else {
                return Ok(None);
            };
            let run: RunRecord = shared.db.run(RunId(pending.run_id))?.into();
            let mut pairs = shared.run_pairs(pending.run_id)?;
            if pairs.iter().all(|pair| pair.guards.is_empty()) {
                // A run stopped by a build that did not yet keep each
                // target's outcome: what was kept for the approval says
                // the same about the guards.
                let mut by_pair: Vec<(i64, Vec<SyncGuard>)> = Vec::new();
                for (pair, guard) in &pending.guards {
                    match by_pair.iter_mut().find(|(id, _)| id == pair) {
                        Some((_, guards)) => guards.push(guard.clone()),
                        None => by_pair.push((*pair, vec![guard.clone()])),
                    }
                }
                pairs = by_pair
                    .into_iter()
                    .map(|(pair_id, guards)| PairOutcome {
                        pair_id,
                        result: RunResult::StoppedByGuard,
                        detail: None,
                        guards,
                        summary: PlanSummary::default(),
                        done: 0,
                        failed: 0,
                        skipped: 0,
                        conflicts: 0,
                        open_conflicts: 0,
                        issues: 0,
                    })
                    .collect();
            }
            let mut guards = Vec::new();
            for pair in &pairs {
                let location_id = shared
                    .db
                    .pair(PairId(pair.pair_id))
                    .ok()
                    .map(|found| found.target_location_id.0);
                for guard in &pair.guards {
                    guards.push(PendingGuard {
                        pair_id: pair.pair_id,
                        location_id,
                        guard: guard.clone(),
                    });
                }
            }
            Ok(Some(PendingApproval { run, pairs, guards }))
        })
        .await
    }

    /// How each target of a run fared, in the order of the sync's
    /// targets (SPEC §6.11): result, the unmet condition or the guards,
    /// the numbers of its plan, and its counts. It is what the run's
    /// report said when it ended, kept with the run, so the history can
    /// show "Phone: done · NAS: waiting" for any run and not only the
    /// latest. Empty for a run that failed before it reached its targets,
    /// and for a run made before this was kept.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_run_pairs(&self, run_id: i64) -> Result<Vec<PairOutcome>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.run_pairs(run_id) }).await
    }

    /// The runs under way in this process, oldest first, each as the
    /// handle its starter was given: `sync_id()`, `run_id()`, `cancel()`,
    /// `wait()`. For a screen that did not start the run (a sync started
    /// by [`Core::run_due`], by a schedule or by another screen) and for
    /// "cancel all" before the app is suspended.
    #[must_use]
    pub fn running_syncs(&self) -> Vec<Arc<SyncRun>> {
        self.shared.running_runs()
    }

    /// When a sync's schedule next asks for a run, in Unix milliseconds
    /// (SPEC §5.3), or `None` when that cannot be known: the sync is
    /// switched off, or it has no scheduled trigger (opening the app, a
    /// change and a person come when they come). A time that is not in
    /// the future means the run is owed and starts at the next
    /// [`Core::run_due`]. In local time as
    /// [`Core::set_utc_offset_minutes`] last said.
    ///
    /// The same value is `SyncOverview::next_run_ms`.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn next_sync_run(&self, sync_id: i64) -> Result<Option<i64>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.next_run_of(&shared.db.sync(SyncId(sync_id))?)) }).await
    }

    /// The syncs that should run now (SPEC §5.3). `app_opened`: the app
    /// has just come to the foreground, which is when "on open" syncs
    /// are due; otherwise only schedules are looked at.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn due_syncs(&self, app_opened: bool) -> Result<Vec<DueSync>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.due(app_opened) }).await
    }

    /// Starts every sync that is due, and returns the runs. Call it when
    /// the app launches and when it comes to the foreground (with
    /// `app_opened`), and from a timer while it is open (without). A sync
    /// already running in this process is left alone.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub fn run_due(&self, app_opened: bool) -> Result<Vec<Arc<SyncRun>>, FerryError> {
        let mut runs = Vec::new();
        for due in self.shared.due(app_opened)? {
            // Its files are in the system's hands (ARCHITECTURE §9.4).
            if self.shared.handed_over_until(SyncId(due.sync_id)).is_some() {
                continue;
            }
            let options = self.shared.run_options(due.trigger, Approval::Ask);
            runs.push(self.shared.spawn_run(due.sync_id, options)?);
        }
        Ok(runs)
    }

    // ---------------------------------------------------------- history

    /// A sync's runs, newest first.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_runs(
        &self,
        sync_id: i64,
        after: Option<i64>,
        limit: u32,
    ) -> Result<RunPage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let found = shared.db.runs(SyncId(sync_id), page(after, limit))?;
            Ok(RunPage {
                runs: found.items.into_iter().map(Into::into).collect(),
                next: found.next,
            })
        })
        .await
    }

    /// One run.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn sync_run(&self, run_id: i64) -> Result<RunRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.db.run(RunId(run_id))?.into()) }).await
    }

    /// A run's items, in plan order: the per-file detail below a history
    /// line. `state` and `pair_id` narrow it.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_run_items(
        &self,
        run_id: i64,
        state: Option<SyncItemState>,
        pair_id: Option<i64>,
        after: Option<i64>,
        limit: u32,
    ) -> Result<RunItemPage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let filter = ferry_db::ItemFilter {
                state: state.map(Into::into),
                pair: pair_id.map(PairId),
            };
            let found = shared
                .db
                .run_items(RunId(run_id), filter, page(after, limit))?;
            Ok(RunItemPage {
                items: found.items.into_iter().map(Into::into).collect(),
                next: found.next,
            })
        })
        .await
    }

    /// How far a run has got, counted from its journal.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_run_progress(&self, run_id: i64) -> Result<RunProgress, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let found = shared.db.run_progress(RunId(run_id))?;
            Ok(RunProgress {
                planned: found.planned,
                running: found.running,
                done: found.done,
                failed: found.failed,
                skipped: found.skipped,
                bytes_total: found.bytes_total,
                bytes_done: found.bytes_done,
            })
        })
        .await
    }

    /// The files a sync cannot handle (SPEC §6.5).
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_issues(
        &self,
        sync_id: i64,
        after: Option<i64>,
        limit: u32,
    ) -> Result<IssuePage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let found = shared.db.issues(SyncId(sync_id), page(after, limit))?;
            Ok(IssuePage {
                issues: found
                    .items
                    .into_iter()
                    .map(|issue| SyncIssue {
                        id: issue.id,
                        pair_id: issue.pair_id.0,
                        path: issue.path,
                        code: issue.code,
                        side: issue.side.map(Into::into),
                        detail: issue.detail,
                        first_seen_ms: issue.first_seen_at,
                        last_seen_ms: issue.last_seen_at,
                    })
                    .collect(),
                next: found.next,
            })
        })
        .await
    }

    // -------------------------------------------------------- conflicts

    /// The conflict inbox, newest first. `sync_id`: one sync's, or all.
    /// `open_only`: leave out the settled ones.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn conflicts(
        &self,
        sync_id: Option<i64>,
        open_only: bool,
        after: Option<i64>,
        limit: u32,
    ) -> Result<ConflictPage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let filter = ferry_db::ConflictFilter {
                sync: sync_id.map(SyncId),
                state: open_only.then_some(ferry_db::ConflictState::Open),
                ..ferry_db::ConflictFilter::default()
            };
            let found = shared.db.conflicts(filter, page(after, limit))?;
            Ok(ConflictPage {
                conflicts: found
                    .items
                    .into_iter()
                    .map(|conflict| shared.conflict_record(conflict))
                    .collect::<Result<_, _>>()?,
                next: found.next,
            })
        })
        .await
    }

    /// One conflict.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn conflict(&self, conflict_id: i64) -> Result<ConflictRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(
            async move { shared.conflict_record(shared.db.conflict(ConflictId(conflict_id))?) },
        )
        .await
    }

    /// How many conflicts wait in the inbox: one sync's, or all.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn open_conflict_count(&self, sync_id: Option<i64>) -> Result<u64, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.db.open_conflict_count(sync_id.map(SyncId))?) }).await
    }

    /// Settles a conflict the way the user chose. The files are looked at
    /// afresh; the losing copy goes to trash. `false`: the files changed
    /// underneath, and the conflict stays open for the next run.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `sync.conflict_resolved`, when it is not open;
    /// `Unsupported`, code `sync.conflict_needs_keep_both`, when a folder
    /// is involved and the choice was not to keep both; `Locked`, code
    /// `sync.locked.skipping_unreadable`, when either side is in a vault
    /// unlocked to skip what it cannot read (SPEC §10.4): a file the
    /// vault left out would be taken for one that is gone. Nothing is
    /// changed and the conflict stays open
    /// ([`ConflictRecord::skipping_unreadable`] says so beforehand).
    pub async fn resolve_conflict(
        &self,
        conflict_id: i64,
        choice: ConflictChoice,
    ) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let choice = match choice {
                ConflictChoice::KeepHub => ferry_engine::ConflictChoice::KeepHub,
                ConflictChoice::KeepTarget => ferry_engine::ConflictChoice::KeepTarget,
                ConflictChoice::KeepBoth => ferry_engine::ConflictChoice::KeepBoth,
            };
            let pair = shared.db.conflict(ConflictId(conflict_id))?.pair_id;
            let sync = shared.db.pair(pair)?.sync_id;
            let _entered = shared.syncs.gates.enter(sync.0).await;
            let settled = shared
                .engine()?
                .resolve_conflict(ConflictId(conflict_id), choice)
                .await?;
            shared.syncs_changed();
            Ok(settled)
        })
        .await
    }

    // ------------------------------------------------------------ trash

    /// What a sync's runs moved to trash for one target, on both sides,
    /// newest first.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_trash(
        &self,
        pair_id: i64,
        after: Option<i64>,
        limit: u32,
    ) -> Result<TrashPage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let found = shared
                .db
                .trash_entries(PairId(pair_id), page(after, limit))?;
            Ok(TrashPage {
                entries: found.items.into_iter().map(Into::into).collect(),
                next: found.next,
            })
        })
        .await
    }

    /// A sync's trash in two numbers.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_trash_summary(&self, sync_id: i64) -> Result<TrashSummary, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let found = shared.db.trash_summary_of_sync(SyncId(sync_id))?;
            Ok(TrashSummary {
                entries: found.entries,
                bytes: found.bytes,
            })
        })
        .await
    }

    /// Puts something back from trash to where it was, on the side whose
    /// trash holds it. The next run sees it as a new file there and
    /// treats it by the sync's rules.
    ///
    /// # Errors
    ///
    /// `NotFound` when it is no longer in trash; `Conflict`, code
    /// `sync.trash.in-the-way`, when something is where it was.
    pub async fn restore_trash(&self, pair_id: i64, trash_id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let pair = shared.db.pair(PairId(pair_id))?;
            let mut after = None;
            let entry = loop {
                let found = shared.db.trash_entries(pair.id, page(after, 500))?;
                if let Some(entry) = found.items.into_iter().find(|entry| entry.id.0 == trash_id) {
                    break entry;
                }
                after = Some(found.next.ok_or_else(|| {
                    FerryError::new(ErrorKind::NotFound, "sync.trash.gone")
                        .with_message("that is no longer in trash")
                })?);
            };
            let location = match entry.side {
                ferry_db::Side::Hub => shared.db.sync(pair.sync_id)?.spec.hub_location_id,
                ferry_db::Side::Target => pair.target_location_id,
            };
            let store = shared.store(location.0).await?;
            let from = rel_path(&entry.trash_path)?;
            let to = rel_path(&entry.original_path)?;
            match store.stat(&to).await {
                Ok(_) => {
                    return Err(
                        FerryError::new(ErrorKind::Conflict, "sync.trash.in-the-way")
                            .with_path(entry.original_path)
                            .with_message("something is where it was; move that first"),
                    );
                }
                Err(error) if error.kind() == ferry_store::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            if let Some(parent) = to.parent()
                && !parent.is_root()
            {
                make_folders(&*store, &parent).await?;
            }
            let cancel = ferry_store::CancelToken::new();
            ferry_engine::move_file(
                &store,
                &from,
                &to,
                &cancel,
                &ferry_engine::HiddenNames::of(&shared.db, location),
            )
            .await?;
            shared.db.forget_trash(&[entry.id])?;
            let folder = to.parent().unwrap_or_default();
            shared.folder_written(location.0, folder.as_str(), false);
            Ok(())
        })
        .await
    }

    /// Deletes everything in a sync's trash, for good, and says how many
    /// entries that was.
    ///
    /// # Errors
    ///
    /// A store's error when a side cannot be reached. What was already
    /// removed stays removed. `Locked`, code
    /// `sync.locked.skipping_unreadable`, when a side of the sync is in a
    /// vault unlocked to skip what it cannot read (SPEC §10.4): nothing
    /// is removed, on any side
    /// ([`SyncOverview::skipping_unreadable`](crate::SyncOverview) says
    /// so beforehand).
    pub async fn empty_sync_trash(&self, sync_id: i64) -> Result<u64, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.engine()?.empty_trash(SyncId(sync_id)).await?) }).await
    }

    // ------------------------------------------------------- exclusions

    /// What is left out of a sync.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn exclusions(&self, sync_id: i64) -> Result<Vec<ExclusionRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            Ok(shared
                .db
                .exclusions(SyncId(sync_id))?
                .into_iter()
                .map(Into::into)
                .collect())
        })
        .await
    }

    /// Leaves a file or folder out of a sync (SPEC §6.15): for one
    /// target (`pair_id`), or for all. `remove_copies` deletes the
    /// targets' copies **without trash**, and only those shown to be the
    /// hub's; the rest are kept and reported. Nothing happens on the hub.
    ///
    /// # Errors
    ///
    /// `NotFound`; a store's own. With `remove_copies`, `Locked`, code
    /// `sync.locked.skipping_unreadable`, when the hub or a target it
    /// would remove from is in a vault unlocked to skip what it cannot
    /// read (SPEC §10.4): nothing is left out and nothing removed.
    /// Without `remove_copies` nothing is deleted, and it is allowed.
    pub async fn exclude(
        &self,
        sync_id: i64,
        pair_id: Option<i64>,
        path: String,
        is_folder: bool,
        remove_copies: bool,
    ) -> Result<ExcludeOutcome, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let report = shared
                .engine()?
                .exclude(
                    SyncId(sync_id),
                    pair_id.map(PairId),
                    &path,
                    is_folder,
                    remove_copies,
                )
                .await?;
            // The item has another mark now. And where the copies went from
            // the targets, the folder they were in is not what any list
            // has kept.
            let folder = path
                .trim_matches('/')
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            let targets = match pair_id {
                Some(pair) => vec![shared.db.pair(PairId(pair))?],
                None => shared.db.pairs(SyncId(sync_id))?,
            };
            for target in targets {
                let target = target.target_location_id.0;
                if report.removed > 0 {
                    shared.folder_written(target, folder, true);
                } else {
                    shared.drop_and_tell(target, folder, false);
                }
            }
            shared.syncs_changed();
            Ok(ExcludeOutcome {
                exclusions: report.exclusions.into_iter().map(Into::into).collect(),
                removed: report.removed,
                freed: report.freed,
                kept: report.kept,
            })
        })
        .await
    }

    /// Takes an exclusion away: the next run brings the item back.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn include(&self, exclusion_id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.engine()?.include(ExclusionId(exclusion_id))?;
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// One folder of a target as its sync sees it: what is really there,
    /// plus what the hub holds that is left out or not yet synced
    /// (SPEC §6.16). [`Core::browse`] shows the same thing as marks and
    /// placeholders.
    ///
    /// # Errors
    ///
    /// `NotFound`; the target's store's own.
    pub async fn merged_listing(
        &self,
        pair_id: i64,
        path: String,
    ) -> Result<MergedListing, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let dir = rel_path(&path)?;
            let (rows, hub_reached) = shared
                .engine()?
                .merged_listing(PairId(pair_id), &dir)
                .await?;
            Ok(MergedListing {
                rows: rows
                    .into_iter()
                    .map(|row| MergedRow {
                        name: row.entry.path.name().to_owned(),
                        path: row.entry.path.as_str().to_owned(),
                        is_folder: row.entry.kind == ferry_store::EntryKind::Folder,
                        size: row.entry.size,
                        modified_ms: row.entry.modified.map(ferry_store::Timestamp::as_millis),
                        presence: match row.presence {
                            Presence::Here => SyncPresence::Here,
                            Presence::Kept => SyncPresence::Kept,
                            Presence::Excluded => SyncPresence::Excluded,
                            Presence::NotYetSynced => SyncPresence::NotYetSynced,
                        },
                    })
                    .collect(),
                hub_reached,
            })
        })
        .await
    }
}

impl Shared {
    /// What should start now: [`Core::run_due_until`]'s own choice, so
    /// that a sync a condition holds back, one that waits for approval
    /// and one already running are left alone here too.
    fn due(self: &Arc<Self>, app_opened: bool) -> Result<Vec<DueSync>, FerryError> {
        self.due_now(app_opened)
    }

    pub(crate) fn conflict_record(
        &self,
        conflict: ferry_db::Conflict,
    ) -> Result<ConflictRecord, FerryError> {
        let pair = self.db.pair(conflict.pair_id)?;
        let sync = self.db.sync(conflict.sync_id)?;
        let version = |state: &ferry_db::SideState| ConflictVersion {
            size: state.size,
            modified_ms: state.modified,
        };
        let open = conflict.state == ferry_db::ConflictState::Open;
        Ok(ConflictRecord {
            skipping_unreadable: open
                && (self.skips_unreadable(sync.spec.hub_location_id.0)
                    || self.skips_unreadable(pair.target_location_id.0)),
            id: conflict.id.0,
            pair_id: conflict.pair_id.0,
            sync_id: conflict.sync_id.0,
            hub_location_id: sync.spec.hub_location_id.0,
            target_location_id: pair.target_location_id.0,
            hub: version(&conflict.hub),
            target: version(&conflict.target),
            path: conflict.path,
            kind: conflict.kind.into(),
            is_folder: conflict.entry_kind == ferry_db::EntryKind::Folder,
            kept_copy: conflict.kept_copy,
            open: conflict.state == ferry_db::ConflictState::Open,
            resolution: conflict.resolution.map(Into::into),
            run_id: conflict.run_id.map(|id| id.0),
            raised_ms: conflict.raised_at,
            resolved_ms: conflict.resolved_at,
        })
    }
}

#[cfg(test)]
mod tests;
