//! The SQLite database: schema, migrations and typed queries.
//!
//! One file, `ferry.db`, in write-ahead mode, in the app's private
//! Application Support folder (ARCHITECTURE §8). This crate is a leaf: it
//! knows nothing of stores, engines or apps, and defines its own plain
//! records. SQLite itself is compiled in, so every device runs the same
//! version.
//!
//! ```
//! use ferry_db::{Db, ItemOutcome, LocationSpec, NewRunItem, RunResult, RunTrigger, Side, SideState,
//!     SnapshotEntry, SyncMode, SyncSpec};
//!
//! # fn main() -> ferry_db::Result<()> {
//! let db = Db::open_in_memory()?; // Db::open("…/ferry.db") in the app
//! let now = 1_800_000_000_000;    // the caller's clock, in Unix milliseconds
//!
//! let phone = db.create_location(&LocationSpec::device("iPhone", "Documents/Notes"), now)?;
//! let nas = db.create_location(&LocationSpec::device("Home Server", "/mnt/notes"), now)?;
//! let (sync, pairs) = db.create_sync(&SyncSpec::new("Notes", nas.id, SyncMode::TwoWay), &[phone.id], now)?;
//! let pair = pairs[0].id;
//! assert!(pairs[0].is_first_run());
//!
//! // A run: plan, apply, finish.
//! let run = db.start_run(sync.id, RunTrigger::Manual, now)?;
//! let items = db.plan_items(run.id, &[NewRunItem::copy(pair, "todo.md", Side::Target, 120)])?;
//! db.begin_item(items[0], Some(".todo.md.~tmp-1"), now)?;
//! // … the engine transfers, verifies and renames into place, and then, in
//! // ONE transaction, the item is done and the snapshot has the row:
//! let row = SnapshotEntry::file("todo.md", SideState::file(120, now), SideState::file(120, now), now);
//! db.complete_item(items[0], &ItemOutcome::put(row).with_bytes(120), now)?;
//! db.establish_snapshot(pair, None, None, now)?;
//! let run = db.finish_run(run.id, RunResult::Done, None, None, now + 900)?;
//!
//! assert_eq!(run.counts.files_to_target, 1);
//! assert_eq!(db.load_snapshot(pair)?.len(), 1);
//! # Ok(())
//! # }
//! ```
//!
//! # Rules this crate keeps
//!
//! * **The one transaction that matters.** A run item is marked done and
//!   its snapshot row is written together or not at all (SPEC §6.6). The
//!   only way to mark an item done is [`Db::complete_item`], which takes
//!   the snapshot change with it. See [the journal](Db::complete_item).
//! * **Secrets are never stored here.** A `secret_ref` holds the name of a
//!   Keychain or Keystore item, and nothing more (SPEC §14.2).
//! * **Migrations are numbered and forward-only**, and run when the
//!   database is opened. The file is copied aside before each one. The
//!   schema number ([`SCHEMA_VERSION`]) is its own integer, not the app
//!   version (SPEC §24.3). A file from a newer build is refused untouched.
//! * **A change to a sync does what SPEC §6.18 says to its snapshots**, in
//!   the same transaction: changing a folder discards that pair's
//!   snapshot; deleting a sync removes its snapshots and history and
//!   touches no file.
//! * **Retention is enforced here** ([`Db::prune`]): run items for the
//!   last 50 runs of a sync, resolved conflicts for 30 days, the listing
//!   cache for 30 days since last use, the request log capped at 1,000
//!   rows, recents capped by their setting.
//! * **This crate has no clock.** Every call that records a time takes it,
//!   in Unix milliseconds ([`UnixMillis`]), so the layers above can be
//!   tested on a simulated clock.
//!
//! # Sharing the database between threads
//!
//! The core runs on one multi-threaded Tokio runtime (ARCHITECTURE §4.1).
//! SQLite is synchronous. This is how the two meet.
//!
//! [`Db`] is a handle: `Clone`, `Send` and `Sync`. Clone it freely; every
//! clone is the same database. Inside it are
//!
//! * **one writing connection behind a mutex.** SQLite allows one writer
//!   at a time in any case. Queueing writers on a mutex, instead of letting
//!   them contend inside SQLite, means a write never fails as busy and
//!   never spins. Every write call is one `BEGIN IMMEDIATE` transaction;
//! * **a small pool of read-only connections** (four kept idle by
//!   default). In write-ahead mode readers do not wait for the writer or
//!   for each other, and each read call sees one consistent moment.
//!
//! Every method is an ordinary blocking function that takes the time one
//! SQLite call takes. **From asynchronous code:**
//!
//! * A call that touches a row or a page of rows takes microseconds, the
//!   same order as taking a contended lock. Call it directly. No lock in
//!   this crate is held across an `.await`, because nothing here awaits.
//! * A call that is proportional to a whole snapshot or plan goes through
//!   `tokio::task::spawn_blocking` with a clone of the handle:
//!   [`Db::load_snapshot`], [`Db::for_each_snapshot_entry`],
//!   [`Db::apply_snapshot_changes`] and [`Db::plan_items`] with thousands
//!   of rows, [`Db::prune`], [`Db::integrity_check`], [`Db::vacuum`].
//! * A run completing items four at a time calls [`Db::complete_item`]
//!   from four tasks; they queue on the writer for a fraction of a
//!   millisecond each (the `bench` test prints the measurement).
//!
//! **Only one process opens the file** (ARCHITECTURE §8). Extensions never
//! do, because iOS ends an app that is suspended while holding a lock on a
//! file in a shared container. Nothing in this crate enforces that; within
//! one process, open the file once and clone the handle.
//!
//! # Durability
//!
//! Connections run with `synchronous = NORMAL`. A committed transaction
//! survives the app being killed at any instant; a test kills a process
//! inside the transaction that matters and checks. Losing power can drop
//! the last few commits, and it drops each one whole, so an item is never
//! done without its snapshot row. The cost of a dropped commit is that the
//! next run looks at those files again and finds the two sides equal.
//!
//! # Conventions
//!
//! * Times are Unix milliseconds, UTC.
//! * Paths are relative to their location's root, `/`-separated, with no
//!   leading or trailing slash; the root is `""`. Bytes are compared, so
//!   the layers above settle the Unicode form and letter case.
//! * Enumerations are stored as short text and are part of the schema. A
//!   value this build does not know is an error ([`Error::Unreadable`]),
//!   never a guess.
//! * Long lists are paged by key ([`PageRequest`], [`Page`]), so a list
//!   that changes between calls neither repeats nor skips.
//! * An editable record is its `…Spec` plus what the database adds. The
//!   record dereferences to its spec, so `sync.mode` reads as it should.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod accounts;
mod browse;
mod conflicts;
mod db;
#[cfg(test)]
mod db_tests;
mod elsewhere;
mod error;
mod exclusions;
mod locations;
mod migrate;
mod notices;
mod places;
mod reading;
mod repos;
mod restore;
mod retention;
mod runs;
mod scan;
mod settings;
mod shares;
mod skipped;
mod snapshot;
mod syncs;
mod system_transfers;
#[cfg(test)]
mod testutil;
mod transfers;
mod trash;
mod types;

pub use accounts::{
    Account, AccountKind, AccountSpec, AccountState, Connection, ConnectionKind, ConnectionSpec,
    ConnectionState,
};
pub use browse::{
    CachedListing, ChangeCursor, Favourite, FolderView, IconSize, NewThumb, Recent, SortKey,
    ViewKind,
};
pub use conflicts::{
    Conflict, ConflictFilter, ConflictKind, ConflictResolution, ConflictState, NewConflict,
};
pub use db::{APPLICATION_ID, Db, DbStats, IntegrityReport, OpenOptions, TableStats};
pub use elsewhere::{Reached, Through};
pub use error::{Error, Result};
pub use exclusions::{Exclusion, NewExclusion, NewIssue, SyncIssue};
pub use locations::{
    Location, LocationKind, LocationMarker, LocationSpec, LocationUse, MarkerKind, Vault,
    VaultSpec, unpicked_root,
};
pub use migrate::{OpenReport, SCHEMA_VERSION};
pub use notices::{NewNotice, Notice, NoticeKind};
pub use reading::{READING_PLACES_KEPT, ReadingLayout, ReadingPace, ReadingPlace, ReadingUnderWay};
pub use repos::{AutoSync, Repo, RepoSpec, RepoState};
pub use restore::{
    FirstIds, IdsWanted, RestoredAccount, RestoredExclusion, RestoredFavourite, RestoredLocation,
    RestoredSetup, RestoredSync,
};
pub use retention::{PruneReport, RetentionPolicy};
pub use runs::{
    INTERRUPTED, ItemAction, ItemFilter, ItemOutcome, ItemState, NewRunItem, Run, RunCounts,
    RunItem, RunPair, RunProgress, RunResult, RunTrigger,
};
pub use scan::{ScanRow, ScanState};
pub use settings::{Setting, keys};
pub use shares::{
    NewServerLogEntry, SERVER_LOG_CAP, ServerLogEntry, Share, ShareAccess, ShareKind, ShareSpec,
};
pub use skipped::{SkippedFolder, SkippedFolderRow};
pub use snapshot::{SnapshotChange, SnapshotEntry, SnapshotSummary};
pub use syncs::{ConflictRule, Sync, SyncMode, SyncOverview, SyncPair, SyncSpec};
pub use system_transfers::{NewSystemTransfer, SystemTransfer, SystemTransferState};
pub use transfers::{
    ClashPolicy, LED_ELSEWHERE, NewTransfer, Transfer, TransferKind, TransferState,
};
pub use trash::{NewTrashEntry, TrashEntry, TrashSummary};
pub use types::{
    AccountId, ConflictId, ConnectionId, ContentHash, DAY_MS, EntryKind, ExclusionId, LocationId,
    NoticeId, Page, PageRequest, PairId, RepoId, RunId, RunItemId, ShareId, Side, SideState,
    SyncId, SystemTransferId, TransferId, TrashId, UnixMillis, VaultId,
};
