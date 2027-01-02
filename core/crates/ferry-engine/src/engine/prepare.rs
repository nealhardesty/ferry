//! Getting a pair ready to plan: conditions, stores, leftovers, listings,
//! identity of each top folder, and the plan itself (SPEC §5.5 steps 2 and 3).

use std::collections::HashMap;
use std::sync::Arc;

use ferry_db::{
    ItemAction, Location, LocationKind, LocationMarker, MarkerKind, NewTrashEntry, RunResult, Side,
    SnapshotEntry, SyncPair, keys,
};
use ferry_store::{Ability, Entry, EntryKind, HashAlgorithm, Reason, RelPath, Store, StoreExt};

use super::apply::{
    delete_from_trash, hash_equals, hash_file, move_to_trash, partial_leftovers, resume_move,
    settle_trash,
};
use super::feed::Made;
use super::hidden::HiddenNames;
use super::skip::{IgnoreRead, Remembered};
use super::{Engine, PairReport, RunCtx, pair_unmet, unopened};
use crate::error::{Error, Result};
use crate::event::Event;
use crate::filter::{Filter, is_temp_name};
use crate::names::{date_stamp, split_parent, temp_made_at, trash_path};
use crate::plan::{
    Compare, Excluded, IgnoreFile, Limits, PairInput, Plan, SideInput, SkippedFolder, key_of,
    pair_case_sensitive, plan_pair,
};

/// Whether a plan would remove anything from either side.
fn removes(plan: &Plan) -> bool {
    plan.items.iter().any(|item| {
        matches!(
            item.action,
            crate::plan::Action::Trash { .. } | crate::plan::Action::RemoveDir { .. }
        )
    })
}

/// One side's listing.
#[derive(Debug)]
pub(crate) struct Scan {
    pub(crate) entries: Arc<Vec<Entry>>,
    /// Whether every folder was listed, or a change feed was applied to
    /// the last listing (SPEC §6.23).
    pub(crate) made: Made,
    pub(crate) free: Option<u64>,
    /// The top folder's stable ID, where the store has one (SPEC §6.19).
    pub(crate) top_id: Option<String>,
}

/// A pair, scanned and planned.
pub(crate) struct Prepared {
    pub(crate) pair: SyncPair,
    pub(crate) target_location: Location,
    pub(crate) target: Arc<dyn Store>,
    /// Each top folder's stable ID as the listing found it (SPEC §6.19).
    pub(crate) hub_id: Option<String>,
    pub(crate) target_id: Option<String>,
    /// The `.syncignore` files the plan was made with.
    pub(crate) ignore_files: Vec<IgnoreFile>,
    pub(crate) plan: Plan,
}

/// Why a pair could not be prepared.
pub(crate) enum PairSetup {
    /// The pair is finished for this run without being planned: waiting
    /// for a condition or a connection, or failed.
    Ended(Box<PairReport>),
    /// The call itself failed.
    Error(Error),
}

impl From<Error> for PairSetup {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

impl From<ferry_db::Error> for PairSetup {
    fn from(error: ferry_db::Error) -> Self {
        Self::Error(error.into())
    }
}

/// Why a pair is waiting when a side is inside a vault that was unlocked
/// to skip the entries it cannot read (SPEC §10.4). The pair's detail is
/// this and the side: `locked.skipping_unreadable:hub` or
/// `locked.skipping_unreadable:target`.
///
/// The code is a kind and a finer reason, as a store's codes are
/// (ARCHITECTURE §5.1.1). To a sync such a vault is locked: it is not
/// open in a way a sync can use, and unlocking it is what ends the wait.
/// Whoever knows only `locked` shows the right thing and starts the sync
/// again at the right moment; whoever reads the reason can say more.
pub const SKIPPING_UNREADABLE: &str = "locked.skipping_unreadable";

/// The detail of a pair that waits because `store` would leave entries
/// out of its listing (SPEC §10.4), or `None` for any other store.
///
/// Such a listing leaves out what does not decrypt, and the planner would
/// take a name that is missing for a file that was deleted and remove the
/// other side's copy (P1). The pair waits instead, like one whose vault
/// is locked, and runs when the vault is unlocked the ordinary way.
pub(crate) fn skipping_unreadable(store: &Arc<dyn Store>, side: Side) -> Option<String> {
    store
        .abilities()
        .partial_listings
        .then(|| format!("{SKIPPING_UNREADABLE}:{side}"))
}

/// Refuses a call that would delete on the strength of a listing when
/// `store` would leave entries out of its own (SPEC §10.4): settling a
/// conflict, emptying a sync's trash, removing the copies of something
/// that is excluded. A run waits for such a vault; a call that the user
/// made cannot wait, so it is refused, with the same code a waiting pair
/// has in its detail, and nothing is changed.
///
/// # Errors
///
/// [`SKIPPING_UNREADABLE`], of kind `Locked`.
pub(crate) fn refuse_skipping(store: &Arc<dyn Store>, side: Side, what: &str) -> Result<()> {
    if store.abilities().partial_listings {
        return Err(Error::invalid(
            SKIPPING_UNREADABLE,
            format!(
                "the {side} is in a vault that was unlocked to skip what it cannot read, \
                 and {what} needs everything in it: unlock the vault the ordinary way"
            ),
        ));
    }
    Ok(())
}

/// Ends the pair the way a store's failure says to.
fn ended(pair: &SyncPair, side: Side, error: &ferry_store::Error) -> PairSetup {
    let (result, code) = unopened(error);
    PairSetup::Ended(Box::new(PairReport::ended(
        pair.id,
        result,
        format!("{code}:{side}"),
    )))
}

impl Engine {
    /// A side's name in a conflict copy (SPEC §6.7): Ferry's device name
    /// for a device folder, the connection's name for a remote one.
    pub(crate) fn label(&self, location: &Location) -> Result<String> {
        let db = &self.inner.db;
        Ok(match location.kind {
            LocationKind::Device | LocationKind::ICloud => db
                .setting(&keys::DEVICE_NAME)?
                .unwrap_or_else(|| location.name.clone()),
            LocationKind::Remote => match location.connection_id {
                Some(id) => db.connection(id)?.name.clone(),
                None => location.name.clone(),
            },
            LocationKind::Vault => location.name.clone(),
        })
    }

    /// Lists a side completely. A listing that fails part-way is an
    /// error, never a short listing: the planner must not mistake what it
    /// was not told about for what was deleted.
    ///
    /// A side whose store has a change feed is listed from what is kept
    /// of its last listing and what the feed says changed since (SPEC
    /// §6.23), unless `full` asks for every folder to be listed, or the
    /// feed cannot be used.
    pub(crate) async fn scan(
        &self,
        store: &Arc<dyn Store>,
        location: &Location,
        ctx: &RunCtx<'_>,
        full: bool,
    ) -> ferry_store::Result<Scan> {
        let cancel = &ctx.options.cancel;
        let mut made = Made::Full;
        let entries = if !self.feeds(store, location) {
            cancel.run(store.walk_all(&RelPath::root())).await?
        } else if full {
            self.scan_full(store, location, cancel).await?
        } else {
            match self.scan_feed(store, location, cancel).await? {
                Ok(entries) => {
                    made = Made::Feed;
                    entries
                }
                Err(_) => self.scan_full(store, location, cancel).await?,
            }
        };
        let free = if store.abilities().has(Ability::Usage) {
            match store.usage().await {
                Ok(usage) => usage.available,
                Err(_) => None,
            }
        } else {
            None
        };
        let top_id = read_top_id(store).await?;
        Ok(Scan {
            entries: Arc::new(entries),
            made,
            free,
            top_id,
        })
    }

    /// Checks a pair's conditions, opens its target, clears what an
    /// interrupted run left, lists both sides and plans.
    ///
    /// With `touch` false nothing at all is changed, for a preview.
    ///
    /// A plan that would remove anything is never made from a listing
    /// that came from a change feed (SPEC §6.23): both sides are listed
    /// in full and the pair is planned again. A feed that left something
    /// out can then cost a listing, never a file.
    pub(crate) async fn prepare(
        &self,
        ctx: &RunCtx<'_>,
        pair: &SyncPair,
        hub_scan: &mut Option<Arc<Scan>>,
        touch: bool,
    ) -> std::result::Result<Prepared, PairSetup> {
        let (mut prepared, by_feed) = self.prepare_once(ctx, pair, hub_scan, touch, false).await?;
        if by_feed && removes(&prepared.plan) {
            if hub_scan
                .as_ref()
                .is_some_and(|scan| scan.made == Made::Feed)
            {
                *hub_scan = None;
            }
            prepared = self.prepare_once(ctx, pair, hub_scan, touch, true).await?.0;
        }
        if let Some(run) = ctx.run {
            self.inner.emit(Event::PairPlanned {
                run,
                pair: prepared.pair.id,
                summary: prepared.plan.summary,
                guards: prepared.plan.guards.clone(),
            });
        }
        Ok(prepared)
    }

    /// One pass of [`Engine::prepare`]; also says whether either listing
    /// came from a change feed.
    async fn prepare_once(
        &self,
        ctx: &RunCtx<'_>,
        pair: &SyncPair,
        hub_scan: &mut Option<Arc<Scan>>,
        touch: bool,
        full: bool,
    ) -> std::result::Result<(Prepared, bool), PairSetup> {
        let inner = &*self.inner;
        let db = &inner.db;
        // Read again: an earlier pass of this run may have established
        // the snapshot.
        let pair = db.pair(pair.id)?;
        let target_location = db.location(pair.target_location_id)?;

        // SPEC §5.4: conditions are checked for each target separately.
        if let Some(first) = pair_unmet(
            &ctx.conditions,
            &ctx.options.environment,
            ctx.hub_location,
            &target_location,
        ) {
            return Err(PairSetup::Ended(Box::new(PairReport::ended(
                pair.id,
                RunResult::Waiting,
                first.code(),
            ))));
        }
        let target = match inner.stores.open(&target_location).await {
            Ok(target) => target,
            Err(error) => return Err(ended(&pair, Side::Target, &error)),
        };
        // SPEC §10.4: before anything on it is read, cleared or planned.
        if let Some(detail) = skipping_unreadable(&target, Side::Target) {
            return Err(PairSetup::Ended(Box::new(PairReport::ended(
                pair.id,
                RunResult::Waiting,
                detail,
            ))));
        }
        if let Some(run) = ctx.run {
            inner.emit(Event::PairScanning { run, pair: pair.id });
        }
        if touch {
            self.clear_leftovers(ctx, &pair, &target).await?;
            self.purge_expired_trash(ctx, &pair, &target).await?;
        }

        let hub = match hub_scan {
            Some(scan) => Arc::clone(scan),
            None => {
                let scan = match self.scan(&ctx.hub, ctx.hub_location, ctx, full).await {
                    Ok(scan) => Arc::new(scan),
                    Err(error) => return Err(ended(&pair, Side::Hub, &error)),
                };
                *hub_scan = Some(Arc::clone(&scan));
                scan
            }
        };
        let theirs = match self.scan(&target, &target_location, ctx, full).await {
            Ok(scan) => scan,
            Err(error) => return Err(ended(&pair, Side::Target, &error)),
        };
        if touch {
            self.remove_old_temps(&ctx.hub, &hub.entries).await;
            self.remove_old_temps(&target, &theirs.entries).await;
        }

        let hub_abilities = ctx.hub.abilities();
        let target_abilities = target.abilities();
        let case_sensitive = pair_case_sensitive(&hub_abilities, &target_abilities);

        // SPEC §6.19: is each folder the one the snapshot was taken from?
        // A side with no ID remembered is not judged here: its store has
        // none, and the guards of SPEC §6.9 stand alone for it.
        let mut pair = pair;
        if touch && !pair.is_first_run() {
            self.remember_ids(ctx, &mut pair, &target, &hub.top_id, &theirs.top_id)
                .await?;
        }
        let identity_ok = |recorded: &Option<String>, found: &Option<String>| match recorded {
            None => true,
            Some(recorded) => found.as_ref() == Some(recorded),
        };
        let hub_ok = pair.is_first_run() || identity_ok(&pair.hub_marker, &hub.top_id);
        let target_ok = pair.is_first_run() || identity_ok(&pair.target_marker, &theirs.top_id);
        // A folder that is not the one remembered sets the snapshot
        // aside: the run behaves as a first run, which never deletes.
        let first_run = pair.is_first_run() || !hub_ok || !target_ok;

        // SPEC §6.15: an exclusion follows its item by stable ID.
        let mut exclusions = db.exclusions_of_pair(pair.id)?;
        if touch
            && hub_abilities.has(Ability::StableIds)
            && exclusions.iter().any(|x| x.store_id.is_some())
        {
            let by_id: HashMap<&str, &Entry> = hub
                .entries
                .iter()
                .filter_map(|e| e.store_id.as_ref().map(|id| (id.as_str(), e)))
                .collect();
            let mut moved = false;
            for exclusion in &exclusions {
                let Some(id) = exclusion.store_id.as_deref() else {
                    continue;
                };
                if let Some(entry) = by_id.get(id)
                    && entry.path.as_str() != exclusion.path
                {
                    db.move_exclusion(exclusion.id, entry.path.as_str())?;
                    moved = true;
                }
            }
            if moved {
                exclusions = db.exclusions_of_pair(pair.id)?;
            }
        }
        let excluded: Vec<Excluded> = exclusions
            .iter()
            .filter_map(|x| {
                let path = RelPath::new(&x.path).ok()?;
                Some(Excluded {
                    key: key_of(&path, case_sensitive),
                    folder: x.kind == ferry_db::EntryKind::Folder,
                })
            })
            .collect();

        let sync = ctx.sync;
        let with_git = db.carries_git(sync)?;
        let filter = Filter::for_sync(&sync.filter_text, None, with_git, !case_sensitive);

        // SPEC §6.14: the `.syncignore` files the listings show, and the
        // folders the last run knew to be skipped.
        let read = self
            .read_ignore_files(
                [
                    (Side::Hub, &ctx.hub, ctx.hub_location, &hub.entries),
                    (Side::Target, &target, &target_location, &theirs.entries),
                ],
                &excluded,
                case_sensitive,
                &ctx.options.cancel,
            )
            .await;
        let mut ignore_files = match read {
            Ok(IgnoreRead::Files(files)) => files,
            Ok(IgnoreRead::Top(side)) => {
                // The file is about everything: nothing can be planned.
                return Err(PairSetup::Ended(Box::new(PairReport::ended(
                    pair.id,
                    RunResult::Failed,
                    format!("ignore_unreadable:{side}"),
                ))));
            }
            Err((side, error)) => return Err(ended(&pair, side, &error)),
        };
        let remembered = if first_run {
            // SPEC §6.10: a first run remembers nothing.
            Remembered {
                dropped: db.skipped_folders_of_pair(pair.id)?,
                ..Remembered::default()
            }
        } else {
            match self
                .recall_skips(
                    pair.id,
                    [
                        (Side::Hub, &ctx.hub, &hub.entries),
                        (Side::Target, &target, &theirs.entries),
                    ],
                    &mut ignore_files,
                    case_sensitive,
                )
                .await?
            {
                Ok(remembered) => remembered,
                Err((side, error)) => return Err(ended(&pair, side, &error)),
            }
        };
        if touch && !remembered.resumed.is_empty() {
            // Before the snapshot is read: what it still says of a folder
            // that was skipped is not believed.
            db.resume_skipped_folders(pair.id, &remembered.resumed)?;
        }
        // SPEC §6.14: a smaller size limit applies on mobile data.
        let max_size = match (
            sync.max_file_size,
            sync.mobile_max_size
                .filter(|_| ctx.options.environment.on_mobile_data()),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let limits = Limits {
            max_size,
            oldest_modified: sync.oldest_modified,
        };

        let snapshot: Arc<Vec<SnapshotEntry>> = {
            let db = db.clone();
            let id = pair.id;
            let mut rows = tokio::task::spawn_blocking(move || db.load_snapshot(id))
                .await
                .map_err(|error| Error::Task(error.to_string()))??;
            if !remembered.resumed.is_empty() {
                rows.retain(|row| !remembered.has_resumed(&row.path));
            }
            Arc::new(rows)
        };
        let hub_label = self.label(ctx.hub_location)?;
        let target_label = self.label(&target_location)?;

        let job = PlanJob {
            mode: sync.mode,
            rule: sync.conflict_rule,
            first_run,
            needs_preview: sync.needs_preview,
            review_first_run: sync.review_first_run,
            hub_entries: Arc::clone(&hub.entries),
            hub_abilities,
            hub_label,
            hub_free: hub.free,
            hub_ok,
            target_entries: Arc::clone(&theirs.entries),
            target_abilities,
            target_label,
            target_free: theirs.free,
            target_ok,
            snapshot,
            filter,
            ignore_files,
            gone_skips: remembered.gone,
            owed: inner.db.owed_folders(pair.id)?,
            excluded,
            limits,
            guard_percent: sync.guard_percent,
            now: ctx.started,
            utc_offset_minutes: inner.config.utc_offset_minutes,
        };
        let mut compared: HashMap<String, bool> = HashMap::new();
        let ignore_files = job.ignore_files.clone();
        let (job, mut plan) = job.run(compared.clone()).await?;
        if !plan.wants_compare.is_empty() {
            // SPEC §6.1: hashes, to avoid a false conflict and to match
            // files already present on both sides.
            for want in &plan.wants_compare {
                let same = match self.compare(ctx, &target, want).await {
                    Ok(same) => same,
                    Err(error) => return Err(ended(&pair, Side::Target, &error)),
                };
                compared.insert(want.key.clone(), same);
            }
            plan = job.run(compared).await?.1;
        }
        if touch {
            let found: Vec<ferry_db::SkippedFolder> = plan
                .skipped
                .iter()
                .map(|skip| ferry_db::SkippedFolder {
                    side: skip.side,
                    path: skip.path.clone(),
                    gone: skip.gone,
                })
                .collect();
            db.set_skipped_folders(pair.id, &found, &remembered.dropped, inner.clock.now())?;
        }
        let by_feed = hub.made == Made::Feed || theirs.made == Made::Feed;
        Ok((
            Prepared {
                pair,
                target_location,
                target,
                hub_id: hub.top_id.clone(),
                target_id: theirs.top_id,
                ignore_files,
                plan,
            },
            by_feed,
        ))
    }

    /// Decides whether two files that the listings cannot tell apart hold
    /// the same bytes (SPEC §6.1).
    ///
    /// * When one store supplies a hash, the other file is read and hashed
    ///   the same way, up to the limit of 256 MB.
    /// * When neither does and both keep the times they are given, the
    ///   differing times already say the files differ: nothing is read.
    /// * When neither does and a side cannot keep a time, times say
    ///   nothing, so both files are read, up to the same limit.
    ///
    /// Anything that cannot be decided counts as different, which keeps
    /// both.
    async fn compare(
        &self,
        ctx: &RunCtx<'_>,
        target: &Arc<dyn Store>,
        want: &Compare,
    ) -> ferry_store::Result<bool> {
        let limit = self.inner.config.hash_limit;
        let cancel = &ctx.options.cancel;
        let size = want.hub.size.unwrap_or(0);
        if size > limit {
            return Ok(false);
        }
        let usable = |algorithm: HashAlgorithm| {
            matches!(
                algorithm,
                HashAlgorithm::Md5 | HashAlgorithm::Sha1 | HashAlgorithm::Sha256
            )
        };
        if let Some(hash) = want.hub.hash.as_ref().filter(|h| usable(h.algorithm)) {
            let computed = hash_file(target, &want.target.path, hash.algorithm, cancel).await?;
            return Ok(computed.is_some_and(|c| hash_equals(hash, &c)));
        }
        if let Some(hash) = want.target.hash.as_ref().filter(|h| usable(h.algorithm)) {
            let computed = hash_file(&ctx.hub, &want.hub.path, hash.algorithm, cancel).await?;
            return Ok(computed.is_some_and(|c| hash_equals(hash, &c)));
        }
        if want.hub.hash.is_some() || want.target.hash.is_some() {
            // A hash of a kind the engine does not compute.
            return Ok(false);
        }
        let keeps_times = |store: &Arc<dyn Store>| {
            let can = store.abilities();
            can.has(Ability::ModifiedTimes) && can.has(Ability::SetModified)
        };
        if keeps_times(&ctx.hub) && keeps_times(target) {
            return Ok(false);
        }
        let ours = hash_file(&ctx.hub, &want.hub.path, HashAlgorithm::Sha256, cancel).await?;
        let theirs = hash_file(target, &want.target.path, HashAlgorithm::Sha256, cancel).await?;
        Ok(ours.is_some() && ours == theirs)
    }

    /// Removes the temporary files an interrupted run left behind, by the
    /// names its journal kept (SPEC §6.6, §6.13).
    async fn clear_leftovers(
        &self,
        ctx: &RunCtx<'_>,
        pair: &SyncPair,
        target: &Arc<dyn Store>,
    ) -> Result<()> {
        let db = &self.inner.db;
        let names = |side| hidden_names(db, ctx, pair, side);
        names(Side::Hub).clear(&ctx.hub).await?;
        names(Side::Target).clear(target).await?;
        let now = self.inner.clock.now();
        settle_trash(db, pair.id, [&ctx.hub, target], ctx.run, now).await?;
        for item in db.leftover_temp_files(pair.id)? {
            // An item of this very run is in flight, not left over.
            if Some(item.run_id) == ctx.run {
                continue;
            }
            let (Some(temp), Some(side)) = (item.temp_name.as_deref(), item.side) else {
                continue;
            };
            let store = match side {
                Side::Hub => &ctx.hub,
                Side::Target => target,
            };
            let name = split_parent(temp).1;
            let Ok(path) = RelPath::new(temp) else {
                continue;
            };
            if !is_temp_name(name) && item.action == ItemAction::Copy {
                // A transfer written straight under the real name, on a
                // store with neither atomic writes nor a rename, and cut
                // short. A file there that is shorter than the one being
                // sent is what the transfer left. It goes to trash, not
                // to nothing: if it is not what it seems, it is not lost.
                let cleared = match store.try_stat(&path).await {
                    Ok(Some(entry))
                        if entry.kind == EntryKind::File
                            && entry.size.unwrap_or(0) < item.bytes =>
                    {
                        self.set_aside(ctx, pair, side, store, &entry).await
                    }
                    Ok(_) => true,
                    Err(_) => false,
                };
                if cleared {
                    db.clear_item_temp(item.id)?;
                }
                continue;
            }
            if !is_temp_name(name) {
                // Not a temporary file: the destination of a move on a
                // store that cannot rename, cut short between its copy and
                // its delete. Finish it.
                let from = item.from_path.as_deref().and_then(|f| RelPath::new(f).ok());
                // Unless the move had gone through, and a file was synced
                // to the old name since: that one is not what was moved,
                // even where it holds the same bytes, and to delete it would
                // look like a deletion of the user's.
                let case_sensitive = pair_case_sensitive(&ctx.hub.abilities(), &target.abilities());
                let filled_again = match &from {
                    Some(from) => db
                        .snapshot_entry(pair.id, &key_of(from, case_sensitive))?
                        .is_some_and(|row| Some(row.synced_at) >= item.started_at),
                    None => false,
                };
                if filled_again {
                    db.clear_item_temp(item.id)?;
                    continue;
                }
                if let Some(from) = &from
                    && let Ok(partial) = partial_leftovers(store, from, &path).await
                {
                    for entry in &partial {
                        self.set_aside(ctx, pair, side, store, entry).await;
                    }
                }
                let finished = match from {
                    Some(from) => resume_move(
                        store,
                        &from,
                        &path,
                        self.inner.config.hash_limit,
                        &ctx.options.cancel,
                        &names(side),
                    )
                    .await
                    .is_ok(),
                    None => true,
                };
                if finished {
                    db.clear_item_temp(item.id)?;
                }
                continue;
            }
            match store.delete(&path).await {
                Ok(()) => db.clear_item_temp(item.id)?,
                Err(error) if error.is_not_found() => db.clear_item_temp(item.id)?,
                // Still unreachable: the name stays for the next run.
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// Moves a file an interrupted transfer left under a real name into
    /// its side's trash (or deletes it, where the sync keeps no trash).
    async fn set_aside(
        &self,
        ctx: &RunCtx<'_>,
        pair: &SyncPair,
        side: Side,
        store: &Arc<dyn Store>,
        entry: &Entry,
    ) -> bool {
        if !ctx.sync.use_trash {
            return store.delete(&entry.path).await.is_ok();
        }
        let now = self.inner.clock.now();
        let date = date_stamp(ctx.started, self.inner.config.utc_offset_minutes);
        let hidden = hidden_names(&self.inner.db, ctx, pair, side);
        for attempt in 1..=50 {
            let Ok(to) = RelPath::new(trash_path(&date, entry.path.as_str(), attempt)) else {
                return false;
            };
            let record = NewTrashEntry::file(
                side,
                entry.path.as_str(),
                to.as_str(),
                entry.size,
                now,
                ctx.sync.trash_days,
            );
            if self.inner.db.note_to_trash(pair.id, &record).is_err() {
                return false;
            }
            match move_to_trash(store, &entry.path, &to, &ctx.options.cancel, &hidden).await {
                Ok(_) => {
                    let _ = self.inner.db.record_trash(pair.id, &[record], ctx.run, now);
                    return true;
                }
                Err(error)
                    if matches!(
                        error.reason(),
                        Some(Reason::AlreadyExists | Reason::NotAFolder | Reason::IsAFolder)
                    ) =>
                {
                    let db = &self.inner.db;
                    let _ = db.forget_to_trash(pair.id, side, to.as_str());
                }
                Err(_) => return false,
            }
        }
        false
    }

    /// SPEC §6.6: temporary files older than 24 hours are removed at the
    /// start of a run. These are the ones no journal remembers.
    async fn remove_old_temps(&self, store: &Arc<dyn Store>, entries: &[Entry]) {
        let now = self.inner.clock.now();
        let max_age = self.inner.config.temp_max_age_ms;
        for entry in entries {
            if entry.kind != EntryKind::File || !is_temp_name(entry.name()) {
                continue;
            }
            let Some(modified) = entry.modified else {
                continue;
            };
            // The file has the original's date, so that alone would take one
            // that another device is writing at this moment.
            let made = temp_made_at(entry.name()).unwrap_or(i64::MIN);
            if now.saturating_sub(modified.as_millis().max(made)) > max_age {
                let _ = store.delete(&entry.path).await;
            }
        }
    }

    /// SPEC §6.8: trash entries expire, and are purged at the start of a
    /// run.
    async fn purge_expired_trash(
        &self,
        ctx: &RunCtx<'_>,
        pair: &SyncPair,
        target: &Arc<dyn Store>,
    ) -> Result<()> {
        let db = &self.inner.db;
        let now = self.inner.clock.now();
        loop {
            let expired = db.expired_trash(Some(pair.id), now, 200)?;
            if expired.is_empty() {
                return Ok(());
            }
            let mut gone = Vec::new();
            for entry in &expired {
                let store = match entry.side {
                    Side::Hub => &ctx.hub,
                    Side::Target => target,
                };
                if delete_from_trash(store, &entry.trash_path).await.is_ok() {
                    gone.push(entry.id);
                }
            }
            db.forget_trash(&gone)?;
            if gone.len() < expired.len() {
                // Some could not be reached; they wait for the next run.
                return Ok(());
            }
        }
    }

    /// Declares the pair's snapshot trustworthy, remembering the stable ID
    /// of each top folder where its store has one (SPEC §6.10, §6.19).
    /// Nothing is written to either folder.
    pub(crate) async fn establish(&self, ctx: &RunCtx<'_>, prepared: &Prepared) -> Result<()> {
        let now = self.inner.clock.now();
        let hub = self
            .settle_id(ctx.hub_location, &ctx.hub, &prepared.hub_id, now)
            .await?;
        let target = self
            .settle_id(
                &prepared.target_location,
                &prepared.target,
                &prepared.target_id,
                now,
            )
            .await?;
        self.inner.db.establish_snapshot(
            prepared.pair.id,
            hub.as_deref(),
            target.as_deref(),
            now,
        )?;
        Ok(())
    }

    /// The ID to remember for a top folder: the one the listing found, if
    /// the store gives the same one again now. An ID that is not the same
    /// twice in one run is not one to judge a folder by, and then the side
    /// has none.
    async fn settle_id(
        &self,
        location: &Location,
        store: &Arc<dyn Store>,
        found: &Option<String>,
        now: i64,
    ) -> Result<Option<String>> {
        let again = match found {
            Some(_) => read_top_id(store).await.ok().flatten(),
            None => None,
        };
        let id = found.clone().filter(|found| again.as_ref() == Some(found));
        let marker = id.as_ref().map(|value| LocationMarker {
            kind: MarkerKind::StoreId,
            value: value.clone(),
        });
        self.inner
            .db
            .set_location_marker(location.id, marker.as_ref(), now)?;
        Ok(id)
    }

    /// Remembers a top folder's ID for a side of a trusted snapshot that
    /// has none yet: the store began to give IDs after the first run, or
    /// the sync is older than this rule. The snapshot is already trusted
    /// and stays so; from the next run on the folder is judged by the ID.
    async fn remember_ids(
        &self,
        ctx: &RunCtx<'_>,
        pair: &mut SyncPair,
        target: &Arc<dyn Store>,
        hub_id: &Option<String>,
        target_id: &Option<String>,
    ) -> Result<()> {
        let hub_new = pair.hub_marker.is_none() && hub_id.is_some();
        let target_new = pair.target_marker.is_none() && target_id.is_some();
        if !hub_new && !target_new {
            return Ok(());
        }
        let now = self.inner.clock.now();
        let db = &self.inner.db;
        if hub_new {
            pair.hub_marker = self
                .settle_id(ctx.hub_location, &ctx.hub, hub_id, now)
                .await?;
        }
        if target_new {
            let location = db.location(pair.target_location_id)?;
            pair.target_marker = self.settle_id(&location, target, target_id, now).await?;
        }
        db.establish_snapshot(
            pair.id,
            pair.hub_marker.as_deref(),
            pair.target_marker.as_deref(),
            now,
        )?;
        Ok(())
    }
}

/// Reads the stable ID of a side's top folder (SPEC §6.19): `None` where
/// the store keeps no IDs (its abilities, as the probe found them, say),
/// or gives none for this folder.
///
/// A top folder that is not there is `None` too; the listing has already
/// failed on it by then. Any other failure is the run's: a folder is not
/// called a stranger because the network dropped.
pub(crate) async fn read_top_id(store: &Arc<dyn Store>) -> ferry_store::Result<Option<String>> {
    if !store.abilities().has(Ability::StableIds) {
        return Ok(None);
    }
    match store.stat(&RelPath::root()).await {
        Ok(top) => Ok(top
            .store_id
            .map(|id| id.as_str().to_owned())
            .filter(|id| id.chars().any(|c| c != '0' && c != '-' && c != ':'))),
        Err(error) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Everything a plan is a function of, owned, so that planning a large
/// pair can leave the async threads.
struct PlanJob {
    mode: ferry_db::SyncMode,
    rule: ferry_db::ConflictRule,
    first_run: bool,
    needs_preview: bool,
    review_first_run: bool,
    hub_entries: Arc<Vec<Entry>>,
    hub_abilities: ferry_store::Abilities,
    hub_label: String,
    hub_free: Option<u64>,
    hub_ok: bool,
    target_entries: Arc<Vec<Entry>>,
    target_abilities: ferry_store::Abilities,
    target_label: String,
    target_free: Option<u64>,
    target_ok: bool,
    snapshot: Arc<Vec<SnapshotEntry>>,
    filter: Filter,
    ignore_files: Vec<IgnoreFile>,
    gone_skips: Vec<SkippedFolder>,
    owed: Vec<(Side, String)>,
    excluded: Vec<Excluded>,
    limits: Limits,
    guard_percent: u8,
    now: i64,
    utc_offset_minutes: i32,
}

impl PlanJob {
    fn plan(&self, compared: &HashMap<String, bool>) -> Plan {
        plan_pair(&PairInput {
            mode: self.mode,
            rule: self.rule,
            first_run: self.first_run,
            needs_preview: self.needs_preview,
            review_first_run: self.review_first_run,
            hub: SideInput {
                entries: &self.hub_entries,
                abilities: self.hub_abilities,
                label: &self.hub_label,
                free: self.hub_free,
                identity_ok: self.hub_ok,
            },
            target: SideInput {
                entries: &self.target_entries,
                abilities: self.target_abilities,
                label: &self.target_label,
                free: self.target_free,
                identity_ok: self.target_ok,
            },
            snapshot: &self.snapshot,
            filter: &self.filter,
            ignore_files: &self.ignore_files,
            gone_skips: &self.gone_skips,
            owed: &self.owed,
            exclusions: &self.excluded,
            limits: self.limits,
            guard_percent: self.guard_percent,
            compared,
            now: self.now,
            utc_offset_minutes: self.utc_offset_minutes,
        })
    }

    /// Plans. A small pair is planned where it stands; a large one on the
    /// blocking pool, so no async thread is held for long
    /// (SPEC §23: the interface is never blocked by a core call).
    async fn run(self, compared: HashMap<String, bool>) -> Result<(Self, Plan)> {
        let size = self.hub_entries.len() + self.target_entries.len() + self.snapshot.len();
        if size < 4_096 {
            let plan = self.plan(&compared);
            return Ok((self, plan));
        }
        tokio::task::spawn_blocking(move || {
            let plan = self.plan(&compared);
            (self, plan)
        })
        .await
        .map_err(|error| Error::Task(error.to_string()))
    }
}

/// Where the hidden names on one side of a pair are written down.
fn hidden_names<'a>(
    db: &'a ferry_db::Db,
    ctx: &RunCtx<'_>,
    pair: &SyncPair,
    side: Side,
) -> HiddenNames<'a> {
    HiddenNames::of(
        db,
        match side {
            Side::Hub => ctx.hub_location.id,
            Side::Target => pair.target_location_id,
        },
    )
}
