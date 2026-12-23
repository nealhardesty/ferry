//! The stream of typed events a run reports its progress with
//! (ARCHITECTURE §5.2). The apps subscribe once and never poll.

use ferry_db::{
    ConflictKind, ConflictResolution, ItemAction, ItemState, PairId, RunCounts, RunId, RunItemId,
    RunResult, RunTrigger, Side, SyncId,
};

use crate::plan::{Guard, PlanSummary};

/// The most folders one [`Event::FoldersChanged`] names. A run that
/// changed more between two events says "everything" instead: by then a
/// list of names is no cheaper to act on than starting over.
pub const FOLDERS_PER_EVENT: usize = 256;

/// Something that happened in a run.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// A run began.
    RunStarted {
        /// The run.
        run: RunId,
        /// Its sync.
        sync: SyncId,
        /// What started it.
        trigger: RunTrigger,
    },
    /// A pair's two sides are being listed.
    PairScanning {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
    },
    /// A pair's plan is ready.
    PairPlanned {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// The plan's numbers.
        summary: PlanSummary,
        /// The guards that tripped (SPEC §6.9).
        guards: Vec<Guard>,
    },
    /// An action that touches a store began.
    ItemStarted {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// The journal's row.
        item: RunItemId,
        /// The path, as the snapshot keys it.
        key: String,
        /// What it does.
        action: ItemAction,
        /// The side it writes to.
        side: Option<Side>,
        /// The bytes it will transfer.
        bytes: u64,
    },
    /// A transfer moved on.
    ItemProgress {
        /// The run.
        run: RunId,
        /// The journal's row.
        item: RunItemId,
        /// Bytes so far.
        bytes_done: u64,
        /// Bytes in all.
        bytes_total: u64,
    },
    /// An action ended.
    ItemFinished {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// The journal's row.
        item: RunItemId,
        /// The path.
        key: String,
        /// How it ended: done, failed or skipped.
        state: ItemState,
        /// Why it failed or was skipped, as a code.
        code: Option<String>,
    },
    /// A conflict was raised (SPEC §6.7).
    ConflictRaised {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// The path.
        key: String,
        /// Which kind.
        kind: ConflictKind,
        /// How the sync's rule settled it; `None` when it is left open.
        resolution: Option<ConflictResolution>,
    },
    /// The run changed what is in these folders of one side of a pair: a
    /// file was written, replaced, renamed, moved to trash or removed
    /// there, or a folder made or removed. Whoever shows or caches a
    /// listing of one should ask again.
    ///
    /// Sent a few times a run and once at its end, each folder at most
    /// once per event, and never one event per file: a run of a hundred
    /// thousand files in forty folders says forty names, not a hundred
    /// thousand.
    FoldersChanged {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// Which side's folders these are.
        side: Side,
        /// The folders, as paths under that side's root; the root is the
        /// empty path. Sorted.
        folders: Vec<String>,
        /// Set when there were more folders than one event carries
        /// ([`FOLDERS_PER_EVENT`]): `folders` is then empty, and
        /// everything under that side's root is to be taken as changed.
        everything: bool,
    },
    /// A pair is finished for this run.
    PairFinished {
        /// The run.
        run: RunId,
        /// The pair.
        pair: PairId,
        /// How it went.
        result: RunResult,
        /// The unmet condition or the guard, as a code.
        detail: Option<String>,
    },
    /// The run ended, in exactly one of five results (SPEC §5.5).
    RunFinished {
        /// The run.
        run: RunId,
        /// Its sync.
        sync: SyncId,
        /// The result.
        result: RunResult,
        /// The numbers of its history line.
        counts: RunCounts,
    },
}
