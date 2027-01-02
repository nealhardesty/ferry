//! Applying a plan (SPEC §6.6).
//!
//! This is the only part of the engine that changes a store. Each item is
//! carried out by the procedure of SPEC §6.6 and then closed with
//! [`Db::complete_item`](ferry_db::Db::complete_item), which writes the
//! snapshot row in the same transaction that marks the item done. That is
//! what makes interruption safe (P4): whatever was complete is in the
//! snapshot, whatever was not is planned again.
//!
//! Three rules shape every action here:
//!
//! * **Look again before changing anything.** Just before a file is
//!   replaced, moved or trashed, its details are read once more. If they
//!   are not what the plan saw, the item is not applied; it is closed as
//!   skipped with the code `changed` and the pair is planned again.
//! * **Nothing is removed that is not first in trash.** If the trash
//!   cannot be written the action is not performed (SPEC §6.8).
//! * **Nothing appears under its real name until it is complete and
//!   verified**, on stores where a partial file would otherwise be seen.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ferry_db::{
    ConflictId, ConflictResolution, EntryKind as RowKind, ItemOutcome, ItemState, LocationId,
    NewConflict, NewTrashEntry, PairId, RunId, RunItemId, Side, SideState, SnapshotChange,
    SnapshotEntry,
};
use ferry_store::{
    Ability, Body, ByteStream, CancelToken, ContentHash, Entry, EntryKind, ErrorKind,
    HashAlgorithm, Precondition, Reason as StoreReason, RelPath, Store, StoreExt, WriteOptions,
};
use futures_util::{StreamExt, TryStreamExt, stream};
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use super::Inner;
use super::hidden::{Growing, HiddenNames};
use super::sure;
use crate::event::{Event, FOLDERS_PER_EVENT};
use crate::filter::{IGNORE_FILE, TRASH_DIR};
use crate::names::{join, split_parent, temp_id, temp_name, trash_path};
use crate::plan::{Action, IgnoreFile, Moved, Plan, PlanItem, db_hash, key_of, side_state};

/// The two stores of a pair.
#[derive(Clone, Debug)]
pub(crate) struct PairStores {
    pub(crate) hub: Arc<dyn Store>,
    pub(crate) target: Arc<dyn Store>,
    pub(crate) hub_location: LocationId,
    pub(crate) target_location: LocationId,
}

impl PairStores {
    pub(crate) fn get(&self, side: Side) -> &Arc<dyn Store> {
        match side {
            Side::Hub => &self.hub,
            Side::Target => &self.target,
        }
    }
}

/// Why applying stopped before the plan was finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The user or the system cancelled.
    Cancelled,
    /// A side rejected the credentials (SPEC §6.13).
    Auth(Side),
    /// Five items in a row could not reach a side (SPEC §6.13).
    Waiting(Side, &'static str),
    /// The database failed.
    Fatal(String),
}

/// What applying a plan came to.
#[derive(Clone, Debug, Default)]
pub(crate) struct Applied {
    pub(crate) stop: Option<Stop>,
    /// An item found the world changed; the pair wants planning again.
    pub(crate) replan: bool,
    pub(crate) hub_changed: bool,
    pub(crate) done: u64,
    pub(crate) failed: u64,
    pub(crate) skipped: u64,
    pub(crate) conflicts: u64,
    pub(crate) open_conflicts: u64,
}

enum Done {
    Completed(Box<ItemOutcome>),
    Skipped(&'static str),
    /// A precondition did not hold: plan the path again.
    Changed,
}

enum Fail {
    Store(ferry_store::Error),
    /// The trash could not be written, so nothing was removed.
    Trash(ferry_store::Error),
    Db(ferry_db::Error),
}

impl From<ferry_store::Error> for Fail {
    fn from(error: ferry_store::Error) -> Self {
        Self::Store(error)
    }
}

impl From<ferry_db::Error> for Fail {
    fn from(error: ferry_db::Error) -> Self {
        Self::Db(error)
    }
}

/// Hashes of what was sent, computed on the way, for stores that return a
/// hash of what they received (SPEC §6.6 step 3).
#[derive(Default)]
struct Tee {
    md5: Md5,
    sha1: Sha1,
    sha256: Sha256,
}

impl Tee {
    fn digest(self, algorithm: HashAlgorithm) -> Option<Vec<u8>> {
        match algorithm {
            HashAlgorithm::Md5 => Some(self.md5.finalize().to_vec()),
            HashAlgorithm::Sha1 => Some(self.sha1.finalize().to_vec()),
            HashAlgorithm::Sha256 => Some(self.sha256.finalize().to_vec()),
            _ => None,
        }
    }
}

/// Reads a file and hashes it with `algorithm`. `None` when the algorithm
/// is not one the engine computes.
pub(crate) async fn hash_file(
    store: &Arc<dyn Store>,
    path: &RelPath,
    algorithm: HashAlgorithm,
    cancel: &CancelToken,
) -> ferry_store::Result<Option<Vec<u8>>> {
    if !matches!(
        algorithm,
        HashAlgorithm::Md5 | HashAlgorithm::Sha1 | HashAlgorithm::Sha256
    ) {
        return Ok(None);
    }
    let mut tee = Tee::default();
    let mut stream = cancel.guard_bytes(store.read(path, None).await?);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        match algorithm {
            HashAlgorithm::Md5 => tee.md5.update(&chunk),
            HashAlgorithm::Sha1 => tee.sha1.update(&chunk),
            _ => tee.sha256.update(&chunk),
        }
    }
    Ok(tee.digest(algorithm))
}

/// Whether what is at a path now is what the plan saw there.
pub(crate) fn still(planned: &Entry, now: &Entry) -> bool {
    if planned.kind != now.kind {
        return false;
    }
    if planned.kind != EntryKind::File {
        return true;
    }
    if planned.size != now.size {
        return false;
    }
    if let (Some(a), Some(b)) = (&planned.version, &now.version)
        && a != b
    {
        return false;
    }
    if let (Some(a), Some(b)) = (planned.modified, now.modified)
        && !a.same_as(b)
    {
        return false;
    }
    true
}

/// Applies plans for one pair within one run.
pub(crate) struct Applier<'a> {
    pub(crate) engine: &'a Inner,
    pub(crate) stores: &'a PairStores,
    pub(crate) run: RunId,
    pub(crate) pair: PairId,
    pub(crate) cancel: &'a CancelToken,
    pub(crate) parallel: usize,
    pub(crate) use_trash: bool,
    pub(crate) trash_days: u32,
    /// The run's date, which names its trash folder (SPEC §6.8).
    pub(crate) date: String,
    /// When the run began, which is in its temporary names.
    pub(crate) started: i64,
    /// The user chose this outcome in the Conflicts inbox: the rule
    /// against replacing a file with an empty one does not apply, and the
    /// first item that completes settles this conflict.
    pub(crate) resolving: Option<(ConflictId, ConflictResolution)>,
    /// The `.syncignore` files the plan was made with, by side and folder
    /// without regard to case (SPEC §6.14). `None` where there is no plan of
    /// a run behind it.
    known: Option<HashMap<(Side, String), Vec<Entry>>>,
    state: State,
}

/// The folders an applier has changed and not yet said so
/// ([`Event::FoldersChanged`]).
struct Touched {
    hub: BTreeSet<String>,
    target: BTreeSet<String>,
    /// Too many to name: everything on that side.
    hub_everything: bool,
    target_everything: bool,
    said: Instant,
}

impl Default for Touched {
    fn default() -> Self {
        Self {
            hub: BTreeSet::new(),
            target: BTreeSet::new(),
            hub_everything: false,
            target_everything: false,
            said: Instant::now(),
        }
    }
}

/// How long changed folders are gathered before they are announced while
/// a run is still at work. An open folder then fills as the run goes,
/// and a run of many small files does not send an event for each.
const SAY_FOLDERS_EVERY: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    touched: Mutex<Touched>,
    /// Folders asked about by [`Applier::newly_ignored`], and the answer.
    asked: Mutex<HashMap<String, bool>>,
    /// The keys of what was to change a store and did not.
    undone: Mutex<Vec<String>>,
    /// Moves that were begun in this run, and found their new name free.
    begun: Mutex<HashSet<i64>>,
    stop: Mutex<Option<Stop>>,
    streak: AtomicU32,
    replan: AtomicBool,
    hub_changed: AtomicBool,
    resolved: AtomicBool,
    done: AtomicU64,
    failed: AtomicU64,
    skipped: AtomicU64,
    conflicts: AtomicU64,
    open_conflicts: AtomicU64,
}

impl<'a> Applier<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        engine: &'a Inner,
        stores: &'a PairStores,
        run: RunId,
        pair: PairId,
        cancel: &'a CancelToken,
        parallel: usize,
        use_trash: bool,
        trash_days: u32,
        date: String,
        started: i64,
    ) -> Self {
        Self {
            engine,
            stores,
            run,
            pair,
            cancel,
            parallel: parallel.max(1),
            use_trash,
            trash_days,
            date,
            started,
            resolving: None,
            known: None,
            state: State::default(),
        }
    }

    /// Has the applier look, before it removes or replaces anything, for
    /// a `.syncignore` that is not one of `files`.
    pub(crate) fn knowing(mut self, files: &[IgnoreFile]) -> Self {
        let mut known: HashMap<(Side, String), Vec<Entry>> = HashMap::new();
        for file in files {
            let key = key_of(&file.entry.path, false);
            known
                .entry((file.side, split_parent(&key).0.to_owned()))
                .or_default()
                .push(file.entry.clone());
        }
        self.known = Some(known);
        self
    }

    /// Whether a folder above `path` has a `.syncignore`, on either side,
    /// that the plan did not know of or that has changed since: somebody
    /// is saying, now, that something here is not to be touched. Each
    /// folder is asked about once.
    async fn newly_ignored(&self, path: &RelPath) -> Result<bool, Fail> {
        let Some(known) = &self.known else {
            return Ok(false);
        };
        let mut dir = Some(split_parent(path.as_str()).0);
        while let Some(at) = dir {
            let seen = self
                .state
                .asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(at)
                .copied();
            let new = match seen {
                Some(new) => new,
                None => {
                    let file = RelPath::new(join(at, IGNORE_FILE))?;
                    let key = split_parent(&key_of(&file, false)).0.to_owned();
                    let mut new = false;
                    for side in [Side::Hub, Side::Target] {
                        if let Some(now) = self.stores.get(side).try_stat(&file).await? {
                            new |= !known
                                .get(&(side, key.clone()))
                                .is_some_and(|then| then.iter().any(|then| still(then, &now)));
                        }
                    }
                    self.state
                        .asked
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(at.to_owned(), new);
                    new
                }
            };
            if new {
                return Ok(true);
            }
            dir = (!at.is_empty()).then(|| split_parent(at).0);
        }
        Ok(false)
    }

    /// Whether something in the folder of `key` was to change in this run
    /// and did not.
    fn something_undone_beside(&self, key: &str) -> bool {
        let folder = split_parent(key).0;
        self.state
            .undone
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|key| {
                key.strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }

    fn now(&self) -> i64 {
        self.engine.clock.now()
    }

    fn stopped(&self) -> bool {
        self.state
            .stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn stop(&self, why: Stop) {
        let mut stop = self
            .state
            .stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if stop.is_none() {
            *stop = Some(why);
        }
    }

    /// Applies `plan`, whose items were journalled as `ids`, in the plan's
    /// order: stage by stage, files in parallel within a stage.
    pub(crate) async fn apply(&self, plan: &Plan, ids: &[RunItemId]) -> Applied {
        let items = &plan.items;
        // What a run that is cut off still owes the next one (SPEC §6.5).
        if self.resolving.is_none() {
            let folders: Vec<(Side, String)> = items
                .iter()
                .filter_map(|item| match &item.action {
                    Action::RemoveDir { side, path } => Some((*side, path.as_str().to_owned())),
                    _ => None,
                })
                .collect();
            if let Err(error) = self.engine.db.owe_folders(self.pair, &folders) {
                self.stop(Stop::Fatal(error.to_string()));
            }
        }
        let mut index = 0;
        while index < items.len() && !self.stopped() {
            let stage = items[index].stage();
            let is_last = |item: &PlanItem| plan.last_rules.contains(&item.key);
            let last = is_last(&items[index]);
            let end = index
                + items[index..]
                    .iter()
                    .take_while(|item| item.stage() == stage && is_last(item) == last)
                    .count();
            // Transfers and trashing run in parallel; renames and folder
            // work go in order, because their order matters.
            let limit = if matches!(stage, 1 | 4) && !last {
                self.parallel
            } else {
                1
            };
            if limit <= 1 {
                for at in index..end {
                    if self.stopped() {
                        break;
                    }
                    if last && self.something_undone_beside(&items[at].key) {
                        let skipped = Ok(Done::Skipped("changed"));
                        if let Err(error) = self.close(ids[at], &items[at], skipped) {
                            self.stop(Stop::Fatal(error.to_string()));
                        }
                        continue;
                    }
                    self.process(ids[at], &items[at]).await;
                }
            } else {
                stream::iter(index..end)
                    .for_each_concurrent(limit, |at| self.process(ids[at], &items[at]))
                    .await;
            }
            index = end;
        }
        self.say_folders(true);
        let state = &self.state;
        Applied {
            stop: state
                .stop
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            replan: state.replan.load(Ordering::SeqCst),
            hub_changed: state.hub_changed.load(Ordering::SeqCst),
            done: state.done.load(Ordering::SeqCst),
            failed: state.failed.load(Ordering::SeqCst),
            skipped: state.skipped.load(Ordering::SeqCst),
            conflicts: state.conflicts.load(Ordering::SeqCst),
            open_conflicts: state.open_conflicts.load(Ordering::SeqCst),
        }
    }

    async fn process(&self, id: RunItemId, item: &PlanItem) {
        if self.stopped() {
            return;
        }
        if self.cancel.is_cancelled() {
            self.stop(Stop::Cancelled);
            return;
        }
        let touches_store = item.stage() <= 4;
        if touches_store {
            self.engine.emit(Event::ItemStarted {
                run: self.run,
                pair: self.pair,
                item: id,
                key: item.key.clone(),
                action: item.journal_action(),
                side: item.side(),
                bytes: item.bytes(),
            });
        }
        // SPEC §6.13: a transient error is retried three times, after 1, 4
        // and 16 seconds.
        let delays = &self.engine.config.retry_delays;
        let mut attempt = 0;
        let mut purged = false;
        let result = loop {
            match self.exec(id, item).await {
                Err(Fail::Store(error) | Fail::Trash(error))
                    if error.kind() == ErrorKind::Quota && !purged && item.side().is_some() =>
                {
                    // SPEC §6.8: out of space. The oldest trash goes first
                    // and the item is tried once more.
                    purged = true;
                    if let Some(side) = item.side() {
                        self.purge_oldest_trash(side).await;
                    }
                }
                Err(Fail::Store(error))
                    if error.is_retryable()
                        && attempt < delays.len()
                        && !self.cancel.is_cancelled() =>
                {
                    let wait = delays[attempt];
                    attempt += 1;
                    if !wait.is_zero()
                        && self
                            .cancel
                            .run(async {
                                tokio::time::sleep(wait).await;
                                Ok(())
                            })
                            .await
                            .is_err()
                    {
                        break Err(Fail::Store(ferry_store::Error::cancelled()));
                    }
                }
                other => break other,
            }
        };
        // Whatever came of it: an item that failed half-way may have
        // written too, and a list asked again for nothing costs little.
        self.touch(item);
        if let (Action::RemoveDir { side, path }, Ok(_)) = (&item.action, &result) {
            // Removed, or it stays with what is in it: nothing is owed.
            let _ = self
                .engine
                .db
                .folder_settled(self.pair, *side, path.as_str());
        }
        let closed = self.close(id, item, result);
        if let Err(error) = closed {
            self.stop(Stop::Fatal(error.to_string()));
        }
        self.say_folders(false);
    }

    /// Notes the folders an item's action changes, on the side it changes.
    fn touch(&self, item: &PlanItem) {
        let parent = |path: &RelPath| split_parent(path.as_str()).0.to_owned();
        let (side, folders): (Side, [Option<String>; 2]) = match &item.action {
            Action::Copy { to, dest, .. } => (*to, [Some(parent(dest)), None]),
            // The trash folder itself appears at the top of the side.
            Action::Trash { side, entry } => {
                (*side, [Some(parent(&entry.path)), Some(String::new())])
            }
            Action::Rename { side, from, to, .. } => {
                (*side, [Some(parent(&from.path)), Some(parent(to))])
            }
            Action::CreateDir { side, path } => (*side, [Some(parent(path)), None]),
            // Its own listing is of a folder that is not there any more.
            Action::RemoveDir { side, path } => {
                (*side, [Some(parent(path)), Some(path.as_str().to_owned())])
            }
            // These touch the database only.
            _ => return,
        };
        let mut touched = self
            .state
            .touched
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let touched = &mut *touched;
        let (set, everything) = match side {
            Side::Hub => (&mut touched.hub, &mut touched.hub_everything),
            Side::Target => (&mut touched.target, &mut touched.target_everything),
        };
        if *everything {
            return;
        }
        set.extend(folders.into_iter().flatten());
        if set.len() > FOLDERS_PER_EVENT {
            set.clear();
            *everything = true;
        }
    }

    /// Announces the folders changed since the last announcement: now if
    /// `now`, otherwise only when it is time ([`SAY_FOLDERS_EVERY`]).
    fn say_folders(&self, now: bool) {
        let (hub, target) = {
            let mut touched = self
                .state
                .touched
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !now && touched.said.elapsed() < SAY_FOLDERS_EVERY {
                return;
            }
            touched.said = Instant::now();
            (
                (
                    std::mem::take(&mut touched.hub),
                    std::mem::take(&mut touched.hub_everything),
                ),
                (
                    std::mem::take(&mut touched.target),
                    std::mem::take(&mut touched.target_everything),
                ),
            )
        };
        for (side, (folders, everything)) in [(Side::Hub, hub), (Side::Target, target)] {
            if folders.is_empty() && !everything {
                continue;
            }
            self.engine.emit(Event::FoldersChanged {
                run: self.run,
                pair: self.pair,
                side,
                folders: folders.into_iter().collect(),
                everything,
            });
        }
    }

    /// Records how an item ended in the journal, and what that means for
    /// the run.
    fn close(
        &self,
        id: RunItemId,
        item: &PlanItem,
        result: Result<Done, Fail>,
    ) -> ferry_db::Result<()> {
        let db = &self.engine.db;
        let now = self.now();
        let state = &self.state;
        let side = item.side().unwrap_or(Side::Target);
        let (item_state, code): (ItemState, Option<String>) = match result {
            Ok(Done::Completed(mut outcome)) => {
                if let Some(settles) = self.resolving
                    && !state.resolved.swap(true, Ordering::SeqCst)
                {
                    outcome.resolves = Some(settles);
                }
                db.complete_item(id, &outcome, now)?;
                state.streak.store(0, Ordering::SeqCst);
                state.done.fetch_add(1, Ordering::SeqCst);
                if item.side() == Some(Side::Hub) && item.is_change() {
                    state.hub_changed.store(true, Ordering::SeqCst);
                }
                if let Action::Conflict {
                    kind, resolution, ..
                } = &item.action
                {
                    state.conflicts.fetch_add(1, Ordering::SeqCst);
                    if resolution.is_none() {
                        state.open_conflicts.fetch_add(1, Ordering::SeqCst);
                    }
                    self.engine.emit(Event::ConflictRaised {
                        run: self.run,
                        pair: self.pair,
                        key: item.key.clone(),
                        kind: *kind,
                        resolution: *resolution,
                    });
                }
                (ItemState::Done, None)
            }
            Ok(Done::Skipped(reason)) => {
                db.skip_item(id, reason, now)?;
                state.skipped.fetch_add(1, Ordering::SeqCst);
                (ItemState::Skipped, Some(reason.to_owned()))
            }
            Ok(Done::Changed) => {
                // SPEC §6.6 step 5: re-classified, not applied.
                db.skip_item(id, "changed", now)?;
                state.replan.store(true, Ordering::SeqCst);
                (ItemState::Skipped, Some("changed".to_owned()))
            }
            Err(Fail::Db(error)) => return Err(error),
            Err(Fail::Store(error))
                if matches!(error.kind(), ErrorKind::Conflict | ErrorKind::NotFound) =>
            {
                // The file changed underneath (ARCHITECTURE §5.1).
                db.skip_item(id, "changed", now)?;
                state.replan.store(true, Ordering::SeqCst);
                (ItemState::Skipped, Some("changed".to_owned()))
            }
            Err(fail) => {
                let (error, trash) = match fail {
                    Fail::Trash(error) => (error, true),
                    Fail::Store(error) => (error, false),
                    Fail::Db(error) => return Err(error),
                };
                let kind = error.kind();
                // SPEC §6.8: the trash could not be written, so the
                // deletion or overwrite was not performed.
                let code = if trash && !kind.is_waiting() && kind != ErrorKind::Auth {
                    "trash_failed"
                } else {
                    crate::error::code_of(&error)
                };
                db.fail_item(id, code, now)?;
                state.failed.fetch_add(1, Ordering::SeqCst);
                match kind {
                    ErrorKind::Cancelled => self.stop(Stop::Cancelled),
                    ErrorKind::Auth => self.stop(Stop::Auth(self.blame(item, &error))),
                    kind if kind.is_waiting() => {
                        // SPEC §6.13: five in a row, and the run pauses as
                        // waiting. Its journal is kept.
                        if state.streak.fetch_add(1, Ordering::SeqCst) + 1 >= 5 {
                            self.stop(Stop::Waiting(self.blame(item, &error), kind.code()));
                        }
                    }
                    _ => state.streak.store(0, Ordering::SeqCst),
                }
                (ItemState::Failed, Some(code.to_owned()))
            }
        };
        let _ = side;
        if item.stage() <= 4 && item_state != ItemState::Done {
            state
                .undone
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(item.key.clone());
        }
        if item.stage() <= 4 || item_state != ItemState::Done {
            self.engine.emit(Event::ItemFinished {
                run: self.run,
                pair: self.pair,
                item: id,
                key: item.key.clone(),
                state: item_state,
                code,
            });
        }
        Ok(())
    }

    /// Which side an error is most likely about. A copy reads one side
    /// and writes the other, and the error does not say which failed, so
    /// the written side is named; the run's result is the same either way.
    fn blame(&self, item: &PlanItem, _error: &ferry_store::Error) -> Side {
        item.side().unwrap_or(Side::Target)
    }

    async fn exec(&self, id: RunItemId, item: &PlanItem) -> Result<Done, Fail> {
        let key = item.key.as_str();
        let now = self.now();
        // SPEC §6.14: a folder may have been skipped since the listing.
        let removes = match &item.action {
            Action::Trash { entry, .. } => Some(&entry.path),
            Action::Copy {
                replaces: Some(old),
                ..
            } => Some(&old.path),
            Action::Rename { from, .. } => Some(&from.path),
            _ => None,
        };
        if let Some(path) = removes
            && self.newly_ignored(path).await?
        {
            return Ok(Done::Changed);
        }
        match &item.action {
            Action::Copy {
                to,
                source,
                dest,
                replaces,
            } => {
                self.copy(id, key, *to, source, dest, replaces.as_ref())
                    .await
            }
            Action::Trash { side, entry } => {
                let store = self.stores.get(*side);
                self.engine.db.begin_item(id, None, now)?;
                match store.try_stat(&entry.path).await? {
                    Some(current) if still(entry, &current) => {}
                    _ => return Ok(Done::Changed),
                }
                let trashed = self.to_trash(*side, store, entry).await?;
                let mut outcome = ItemOutcome::forget(key);
                outcome.trash.extend(trashed);
                Ok(Done::Completed(Box::new(outcome)))
            }
            Action::Rename {
                side,
                from,
                to,
                moved,
            } => self.rename(id, key, *side, from, to, moved.as_ref()).await,
            Action::CreateDir { side, path } => {
                self.engine.db.begin_item(id, None, now)?;
                sure::create_dir(self.stores.get(*side), path).await?;
                Ok(Done::Completed(Box::new(ItemOutcome::put(
                    SnapshotEntry::folder(key, SideState::default(), SideState::default(), now),
                ))))
            }
            Action::RemoveDir { side, path } => {
                let store = self.stores.get(*side);
                self.engine.db.begin_item(id, None, now)?;
                match store.try_stat(path).await? {
                    None => return Ok(Done::Completed(Box::new(ItemOutcome::forget(key)))),
                    Some(entry) if entry.kind != EntryKind::Folder => return Ok(Done::Changed),
                    Some(_) => {}
                }
                match sure::delete(store, path).await {
                    Ok(()) => Ok(Done::Completed(Box::new(ItemOutcome::forget(key)))),
                    // SPEC §6.3: it still holds something the engine has
                    // not seen. The file and the folder stay.
                    Err(error) if error.reason() == Some(StoreReason::FolderNotEmpty) => {
                        Ok(Done::Skipped("not_empty"))
                    }
                    Err(error) => Err(error.into()),
                }
            }
            Action::Record { hub, target, same } => {
                let mut row = SnapshotEntry::file(key, side_state(hub), side_state(target), now);
                if *same {
                    if let Some(hash) = hub.hash.as_ref().or(target.hash.as_ref()) {
                        row = row.with_hash(db_hash(hash));
                    }
                } else {
                    // An add-only sync kept the target's own version
                    // (P5: nothing flows back). The row must not say the
                    // two were ever the same, or a later two-way run would
                    // leave them different for good (P2). So nothing is
                    // recorded of the target's file: it reads as changed
                    // from what Ferry put there, which is the truth. An
                    // add-only run leaves such a file alone; a two-way
                    // run carries it to the hub; a mirror replaces it.
                    row.target = ferry_db::SideState::default();
                }
                Ok(Done::Completed(Box::new(ItemOutcome::put(row))))
            }
            Action::Forget => Ok(Done::Completed(Box::new(ItemOutcome::forget(key)))),
            Action::Conflict {
                kind,
                hub,
                target,
                resolution,
                kept_copy,
            } => {
                let state =
                    |entry: &Option<Entry>| entry.as_ref().map(side_state).unwrap_or_default();
                let is_folder = |entry: &Option<Entry>| {
                    entry.as_ref().is_some_and(|e| e.kind == EntryKind::Folder)
                };
                let mut conflict = NewConflict::new(key, *kind, state(hub), state(target));
                if is_folder(hub) && is_folder(target) {
                    conflict.entry_kind = RowKind::Folder;
                }
                conflict.kept_copy.clone_from(kept_copy);
                conflict.resolution = *resolution;
                Ok(Done::Completed(Box::new(
                    ItemOutcome::unchanged().with_conflict(conflict),
                )))
            }
            Action::Skip { code, .. } => {
                // Leaked once per distinct code, of which there are a
                // dozen: the journal's reason is a static string.
                Ok(Done::Skipped(static_code(code)))
            }
        }
    }

    // ---- copying (SPEC §6.6) -----------------------------------------------

    async fn copy(
        &self,
        id: RunItemId,
        key: &str,
        to: Side,
        source: &Entry,
        dest: &RelPath,
        replaces: Option<&Entry>,
    ) -> Result<Done, Fail> {
        let src_store = self.stores.get(to.other());
        let dst_store = self.stores.get(to);
        let can = dst_store.abilities();
        let now = self.now();

        // Step 1: the source's details, as they are now.
        let Some(src) = src_store.try_stat(&source.path).await? else {
            return Ok(Done::Changed);
        };
        if src.kind != EntryKind::File {
            return Ok(Done::Changed);
        }
        // SPEC §6.2: never replace a file with an empty one. The plan
        // checked; the source may have been emptied since.
        if self.resolving.is_none()
            && src.size == Some(0)
            && replaces.is_some_and(|old| old.size.unwrap_or(0) > 0)
        {
            return Ok(Done::Changed);
        }
        // A first look at the destination saves a transfer that step 5
        // would throw away.
        if !self.dest_is(dst_store, dest, replaces).await? {
            return Ok(Done::Changed);
        }

        // Step 2: where a partial file would be visible, write beside the
        // destination under a temporary name.
        let use_temp = !can.has(Ability::AtomicWrites) && can.has(Ability::Rename);
        let size = src.size.unwrap_or(0);
        let mut trashed: Option<NewTrashEntry> = None;
        let written = if use_temp {
            let (parent, name) = split_parent(dest.as_str());
            let unique = temp_id(&format!("{:x}-{:x}", self.run.0, id.0), self.started);
            let temp = RelPath::new(join(
                parent,
                &temp_name(name, &unique, can.names.max_name_bytes as usize),
            ))?;
            self.engine.db.begin_item(id, Some(temp.as_str()), now)?;
            let written = match self
                .transfer(id, src_store, &src, dst_store, &temp, Precondition::None)
                .await
            {
                Ok(written) => written,
                Err(error) => {
                    self.discard(id, dst_store, &temp).await;
                    return Err(error.into());
                }
            };
            // Step 4: the source again. If it changed while it was being
            // read, the copy is of nothing in particular.
            let again = match src_store.try_stat(&source.path).await {
                Ok(again) => again,
                Err(error) => {
                    self.discard(id, dst_store, &temp).await;
                    return Err(error.into());
                }
            };
            if !again.is_some_and(|again| still(&src, &again)) {
                self.discard(id, dst_store, &temp).await;
                return Ok(Done::Changed);
            }
            // Step 5: the destination again, just before it is replaced.
            match self.dest_is(dst_store, dest, replaces).await {
                Ok(true) => {}
                Ok(false) => {
                    self.discard(id, dst_store, &temp).await;
                    return Ok(Done::Changed);
                }
                Err(error) => {
                    self.discard(id, dst_store, &temp).await;
                    return Err(error.into());
                }
            }
            // Step 6: the old file to trash, the new one into place.
            if let Some(old) = replaces {
                match self.to_trash(to, dst_store, old).await {
                    Ok(entry) => self.note_trashed(entry)?,
                    Err(fail) => {
                        self.discard(id, dst_store, &temp).await;
                        return Err(fail);
                    }
                }
            }
            match sure::rename(dst_store, &temp, dest).await {
                Ok(entry) => {
                    // Keep the written file's hash: a rename does not
                    // change content.
                    let hash = entry.hash.clone().or(written.hash.clone());
                    entry.with_hash(hash)
                }
                Err(error) => {
                    self.discard(id, dst_store, &temp).await;
                    return Err(error.into());
                }
            }
        } else {
            self.engine.db.begin_item(id, None, now)?;
            let mut precondition = Precondition::None;
            let mut trash_copy: Option<RelPath> = None;
            match replaces {
                None => {
                    if can.has(Ability::WriteIfAbsent) {
                        precondition = Precondition::Absent;
                    }
                }
                Some(old) => {
                    if self.use_trash && can.has(Ability::AtomicWrites) && can.has(Ability::Copy) {
                        // The old file stays in place until the new one
                        // lands whole; its copy is already in trash.
                        let (path, entry) = self.copy_to_trash(to, dst_store, old).await?;
                        trash_copy = Some(path);
                        trashed = Some(entry);
                        if let (true, Some(version)) =
                            (can.has(Ability::WriteIfVersion), old.version.clone())
                        {
                            precondition = Precondition::Version(version);
                        }
                    } else {
                        let entry = self.to_trash(to, dst_store, old).await?;
                        self.note_trashed(entry)?;
                        if can.has(Ability::WriteIfAbsent) {
                            precondition = Precondition::Absent;
                        }
                    }
                }
            }
            // This store shows a file while it is being written, and has
            // no rename to hide it behind. The journal keeps the path, so
            // that if the run is killed mid-transfer the next one knows
            // the short file there is its own leaving and not the user's
            // (SPEC §6.13).
            let partial_visible = !can.has(Ability::AtomicWrites);
            if partial_visible {
                self.engine
                    .db
                    .begin_item(id, Some(dest.as_str()), self.now())?;
            }
            match self
                .transfer(id, src_store, &src, dst_store, dest, precondition)
                .await
            {
                Ok(written) => written,
                Err(error) => {
                    if let Some(path) = trash_copy {
                        if self.is_untouched(dst_store, dest, replaces, &error).await {
                            // The overwrite did not happen, so nothing was
                            // trashed after all.
                            self.take_back(to, dst_store, &path).await;
                        } else {
                            // It may have happened, and then the copy is all
                            // there is of the old file (SPEC §6.8).
                            self.note_trashed(trashed)?;
                        }
                    } else if partial_visible {
                        if matches!(error.kind(), ErrorKind::Conflict) {
                            // Something else is there, and it is not ours.
                            let _ = self.engine.db.clear_item_temp(id);
                        } else {
                            // A partial file under the real name, where
                            // the destination was empty before: remove it.
                            self.discard(id, dst_store, dest).await;
                        }
                    }
                    return Err(error.into());
                }
            }
        };

        // The row records the source as it was when the transfer began.
        // If it changed meanwhile (only possible on the direct path; the
        // temporary-file path has already checked), the next plan sees it
        // as changed again and copies again.
        if !use_temp {
            let again = src_store.try_stat(&source.path).await?;
            if !again.is_some_and(|again| still(&src, &again)) {
                self.state.replan.store(true, Ordering::SeqCst);
            }
        }
        let (hub, target) = match to {
            Side::Target => (&src, &written),
            Side::Hub => (&written, &src),
        };
        let mut row = SnapshotEntry::file(key, side_state(hub), side_state(target), now);
        if let Some(hash) = src.hash.as_ref().or(written.hash.as_ref()) {
            row = row.with_hash(db_hash(hash));
        }
        let mut outcome = ItemOutcome::put(row).with_bytes(size);
        outcome.trash.extend(trashed);
        Ok(Done::Completed(Box::new(outcome)))
    }

    /// Records a file that has just moved to trash. This is said at once,
    /// not with the item's completion: the file has moved whether or not
    /// what follows succeeds, and it must be listed and expire like the
    /// rest.
    fn note_trashed(&self, entry: Option<NewTrashEntry>) -> Result<(), Fail> {
        if let Some(entry) = entry {
            self.engine
                .db
                .record_trash(self.pair, &[entry], Some(self.run), self.now())?;
        }
        Ok(())
    }

    /// Whether the destination is as the plan saw it: the file it is to
    /// replace, unchanged; or nothing at all.
    async fn dest_is(
        &self,
        store: &Arc<dyn Store>,
        dest: &RelPath,
        replaces: Option<&Entry>,
    ) -> ferry_store::Result<bool> {
        let current = store.try_stat(dest).await?;
        Ok(match (replaces, current) {
            (None, None) => true,
            (Some(old), Some(current)) => still(old, &current),
            _ => false,
        })
    }

    /// Whether a failed overwrite has surely left the old file where it was.
    /// After silence nobody knows, and what was sent may still arrive after a
    /// look. After any other answer it is looked at: a store that tries again
    /// by itself can refuse because its first attempt had gone through.
    async fn is_untouched(
        &self,
        store: &Arc<dyn Store>,
        dest: &RelPath,
        replaces: Option<&Entry>,
        error: &ferry_store::Error,
    ) -> bool {
        let silent = matches!(
            error.kind(),
            ErrorKind::Unreachable | ErrorKind::Cancelled | ErrorKind::Internal
        );
        !silent && matches!(self.dest_is(store, dest, replaces).await, Ok(true))
    }

    /// Streams `src` to `path` on `dst` and verifies what arrived
    /// (SPEC §6.6 step 3): the size, and the hash where the destination
    /// returns one.
    async fn transfer(
        &self,
        id: RunItemId,
        src_store: &Arc<dyn Store>,
        src: &Entry,
        dst_store: &Arc<dyn Store>,
        path: &RelPath,
        precondition: Precondition,
    ) -> ferry_store::Result<Entry> {
        let can = dst_store.abilities();
        let size = src.size.unwrap_or(0);
        let want_tee = can.has(Ability::ContentHash) && src.hash.is_none();
        let tee: Arc<Mutex<Option<Tee>>> = Arc::new(Mutex::new(None));

        let body = {
            let store = Arc::clone(src_store);
            let source = src.path.clone();
            let cancel = self.cancel.clone();
            let tee = Arc::clone(&tee);
            let events = self.engine.events.clone();
            let run = self.run;
            Body::restartable(move || {
                let store = Arc::clone(&store);
                let source = source.clone();
                // Each attempt starts the hash again.
                *tee.lock().unwrap_or_else(PoisonError::into_inner) = want_tee.then(Tee::default);
                let tee = Arc::clone(&tee);
                let events = events.clone();
                let mut sent = 0_u64;
                let mut reported = 0_u64;
                let opened = stream::once(async move { store.read(&source, None).await })
                    .try_flatten()
                    .map(move |chunk| {
                        if let Ok(bytes) = &chunk {
                            if let Some(tee) =
                                tee.lock().unwrap_or_else(PoisonError::into_inner).as_mut()
                            {
                                tee.md5.update(bytes);
                                tee.sha1.update(bytes);
                                tee.sha256.update(bytes);
                            }
                            sent += bytes.len() as u64;
                            if sent - reported >= 1 << 20 || sent == size {
                                reported = sent;
                                let _ = events.send(Event::ItemProgress {
                                    run,
                                    item: id,
                                    bytes_done: sent,
                                    bytes_total: size,
                                });
                            }
                        }
                        chunk
                    });
                let stream: ByteStream = Box::pin(opened);
                // Cancellation takes effect between chunks.
                cancel.guard_bytes(stream)
            })
            .with_size(size)
        };
        let mut options = WriteOptions::new()
            .expect_size(size)
            .precondition(precondition);
        if let (true, Some(modified)) = (can.has(Ability::SetModified), src.modified) {
            options = options.modified(modified);
        }
        let written = self
            .cancel
            .run(dst_store.write(path, body, options))
            .await?;

        let corrupt = |what: &str| {
            ferry_store::Error::corrupt(format!("{what} after transfer")).with_path(path)
        };
        if written.size != Some(size) {
            let _ = dst_store.delete(path).await;
            return Err(corrupt("the size differs").with_reason(StoreReason::SizeMismatch));
        }
        if let Some(theirs) = &written.hash {
            let ours: Option<Vec<u8>> = match &src.hash {
                Some(hash) if hash.algorithm == theirs.algorithm => Some(hash.digest.to_vec()),
                Some(_) => None,
                None => tee
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                    .and_then(|tee| tee.digest(theirs.algorithm)),
            };
            if let Some(ours) = ours
                && ours.as_slice() != theirs.digest.as_ref()
            {
                let _ = dst_store.delete(path).await;
                return Err(corrupt("the hash differs"));
            }
        }
        Ok(written)
    }

    /// Where hidden names on a side are written down.
    fn hidden(&self, side: Side) -> HiddenNames<'_> {
        HiddenNames::of(
            &self.engine.db,
            match side {
                Side::Hub => self.stores.hub_location,
                Side::Target => self.stores.target_location,
            },
        )
    }

    /// Removes a temporary file and forgets its name. If the file cannot
    /// be removed now, the name stays in the journal and the next run
    /// removes it.
    async fn discard(&self, id: RunItemId, store: &Arc<dyn Store>, temp: &RelPath) {
        match store.delete(temp).await {
            Ok(()) => {
                let _ = self.engine.db.clear_item_temp(id);
            }
            Err(error) if error.is_not_found() => {
                let _ = self.engine.db.clear_item_temp(id);
            }
            Err(_) => {}
        }
    }

    // ---- trash (SPEC §6.8) -------------------------------------------------

    fn trash_record(&self, side: Side, entry: &Entry, path: &RelPath) -> NewTrashEntry {
        NewTrashEntry::file(
            side,
            entry.path.as_str(),
            path.as_str(),
            entry.size,
            self.now(),
            self.trash_days,
        )
    }

    /// Moves a file to its side's trash. With trash switched off for the
    /// sync, deletes it. An error means the file is still where it was, or
    /// that the store would not say: then it is written down where it may
    /// be, and the next run looks ([`settle_trash`]).
    async fn to_trash(
        &self,
        side: Side,
        store: &Arc<dyn Store>,
        entry: &Entry,
    ) -> Result<Option<NewTrashEntry>, Fail> {
        if !self.use_trash {
            sure::delete(store, &entry.path)
                .await
                .map_err(Fail::Trash)?;
            return Ok(None);
        }
        let hidden = self.hidden(side);
        for attempt in 1..=50 {
            let (path, record) = self.trash_place(side, entry, attempt)?;
            match move_to_trash(store, &entry.path, &path, self.cancel, &hidden).await {
                Ok(_) => return Ok(Some(record)),
                Err(error) if trash_name_taken(&error) => {
                    // By a try that got as far as the copy, perhaps.
                    if self.is_unlisted_copy(side, store, entry, &path).await? {
                        sure::delete(store, &entry.path)
                            .await
                            .map_err(Fail::Trash)?;
                        return Ok(Some(record));
                    }
                    self.not_to_trash(side, &path)?;
                }
                Err(error) => return Err(Fail::Trash(error)),
            }
        }
        Err(no_free_name())
    }

    /// Copies a file into trash and leaves the original where it is, for
    /// stores whose writes replace a file in one step.
    async fn copy_to_trash(
        &self,
        side: Side,
        store: &Arc<dyn Store>,
        entry: &Entry,
    ) -> Result<(RelPath, NewTrashEntry), Fail> {
        for attempt in 1..=50 {
            let (path, record) = self.trash_place(side, entry, attempt)?;
            let Err(error) = store.copy(&entry.path, &path).await else {
                return Ok((path, record));
            };
            // The copy may have been made all the same, now or by a try
            // whose answer went missing: a store that asks again by itself
            // then meets its own copy and calls the name taken. Every name
            // would be, one after the other.
            if self.is_unlisted_copy(side, store, entry, &path).await? {
                return Ok((path, record));
            }
            if !trash_name_taken(&error) {
                return Err(Fail::Trash(error));
            }
            self.not_to_trash(side, &path)?;
        }
        Err(no_free_name())
    }

    /// The `attempt`th place in the trash for a file, written down before
    /// anything goes there.
    fn trash_place(
        &self,
        side: Side,
        entry: &Entry,
        attempt: u32,
    ) -> Result<(RelPath, NewTrashEntry), Fail> {
        let path = RelPath::new(trash_path(&self.date, entry.path.as_str(), attempt))
            .map_err(Fail::Trash)?;
        let record = self.trash_record(side, entry, &path);
        self.engine.db.note_to_trash(self.pair, &record)?;
        Ok((path, record))
    }

    /// Nothing went to this place in the trash.
    fn not_to_trash(&self, side: Side, path: &RelPath) -> Result<(), Fail> {
        self.engine
            .db
            .forget_to_trash(self.pair, side, path.as_str())?;
        Ok(())
    }

    /// Whether a place in the trash holds the bytes of `entry` and no trash
    /// lists it: a copy that was made, and not heard of.
    async fn is_unlisted_copy(
        &self,
        side: Side,
        store: &Arc<dyn Store>,
        entry: &Entry,
        path: &RelPath,
    ) -> Result<bool, Fail> {
        let Ok(Some(there)) = store.try_stat(path).await else {
            return Ok(false);
        };
        let db = &self.engine.db;
        if db.lists_in_trash(self.pair, side, path.as_str())? {
            return Ok(false);
        }
        let limit = self.engine.config.hash_limit;
        let same = same_bytes(store, entry, &there, limit, self.cancel).await;
        Ok(matches!(same, Ok(true)))
    }

    /// Takes a copy out of the trash again. One that stays is listed by the
    /// next run.
    async fn take_back(&self, side: Side, store: &Arc<dyn Store>, path: &RelPath) {
        if sure::delete(store, path).await.is_ok() {
            let _ = self.not_to_trash(side, path);
        }
    }

    /// SPEC §6.8: when a store runs out of space, the oldest trash is
    /// purged first.
    async fn purge_oldest_trash(&self, side: Side) {
        let Ok(oldest) = self.engine.db.oldest_trash(self.pair, side, 50) else {
            return;
        };
        let store = self.stores.get(side);
        let mut gone = Vec::new();
        for entry in oldest {
            let Ok(path) = RelPath::new(&entry.trash_path) else {
                continue;
            };
            match store.delete(&path).await {
                Ok(()) => gone.push(entry.id),
                Err(error) if error.is_not_found() => gone.push(entry.id),
                Err(_) => {}
            }
        }
        let _ = self.engine.db.forget_trash(&gone);
    }

    // ---- renames (SPEC §6.4, §6.7) -----------------------------------------

    async fn rename(
        &self,
        id: RunItemId,
        key: &str,
        side: Side,
        from: &Entry,
        to: &RelPath,
        moved: Option<&Moved>,
    ) -> Result<Done, Fail> {
        let store = self.stores.get(side);
        let now = self.now();
        // Where the store cannot rename, a move is a copy and a delete,
        // and an interruption between the two leaves both. The journal
        // keeps the destination, so the next run finishes the move
        // instead of meeting a stray duplicate (SPEC §6.13).
        let emulated = !store.abilities().has(Ability::Rename);
        self.engine
            .db
            .begin_item(id, emulated.then(|| to.as_str()), now)?;
        match store.try_stat(&from.path).await? {
            Some(current) if still(from, &current) => {}
            _ => {
                let _ = self.engine.db.clear_item_temp(id);
                return Ok(Done::Changed);
            }
        }
        let limit = self.engine.config.hash_limit;
        let hidden = self.hidden(side);
        let there = store.try_stat(to).await?;
        let begun = {
            let mut begun = self
                .state
                .begun
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if there.is_none() {
                begun.insert(id.0);
            }
            begun.contains(&id.0)
        };
        if let Some(there) = there {
            // The same for a folder: this item made it, and goes on.
            if begun && from.kind == EntryKind::Folder && there.kind == EntryKind::Folder {
                let entry =
                    move_tree_by_file(store, &from.path, to, limit, self.cancel, &hidden).await?;
                return Ok(Self::renamed(key, side, moved, &entry, now));
            }
            // A try before this one may have got as far as the copy, and not
            // heard of it.
            if !same_bytes(store, from, &there, limit, self.cancel).await? {
                let _ = self.engine.db.clear_item_temp(id);
                return Ok(Done::Changed);
            }
            sure::delete(store, &from.path).await?;
            return Ok(Self::renamed(key, side, moved, &there, now));
        }
        let entry = match in_one_step(store, &from.path, to).await? {
            Some(entry) => entry,
            None => {
                // Found out only now that it takes two steps: to another
                // disk of the same store.
                if !emulated {
                    self.engine.db.begin_item(id, Some(to.as_str()), now)?;
                }
                if from.kind == EntryKind::Folder {
                    let moved =
                        move_tree_by_file(store, &from.path, to, limit, self.cancel, &hidden).await;
                    if moved.is_err() && take_back_folders(store, to).await {
                        let _ = self.engine.db.clear_item_temp(id);
                    }
                    moved?
                } else {
                    carry_file(store, &from.path, to, None, self.cancel, &hidden).await?
                }
            }
        };
        Ok(Self::renamed(key, side, moved, &entry, now))
    }

    /// What a rename that is done changes in the snapshot.
    fn renamed(key: &str, side: Side, moved: Option<&Moved>, entry: &Entry, now: i64) -> Done {
        let outcome = match moved {
            // A conflict copy changes no snapshot row: the path it left
            // is settled by the items beside this one.
            None => ItemOutcome::unchanged(),
            Some(moved) => {
                let (hub, target) = match side {
                    Side::Target => (&moved.other, entry),
                    Side::Hub => (entry, &moved.other),
                };
                let mut row = SnapshotEntry::file(key, side_state(hub), side_state(target), now);
                if let Some(hash) = moved.other.hash.as_ref().or(entry.hash.as_ref()) {
                    row = row.with_hash(db_hash(hash));
                }
                ItemOutcome::moved(moved.from_key.clone(), key).and(SnapshotChange::Put(row))
            }
        };
        Done::Completed(Box::new(outcome))
    }
}

fn no_free_name() -> Fail {
    Fail::Trash(ferry_store::Error::conflict("no free name in the trash"))
}

/// Settles what was on its way to a pair's trash when a run was cut off, or
/// when the store gave no answer: a file that arrived is listed, and expires
/// like the rest (SPEC §6.8). Asked again at the next run while the store
/// will not say.
pub(crate) async fn settle_trash(
    db: &ferry_db::Db,
    pair: PairId,
    stores: [&Arc<dyn Store>; 2],
    run: Option<RunId>,
    now: i64,
) -> ferry_db::Result<()> {
    for entry in db.on_the_way_to_trash(pair)? {
        let store = match entry.side {
            Side::Hub => stores[0],
            Side::Target => stores[1],
        };
        let there = match RelPath::new(&entry.trash_path) {
            Ok(path) => store.try_stat(&path).await,
            Err(_) => Ok(None),
        };
        match there {
            // A folder there is an older one: a file of its name went to the
            // trash on the same day as something in it.
            Ok(Some(there))
                if there.kind == EntryKind::File
                    && !db.lists_in_trash(pair, entry.side, &entry.trash_path)? =>
            {
                db.record_trash(pair, &[entry], run, now)?;
            }
            Ok(_) => db.forget_to_trash(pair, entry.side, &entry.trash_path)?,
            Err(_) => {}
        }
    }
    Ok(())
}

/// Whether a place in the trash is taken: by a file of the same name
/// trashed earlier the same day, or by a file where a folder is wanted
/// (a file `x` trashed, and now `x/y`), or the reverse. The next dated
/// folder is tried.
fn trash_name_taken(error: &ferry_store::Error) -> bool {
    matches!(
        error.reason(),
        Some(StoreReason::AlreadyExists | StoreReason::NotAFolder | StoreReason::IsAFolder)
    )
}

/// The journal's reason codes are static strings. Skip codes come from a
/// small fixed set; anything else is filed under one name.
fn static_code(code: &str) -> &'static str {
    const KNOWN: [&str; 12] = [
        "link",
        "read_only",
        "name_forbidden_character",
        "name_control_character",
        "name_trailing_dot",
        "name_trailing_space",
        "name_reserved",
        "name_too_long",
        "path_too_long",
        "not_empty",
        "changed",
        "unsynced_changes",
    ];
    KNOWN
        .into_iter()
        .find(|known| *known == code)
        .unwrap_or("skipped")
}

/// Moves something inside a store in one step. `None`, with nothing done,
/// where that takes a copy and a delete: the store has no rename, or the
/// place is on another disk.
async fn in_one_step(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
) -> ferry_store::Result<Option<Entry>> {
    if !store.abilities().has(Ability::Rename) {
        return Ok(None);
    }
    match sure::rename(store, from, to).await {
        Ok(entry) => Ok(Some(entry)),
        Err(error) if error.is_another_disk() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Moves one file inside a store, in one step where the store can;
/// otherwise a copy and a delete. Refuses an existing destination.
///
/// # Errors
///
/// As the store's. The file is then still where it was; it may be at the
/// destination as well, whole.
pub async fn move_file(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
    cancel: &CancelToken,
    hidden: &HiddenNames<'_>,
) -> ferry_store::Result<Entry> {
    match in_one_step(store, from, to).await? {
        Some(entry) => Ok(entry),
        None => carry_file(store, from, to, None, cancel, hidden).await,
    }
}

/// Moves one file into the trash. Where that is on another disk, the copy
/// grows at the top of the side and not in the trash: a listing finds it
/// there and clears it away if the app is ended half-way (SPEC §6.13), and
/// nothing looks into the trash.
pub(crate) async fn move_to_trash(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
    cancel: &CancelToken,
    hidden: &HiddenNames<'_>,
) -> ferry_store::Result<Entry> {
    match in_one_step(store, from, to).await? {
        Some(entry) => Ok(entry),
        None => carry_file(store, from, to, Some(""), cancel, hidden).await,
    }
}

/// The long way to move a file: a copy, and then a delete. `growing` is the
/// folder in which the copy is made; without one it is made beside its
/// place.
async fn carry_file(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
    growing: Option<&str>,
    cancel: &CancelToken,
    names: &HiddenNames<'_>,
) -> ferry_store::Result<Entry> {
    let can = store.abilities();
    if store.try_stat(to).await?.is_some() {
        return Err(ferry_store::Error::conflict("the destination exists")
            .with_reason(StoreReason::AlreadyExists)
            .with_path(to));
    }
    let source = store.stat(from).await?;
    // A file that is half there is not to be seen under its real name.
    let hidden = if can.has(Ability::Rename) {
        let (parent, name) = split_parent(to.as_str());
        let id = HIDDEN.fetch_add(1, Ordering::Relaxed) ^ started();
        let id = temp_id(&format!("{id:x}"), now_ms());
        let name = temp_name(name, &id, can.names.max_name_bytes as usize);
        Some(RelPath::new(join(growing.unwrap_or(parent), &name))?)
    } else {
        None
    };
    // Written down before the first byte, so that whatever cuts this off
    // the next run finds the file by its name.
    let noted = hidden.as_ref().map(|path| names.begin(path)).transpose()?;
    let first = hidden.as_ref().unwrap_or(to);
    let taken_back = async |noted: Option<Growing<'_>>, error: ferry_store::Error| {
        match noted {
            Some(noted) => noted.remove(store, first).await,
            None => {
                let _ = store.delete(first).await;
            }
        }
        Err(error)
    };
    let copied = match copy_file(store, &source, first, cancel).await {
        Ok(copied) => copied,
        // Without a hidden name this is the real one, and what is there may
        // be another's: `copy_file` has removed what was its own. Or the
        // copy was made, and only the answer is missing.
        Err(error) if noted.is_none() => match store.try_stat(to).await {
            Ok(Some(there))
                if matches!(
                    same_bytes(store, &source, &there, LOOK_LIMIT, cancel).await,
                    Ok(true)
                ) =>
            {
                there
            }
            _ => return Err(error),
        },
        Err(error) => return taken_back(noted, error).await,
    };
    if copied.size != source.size {
        return taken_back(
            noted,
            ferry_store::Error::corrupt("the copy is not as long as the file")
                .with_reason(StoreReason::SizeMismatch)
                .with_path(to),
        )
        .await;
    }
    // Somebody may have written to it while it was copied. Then the copy is
    // of nothing in particular, and the file stays.
    match store.try_stat(from).await {
        Ok(Some(now)) if still(&source, &now) => {}
        Ok(_) => {
            return taken_back(
                noted,
                ferry_store::Error::conflict("the file changed while it was moved")
                    .with_reason(StoreReason::VersionMismatch)
                    .with_path(from),
            )
            .await;
        }
        Err(error) => return taken_back(noted, error).await,
    }
    let entry = match &hidden {
        None => copied,
        Some(hidden) => match sure::rename(store, hidden, to).await {
            Ok(entry) => entry,
            Err(error) => return taken_back(noted, error).await,
        },
    };
    if let Some(noted) = noted {
        noted.gone();
    }
    sure::delete(store, from).await?;
    Ok(entry)
}

/// How much is read to see whether a copy was made whose answer went
/// missing. A longer file is copied again by the next run.
const LOOK_LIMIT: u64 = 64 * 1024 * 1024;

/// Tells the hidden names of [`carry_file`] apart, within this process and
/// from those of an earlier one.
static HIDDEN: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |now| i64::try_from(now.as_millis()).unwrap_or(0))
}

fn started() -> u64 {
    static AT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        now.map_or(0, |now| u64::try_from(now.as_micros()).unwrap_or(0) << 12)
    })
}

/// Copies a file inside a store to a free name, by the store itself where
/// it can.
async fn copy_file(
    store: &Arc<dyn Store>,
    source: &Entry,
    to: &RelPath,
    cancel: &CancelToken,
) -> ferry_store::Result<Entry> {
    let can = store.abilities();
    if can.has(Ability::Copy) {
        return store.copy(&source.path, to).await;
    }
    let body = {
        let store = Arc::clone(store);
        let from = source.path.clone();
        let cancel = cancel.clone();
        Body::restartable(move || {
            let store = Arc::clone(&store);
            let from = from.clone();
            let stream: ByteStream =
                Box::pin(stream::once(async move { store.read(&from, None).await }).try_flatten());
            cancel.guard_bytes(stream)
        })
    };
    let mut options = WriteOptions::new().expect_size(source.size.unwrap_or(0));
    if can.has(Ability::WriteIfAbsent) {
        options = options.if_absent();
    }
    if let (true, Some(modified)) = (can.has(Ability::SetModified), source.modified) {
        options = options.modified(modified);
    }
    match store.write(to, body, options).await {
        Ok(entry) => Ok(entry),
        Err(error) => {
            if !matches!(error.kind(), ErrorKind::Conflict) {
                let _ = store.delete(to).await;
            }
            Err(error)
        }
    }
}

/// Whether two files in one store hold the same bytes: by their hashes
/// where the store supplies them, otherwise by reading both, up to
/// `limit` bytes each. `false` whenever it cannot be shown, and for one file
/// under two names: whoever asks may delete one of the two.
pub(crate) async fn same_bytes(
    store: &Arc<dyn Store>,
    a: &Entry,
    b: &Entry,
    limit: u64,
    cancel: &CancelToken,
) -> ferry_store::Result<bool> {
    if a.kind != EntryKind::File || b.kind != EntryKind::File || a.size != b.size {
        return Ok(false);
    }
    if key_of(&a.path, false) == key_of(&b.path, false)
        || (a.store_id.is_some() && a.store_id == b.store_id)
    {
        return Ok(false);
    }
    if let (Some(x), Some(y)) = (&a.hash, &b.hash)
        && x.algorithm == y.algorithm
    {
        return Ok(x.digest == y.digest);
    }
    if a.size.unwrap_or(0) > limit {
        return Ok(false);
    }
    let x = hash_file(store, &a.path, HashAlgorithm::Sha256, cancel).await?;
    let y = hash_file(store, &b.path, HashAlgorithm::Sha256, cancel).await?;
    Ok(x.is_some() && x == y)
}

/// Moves one file to a place that may already hold it: the second half of
/// a move that was cut short between its copy and its delete. The source
/// is deleted only when the destination is shown to hold the same bytes.
async fn move_or_finish(
    store: &Arc<dyn Store>,
    source: &Entry,
    to: &RelPath,
    limit: u64,
    cancel: &CancelToken,
    hidden: &HiddenNames<'_>,
) -> ferry_store::Result<()> {
    match store.try_stat(to).await? {
        None => {
            move_file(store, &source.path, to, cancel, hidden).await?;
            Ok(())
        }
        Some(there) => {
            if same_bytes(store, source, &there, limit, cancel).await? {
                sure::delete(store, &source.path).await
            } else {
                Err(ferry_store::Error::conflict("the destination exists")
                    .with_reason(StoreReason::AlreadyExists)
                    .with_path(to))
            }
        }
    }
}

/// Removes the folders that [`move_tree_by_file`] made under a free name
/// when it moved nothing into them. The next try would call that name taken,
/// take another, and leave these. `false` when something is there, or the
/// store will not say.
async fn take_back_folders(store: &Arc<dyn Store>, root: &RelPath) -> bool {
    let Ok(mut below) = store.walk_all(root).await else {
        return false;
    };
    if below.iter().any(|entry| entry.kind != EntryKind::Folder) {
        return false;
    }
    below.sort_by(|a, b| b.path.as_str().cmp(a.path.as_str()));
    for path in below.iter().map(|entry| &entry.path).chain([root]) {
        // A folder that got something meanwhile refuses.
        if sure::delete(store, path).await.is_err() {
            return false;
        }
    }
    true
}

/// Finishes a move that an earlier run began on a store that cannot
/// rename, and was cut short in (SPEC §6.13). Nothing is ever deleted
/// that is not shown to exist, whole, at the destination; anything in
/// doubt is left where it is for the planner to look at afresh.
pub(crate) async fn resume_move(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
    limit: u64,
    cancel: &CancelToken,
    hidden: &HiddenNames<'_>,
) -> ferry_store::Result<()> {
    let (Some(source), Some(dest)) = (store.try_stat(from).await?, store.try_stat(to).await?)
    else {
        // The move never began, or it finished.
        return Ok(());
    };
    match (source.kind, dest.kind) {
        (EntryKind::File, EntryKind::File) => {
            if same_bytes(store, &source, &dest, limit, cancel).await? {
                sure::delete(store, from).await?;
            }
            Ok(())
        }
        (EntryKind::Folder, EntryKind::Folder) => {
            match move_tree_by_file(store, from, to, limit, cancel, hidden).await {
                Ok(_) => Ok(()),
                // A file that differs at the destination: leave both.
                Err(error) if error.reason() == Some(StoreReason::AlreadyExists) => Ok(()),
                Err(error) => Err(error),
            }
        }
        _ => Ok(()),
    }
}

/// The short files an interrupted move left at its destination, on a
/// store that shows a file while it is being written: each is there
/// beside a longer original. They are the move's own, and in the way of
/// finishing it.
pub(crate) async fn partial_leftovers(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
) -> ferry_store::Result<Vec<Entry>> {
    if store.abilities().has(Ability::AtomicWrites) {
        return Ok(Vec::new());
    }
    let (Some(source), Some(dest)) = (store.try_stat(from).await?, store.try_stat(to).await?)
    else {
        return Ok(Vec::new());
    };
    let shorter = |source: &Entry, dest: &Entry| {
        dest.kind == EntryKind::File
            && source.kind == EntryKind::File
            && dest.size.unwrap_or(0) < source.size.unwrap_or(0)
    };
    match (source.kind, dest.kind) {
        (EntryKind::File, EntryKind::File) => Ok(if shorter(&source, &dest) {
            vec![dest]
        } else {
            Vec::new()
        }),
        (EntryKind::Folder, EntryKind::Folder) => {
            let mut out = Vec::new();
            for entry in store.walk_all(from).await? {
                let Some(rest) = entry.path.strip_prefix(from) else {
                    continue;
                };
                let Ok(there) = to.join(rest.as_str()) else {
                    continue;
                };
                if let Some(dest) = store.try_stat(&there).await?
                    && shorter(&entry, &dest)
                {
                    out.push(dest);
                }
            }
            Ok(out)
        }
        _ => Ok(Vec::new()),
    }
}

/// Moves a folder and everything in it, file by file, which can be repeated
/// after an interruption.
async fn move_tree_by_file(
    store: &Arc<dyn Store>,
    from: &RelPath,
    to: &RelPath,
    limit: u64,
    cancel: &CancelToken,
    hidden: &HiddenNames<'_>,
) -> ferry_store::Result<Entry> {
    let mut below = store.walk_all(from).await?;
    below.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
    sure::create_dir(store, to).await?;
    for entry in &below {
        cancel.check()?;
        let Some(rest) = entry.path.strip_prefix(from) else {
            continue;
        };
        let dest = to.join_path(&rest);
        match entry.kind {
            EntryKind::Folder => sure::create_dir(store, &dest).await?,
            EntryKind::File => move_or_finish(store, entry, &dest, limit, cancel, hidden).await?,
            // Links and special files are not content; they stay.
            _ => {}
        }
    }
    for entry in below.iter().rev() {
        if entry.kind == EntryKind::Folder {
            match store.delete(&entry.path).await {
                Ok(()) => {}
                Err(error) if error.is_not_found() => {}
                Err(error) if error.reason() == Some(StoreReason::FolderNotEmpty) => {}
                Err(error) => return Err(error),
            }
        }
    }
    match store.delete(from).await {
        Ok(()) => {}
        Err(error) if error.is_not_found() => {}
        Err(error) if error.reason() == Some(StoreReason::FolderNotEmpty) => {}
        Err(error) => return Err(error),
    }
    Ok(Entry::folder(to.clone()))
}

/// Deletes a trashed file and then every folder above it that is left
/// empty, up to and including the trash folder itself.
pub(crate) async fn delete_from_trash(
    store: &Arc<dyn Store>,
    trash_path: &str,
) -> ferry_store::Result<()> {
    let path = RelPath::new(trash_path)?;
    match store.delete(&path).await {
        Ok(()) => {}
        Err(error) if error.is_not_found() => {}
        Err(error) => return Err(error),
    }
    let mut at = path;
    while let Some(parent) = at.parent() {
        if parent.is_root() || !parent.as_str().starts_with(TRASH_DIR) {
            break;
        }
        if store.delete(&parent).await.is_err() {
            break;
        }
        at = parent;
    }
    Ok(())
}

/// A hash a store supplied, compared with one computed here.
pub(crate) fn hash_equals(supplied: &ContentHash, computed: &[u8]) -> bool {
    supplied.digest.as_ref() == computed
}
