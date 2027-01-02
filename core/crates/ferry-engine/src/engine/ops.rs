//! What the user does to a sync between runs: making and deleting it,
//! settling a conflict, emptying its trash, leaving items out, and browsing
//! a target with placeholders (SPEC §6.7, §6.8, §6.12, §6.15, §6.16, §6.18).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ferry_db::{
    ConflictId, ConflictResolution, ConflictState, EntryKind as RowKind, Exclusion, ExclusionId,
    ItemAction, ItemOutcome, Location, LocationId, NewExclusion, NewRunItem, PageRequest, PairId,
    RunResult, RunTrigger, Side, Sync, SyncId, SyncMode, SyncPair, SyncSpec,
};
use ferry_store::{Ability, CancelToken, Entry, EntryKind, RelPath, Store, StoreExt};

use super::apply::{Applier, PairStores, delete_from_trash, hash_file};
use super::{Engine, RunOptions, prepare};
use crate::error::{Error, Result};
use crate::filter::{Filter, is_internal_name};
use crate::names::{conflict_name, date_stamp, join, split_parent};
use crate::plan::{
    Action, Excluded, Plan, PlanItem, Reason, key_of, pair_case_sensitive, unchanged,
};

/// How two locations lie to each other (SPEC §6.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlap {
    /// Unrelated folders.
    Apart,
    /// The same folder.
    Same,
    /// One is inside the other.
    Nested,
}

/// Compares two locations' folders. Folders on different connections, or
/// of different kinds, are apart.
#[must_use]
pub fn overlap(a: &Location, b: &Location) -> Overlap {
    if a.id == b.id {
        return Overlap::Same;
    }
    if a.kind != b.kind || a.connection_id != b.connection_id || a.vault_id != b.vault_id {
        return Overlap::Apart;
    }
    overlap_of_paths(&a.root_path, &b.root_path)
}

/// Compares two folders of one store by their paths.
#[must_use]
pub fn overlap_of_paths(a: &str, b: &str) -> Overlap {
    let (x, y) = (a.trim_end_matches('/'), b.trim_end_matches('/'));
    if x == y {
        return Overlap::Same;
    }
    let inside = |inner: &str, outer: &str| {
        outer.is_empty()
            || inner
                .strip_prefix(outer)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    if inside(x, y) || inside(y, x) {
        Overlap::Nested
    } else {
        Overlap::Apart
    }
}

/// What the user chose in the Conflicts inbox (SPEC §6.7). The interface
/// words these as keep mine, keep theirs and keep both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    /// The hub's version. The target's goes to trash.
    KeepHub,
    /// The target's version. In a two-way sync the hub's goes to trash; a
    /// mirror or add-only sync never changes the hub, so there the file is
    /// left out of the sync instead and stays as it is.
    KeepTarget,
    /// Both: the target's is renamed beside the hub's.
    KeepBoth,
}

/// Whether an item in a merged listing is really in the target
/// (SPEC §6.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// In the target.
    Here,
    /// In the target, and left out of the sync: kept, not syncing.
    Kept,
    /// Only in the hub, and left out of the sync: Not on This Device.
    Excluded,
    /// Only in the hub; the next run brings it.
    NotYetSynced,
}

/// One row of a target folder as Browse shows it (SPEC §6.16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedEntry {
    /// The entry: the target's own, or the hub's for a placeholder.
    pub entry: Entry,
    /// Whether it is really there.
    pub presence: Presence,
}

impl MergedEntry {
    /// Whether nothing is on disk for this row. Opening it goes to the
    /// hub.
    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        matches!(self.presence, Presence::Excluded | Presence::NotYetSynced)
    }
}

/// Merges one folder's listing on the target with the same folder's on
/// the hub: the entries really there, plus the hub's entries that are
/// excluded or not yet synced, each flagged (SPEC §6.16). Pure. Nothing
/// is ever written for a placeholder.
#[must_use]
pub fn merge_listing(
    target: &[Entry],
    hub: &[Entry],
    excluded: &[Excluded],
    filter: &Filter,
    case_sensitive: bool,
) -> Vec<MergedEntry> {
    let is_excluded = |key: &str| excluded.iter().any(|x| x.covers(key));
    let mut have: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for entry in target {
        if is_internal_name(entry.name()) {
            continue;
        }
        let key = key_of(&entry.path, case_sensitive);
        let presence = if is_excluded(&key) {
            Presence::Kept
        } else {
            Presence::Here
        };
        have.insert(key);
        out.push(MergedEntry {
            entry: entry.clone(),
            presence,
        });
    }
    for entry in hub {
        if is_internal_name(entry.name())
            || !matches!(entry.kind, EntryKind::File | EntryKind::Folder)
        {
            continue;
        }
        let key = key_of(&entry.path, case_sensitive);
        if have.contains(&key) {
            continue;
        }
        let presence = if is_excluded(&key) {
            Presence::Excluded
        } else if filter.excludes(&key, entry.kind == EntryKind::Folder) {
            // A filtered path is not part of the sync at all.
            continue;
        } else {
            Presence::NotYetSynced
        };
        out.push(MergedEntry {
            entry: entry.clone(),
            presence,
        });
    }
    out.sort_by(|a, b| a.entry.path.as_str().cmp(b.entry.path.as_str()));
    out
}

/// What leaving an item out did (SPEC §6.15).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcludeReport {
    /// The exclusions made: one, or one for each chosen pair.
    pub exclusions: Vec<Exclusion>,
    /// Copies removed from targets.
    pub removed: u64,
    /// Bytes that freed.
    pub freed: u64,
    /// Copies that stay because they hold changes not yet synced, or
    /// could not be confirmed against the hub. They are kept, not syncing.
    pub kept: Vec<String>,
}

/// A sync as [`Engine::create_sync`] made it.
#[derive(Clone, Debug)]
pub struct CreatedSync {
    /// The sync.
    pub sync: Sync,
    /// Its pairs, in the order of the targets given.
    pub pairs: Vec<SyncPair>,
    /// Folders of other syncs that are nested with this one's
    /// (SPEC §6.12): allowed, with a warning.
    pub warnings: Vec<(SyncId, LocationId)>,
}

fn find<'a>(entries: &'a [Entry], key: &str, case_sensitive: bool) -> Option<&'a Entry> {
    entries
        .iter()
        .find(|entry| key_of(&entry.path, case_sensitive) == key)
}

impl Engine {
    // ---- making, changing and deleting a sync (SPEC §6.12, §6.18) ----------

    /// Checks a sync's folders before it is saved (SPEC §6.12).
    ///
    /// Returns the warnings: other syncs whose folders are nested with
    /// this one's, which is allowed.
    ///
    /// # Errors
    ///
    /// `overlap` when the hub and a target are the same folder or one is
    /// inside the other: that is refused.
    pub fn check_folders(
        &self,
        hub: LocationId,
        targets: &[LocationId],
        except: Option<SyncId>,
    ) -> Result<Vec<(SyncId, LocationId)>> {
        let db = &self.inner.db;
        let hub = db.location(hub)?;
        let mut own = vec![hub.clone()];
        for target in targets {
            let target = db.location(*target)?;
            if overlap(&hub, &target) != Overlap::Apart {
                return Err(Error::invalid(
                    "overlap",
                    "a sync's hub and target may not be the same folder or one inside the other",
                ));
            }
            own.push(target);
        }
        let mut warnings = Vec::new();
        for other in db.syncs()? {
            if Some(other.id) == except {
                continue;
            }
            let mut theirs = vec![db.location(other.hub_location_id)?];
            for pair in db.pairs(other.id)? {
                theirs.push(db.location(pair.target_location_id)?);
            }
            for location in &theirs {
                if own
                    .iter()
                    .any(|mine| overlap(mine, location) == Overlap::Nested)
                {
                    warnings.push((other.id, location.id));
                }
            }
        }
        Ok(warnings)
    }

    /// Makes a sync, after checking its folders (SPEC §6.12). Its first
    /// run is a first run and shows its plan (SPEC §6.10).
    ///
    /// # Errors
    ///
    /// As [`Engine::check_folders`], and when the database refuses.
    pub fn create_sync(&self, spec: &SyncSpec, targets: &[LocationId]) -> Result<CreatedSync> {
        let warnings = self.check_folders(spec.hub_location_id, targets, None)?;
        let (sync, pairs) = self
            .inner
            .db
            .create_sync(spec, targets, self.inner.clock.now())?;
        Ok(CreatedSync {
            sync,
            pairs,
            warnings,
        })
    }

    /// Reset (SPEC §6.18): discards the snapshots, so the next run is a
    /// first run. No file is touched.
    ///
    /// # Errors
    ///
    /// When the sync does not exist.
    pub fn reset_sync(&self, sync: SyncId) -> Result<()> {
        Ok(self.inner.db.reset_sync(sync, self.inner.clock.now())?)
    }

    /// Deletes a sync: its definition, snapshots and history. **It never
    /// touches files on either side**, except that it empties the sync's
    /// trash first when asked to (SPEC §6.18).
    ///
    /// # Errors
    ///
    /// When the sync does not exist, or its trash was to be emptied and a
    /// side could not be reached. Nothing is deleted then.
    pub async fn delete_sync(&self, sync: SyncId, empty_trash: bool) -> Result<()> {
        if empty_trash {
            self.empty_trash(sync).await?;
        }
        Ok(self.inner.db.delete_sync(sync)?)
    }

    // ---- trash (SPEC §6.8) --------------------------------------------------

    /// Empties a sync's trash on every side. Returns how many files went.
    ///
    /// # Errors
    ///
    /// [`SKIPPING_UNREADABLE`](crate::SKIPPING_UNREADABLE), of kind
    /// `Locked`, when a side is in a vault unlocked to skip what it cannot
    /// read (SPEC §10.4): nothing is removed.
    ///
    /// When a side cannot be reached. What was already removed stays
    /// removed and is no longer listed.
    pub async fn empty_trash(&self, sync: SyncId) -> Result<u64> {
        let db = &self.inner.db;
        let sync = db.sync(sync)?;
        let hub_location = db.location(sync.hub_location_id)?;
        let pairs = db.pairs(sync.id)?;
        let _held = self.hold(&hub_location, &pairs).await;
        let hub = self.inner.stores.open(&hub_location).await?;
        // Refused before anything goes, on any side (SPEC §10.4). A side
        // that cannot be opened fails below, where it always has.
        const EMPTYING: &str = "emptying the trash";
        prepare::refuse_skipping(&hub, Side::Hub, EMPTYING)?;
        for pair in &pairs {
            let target_location = db.location(pair.target_location_id)?;
            if let Ok(target) = self.inner.stores.open(&target_location).await {
                prepare::refuse_skipping(&target, Side::Target, EMPTYING)?;
            }
        }
        let mut removed = 0;
        for pair in &pairs {
            let target_location = db.location(pair.target_location_id)?;
            let target = self.inner.stores.open(&target_location).await?;
            loop {
                let page = db.trash_entries(pair.id, PageRequest::first(500))?;
                if page.items.is_empty() {
                    break;
                }
                let mut gone = Vec::new();
                for entry in &page.items {
                    let store = match entry.side {
                        Side::Hub => &hub,
                        Side::Target => &target,
                    };
                    delete_from_trash(store, &entry.trash_path).await?;
                    gone.push(entry.id);
                }
                removed += gone.len() as u64;
                db.forget_trash(&gone)?;
            }
        }
        Ok(removed)
    }

    // ---- conflicts (SPEC §6.7) ----------------------------------------------

    /// Settles an open conflict the way the user chose in the inbox.
    ///
    /// The files are looked at afresh and changed by the same procedure a
    /// run uses (SPEC §6.6): the losing copy goes to trash, and nothing is
    /// touched that is not as the fresh look found it.
    ///
    /// Returns `true` when the conflict is settled, `false` when the files
    /// changed underneath and it stays open for the next run.
    ///
    /// # Errors
    ///
    /// `conflict_resolved` when it is not open; `conflict_needs_keep_both`
    /// when a folder is involved and the choice was not to keep both;
    /// store and database failures.
    pub async fn resolve_conflict(
        &self,
        conflict: ConflictId,
        choice: ConflictChoice,
    ) -> Result<bool> {
        let inner = &*self.inner;
        let db = &inner.db;
        let conflict = db.conflict(conflict)?;
        if conflict.state != ConflictState::Open {
            return Err(Error::invalid(
                "conflict_resolved",
                "the conflict is already settled",
            ));
        }
        let pair = db.pair(conflict.pair_id)?;
        let sync = db.sync(pair.sync_id)?;
        let hub_location = db.location(sync.hub_location_id)?;
        let target_location = db.location(pair.target_location_id)?;
        let _held = self.hold(&hub_location, std::slice::from_ref(&pair)).await;
        let stores = PairStores {
            hub: inner.stores.open(&hub_location).await?,
            target: inner.stores.open(&target_location).await?,
            hub_location: hub_location.id,
            target_location: target_location.id,
        };
        // A name the vault left out would be taken for a file that is
        // gone, and the choice carried out against it (SPEC §10.4).
        prepare::refuse_skipping(&stores.hub, Side::Hub, "settling a conflict")?;
        prepare::refuse_skipping(&stores.target, Side::Target, "settling a conflict")?;
        let case_sensitive =
            pair_case_sensitive(&stores.hub.abilities(), &stores.target.abilities());
        let root = RelPath::root();
        let hub_entries = stores.hub.walk_all(&root).await?;
        let target_entries = stores.target.walk_all(&root).await?;
        let key = conflict.path.as_str();
        let h = find(&hub_entries, key, case_sensitive).cloned();
        let t = find(&target_entries, key, case_sensitive).cloned();
        let is_file = |e: &Option<Entry>| e.as_ref().is_none_or(|e| e.kind == EntryKind::File);
        let now = inner.clock.now();

        let mut items: Vec<PlanItem> = Vec::new();
        let resolution;
        match choice {
            ConflictChoice::KeepBoth => {
                resolution = ConflictResolution::KeepBoth;
                if let (Some(_), Some(theirs)) = (&h, &t) {
                    let label = self.label(&target_location)?;
                    let (parent, name) = split_parent(theirs.path.as_str());
                    let mut to = None;
                    for ordinal in 1..=99 {
                        let candidate = RelPath::new(join(
                            parent,
                            &conflict_name(
                                name,
                                &label,
                                now,
                                inner.config.utc_offset_minutes,
                                ordinal,
                            ),
                        ))?;
                        let candidate_key = key_of(&candidate, case_sensitive);
                        if find(&hub_entries, &candidate_key, case_sensitive).is_none()
                            && find(&target_entries, &candidate_key, case_sensitive).is_none()
                        {
                            to = Some((candidate_key, candidate));
                            break;
                        }
                    }
                    let Some((copy_key, to)) = to else {
                        return Err(Error::invalid(
                            "no_free_name",
                            "no free name for a conflict copy",
                        ));
                    };
                    items.push(PlanItem {
                        key: copy_key,
                        action: Action::Rename {
                            side: Side::Target,
                            from: theirs.clone(),
                            to,
                            moved: None,
                        },
                        reason: Reason::ConflictCopy,
                    });
                }
            }
            ConflictChoice::KeepHub | ConflictChoice::KeepTarget => {
                if !is_file(&h) || !is_file(&t) {
                    return Err(Error::invalid(
                        "conflict_needs_keep_both",
                        "a conflict between a file and a folder can only be settled by keeping both",
                    ));
                }
                let keep_hub = choice == ConflictChoice::KeepHub;
                resolution = if keep_hub {
                    ConflictResolution::KeepHub
                } else {
                    ConflictResolution::KeepTarget
                };
                if !keep_hub && sync.mode != SyncMode::TwoWay {
                    // P5: a mirror or add-only sync never changes the hub.
                    // The target's file stays as it is, left out of the
                    // sync (SPEC §6.15: kept, not syncing).
                    db.add_exclusion(
                        &NewExclusion {
                            sync_id: sync.id,
                            pair_id: Some(pair.id),
                            path: conflict.path.clone(),
                            kind: RowKind::File,
                            store_id: None,
                            kept_copies: true,
                        },
                        now,
                    )?;
                    db.resolve_conflict(conflict.id, resolution, now)?;
                    return Ok(true);
                }
                let (winner, loser, to) = if keep_hub {
                    (&h, &t, Side::Target)
                } else {
                    (&t, &h, Side::Hub)
                };
                match (winner, loser) {
                    (Some(winner), loser) => items.push(PlanItem {
                        key: key.to_owned(),
                        action: Action::Copy {
                            to,
                            source: winner.clone(),
                            dest: loser
                                .as_ref()
                                .map_or_else(|| winner.path.clone(), |l| l.path.clone()),
                            replaces: loser.clone(),
                        },
                        reason: if keep_hub {
                            Reason::RuleHubWins
                        } else {
                            Reason::RuleTargetWins
                        },
                    }),
                    // The kept side has nothing there: the other's copy
                    // goes to trash.
                    (None, Some(loser)) => items.push(PlanItem {
                        key: key.to_owned(),
                        action: Action::Trash {
                            side: to,
                            entry: loser.clone(),
                        },
                        reason: if keep_hub {
                            Reason::RuleHubWins
                        } else {
                            Reason::RuleTargetWins
                        },
                    }),
                    (None, None) => {}
                }
            }
        }
        if items.is_empty() {
            let gone = h.is_none() && t.is_none();
            db.resolve_conflict(
                conflict.id,
                if gone {
                    ConflictResolution::Gone
                } else {
                    resolution
                },
                now,
            )?;
            return Ok(true);
        }

        let run = db.start_run(sync.id, RunTrigger::Manual, now)?;
        let plan = Plan {
            items,
            ..Plan::default()
        };
        let ids = self.journal(run.id, pair.id, &plan).await?;
        let cancel = CancelToken::new();
        let mut applier = Applier::new(
            inner,
            &stores,
            run.id,
            pair.id,
            &cancel,
            1,
            sync.use_trash,
            sync.trash_days,
            date_stamp(now, inner.config.utc_offset_minutes),
            now,
        );
        applier.resolving = Some((conflict.id, resolution));
        let applied = applier.apply(&plan, &ids).await;
        let settled = applied.done > 0 && applied.failed == 0;
        let result = if settled {
            RunResult::Done
        } else {
            RunResult::DoneWithIssues
        };
        db.finish_run(
            run.id,
            result,
            Some("conflict_resolved"),
            None,
            inner.clock.now(),
        )?;
        Ok(settled)
    }

    // ---- exclusions (SPEC §6.15) --------------------------------------------

    /// Leaves an item out of a sync: one target's, or every target's when
    /// `pair` is `None`.
    ///
    /// With `remove_copies`, each copy already on a target is first
    /// confirmed to match the hub, by the snapshot and by a fresh look at
    /// both files, and then deleted outright, not moved to trash. **This
    /// is the one place the engine deletes without trash.** A copy that
    /// cannot be confirmed is kept and reported. Nothing ever happens on
    /// the hub.
    ///
    /// # Errors
    ///
    /// When the sync or pair does not exist, or a store or the database
    /// fails. The exclusion is recorded before any copy is removed, so an
    /// interruption leaves copies in place, never a path that would be
    /// copied again.
    pub async fn exclude(
        &self,
        sync: SyncId,
        pair: Option<PairId>,
        path: &str,
        folder: bool,
        remove_copies: bool,
    ) -> Result<ExcludeReport> {
        let inner = &*self.inner;
        let db = &inner.db;
        let sync = db.sync(sync)?;
        let hub_location = db.location(sync.hub_location_id)?;
        let all_pairs = db.pairs(sync.id)?;
        let chosen: Vec<SyncPair> = all_pairs
            .iter()
            .filter(|p| pair.is_none_or(|id| p.id == id))
            .cloned()
            .collect();
        if chosen.is_empty() {
            return Err(Error::invalid(
                "no_pair",
                "the pair does not belong to the sync",
            ));
        }
        let hub_path = RelPath::new(path)?;
        let _held = self.hold(&hub_location, &chosen).await;
        let hub = inner.stores.open(&hub_location).await;
        if remove_copies {
            // Refused before the exclusion is recorded: these deletions
            // have no trash behind them (SPEC §10.4). Without removal
            // nothing is deleted, and the exclusion is only a row.
            const REMOVING: &str = "removing the copies of what is excluded";
            if let Ok(hub) = &hub {
                prepare::refuse_skipping(hub, Side::Hub, REMOVING)?;
            }
            for pair in &chosen {
                let target_location = db.location(pair.target_location_id)?;
                if let Ok(target) = inner.stores.open(&target_location).await {
                    prepare::refuse_skipping(&target, Side::Target, REMOVING)?;
                }
            }
        }
        let store_id = match &hub {
            Ok(hub) => hub
                .try_stat(&hub_path)
                .await
                .ok()
                .flatten()
                .and_then(|entry| entry.store_id)
                .map(|id| id.as_str().to_owned()),
            Err(_) => None,
        };
        let now = inner.clock.now();
        let mut report = ExcludeReport {
            exclusions: Vec::new(),
            removed: 0,
            freed: 0,
            kept: Vec::new(),
        };

        // What must be confirmed, read before the rows are dropped
        // (docs/handoff/db.md, decision 7).
        let mut rows_by_pair = HashMap::new();
        if remove_copies {
            for pair in &chosen {
                let mut rows = db.snapshot_subtree(pair.id, path)?;
                if let Some(row) = db.snapshot_entry(pair.id, path)? {
                    rows.push(row);
                }
                rows_by_pair.insert(pair.id, rows);
            }
        }
        let kind = if folder {
            RowKind::Folder
        } else {
            RowKind::File
        };
        let new = |pair_id: Option<PairId>| NewExclusion {
            sync_id: sync.id,
            pair_id,
            path: path.to_owned(),
            kind,
            store_id: store_id.clone(),
            kept_copies: !remove_copies,
        };
        match pair {
            Some(id) => report
                .exclusions
                .push(db.add_exclusion(&new(Some(id)), now)?),
            None => report.exclusions.push(db.add_exclusion(&new(None), now)?),
        }
        if !remove_copies {
            return Ok(report);
        }

        let hub = hub?;
        let cancel = CancelToken::new();
        let run = db.start_run(sync.id, RunTrigger::Manual, now)?;
        for pair in &chosen {
            let rows = rows_by_pair.remove(&pair.id).unwrap_or_default();
            let target_location = db.location(pair.target_location_id)?;
            let target = inner.stores.open(&target_location).await?;
            let case_sensitive = pair_case_sensitive(&hub.abilities(), &target.abilities());
            let below = |store: &Arc<dyn Store>| {
                let store = Arc::clone(store);
                let at = hub_path.clone();
                async move {
                    match store.try_stat(&at).await? {
                        None => Ok::<Vec<Entry>, ferry_store::Error>(Vec::new()),
                        Some(entry) if entry.kind == EntryKind::Folder => store.walk_all(&at).await,
                        Some(entry) => Ok(vec![entry]),
                    }
                }
            };
            let hub_entries = below(&hub).await?;
            let target_entries = below(&target).await?;
            for row in rows.iter().filter(|r| r.kind == RowKind::File) {
                let ours = find(&hub_entries, &row.path, case_sensitive);
                let theirs = find(&target_entries, &row.path, case_sensitive);
                let Some(theirs) = theirs else { continue };
                // Confirmed by the snapshot and a fresh check of the hub.
                let confirmed = ours.is_some_and(|o| unchanged(o, &row.hub, row.hash.as_ref()))
                    && unchanged(theirs, &row.target, row.hash.as_ref());
                // This deletion has no trash behind it, so where the hub
                // supplies a hash the target's bytes are checked against
                // it: hashes compared where both have one, the target's
                // copy read and hashed where only the hub has. The
                // snapshot alone can be wrong about two files that were
                // matched by size and time on a first run (SPEC §6.10).
                let verified = match (confirmed, ours.and_then(|o| o.hash.as_ref())) {
                    (false, _) => false,
                    (true, None) => true,
                    (true, Some(hub_hash)) => match &theirs.hash {
                        Some(own) if own.algorithm == hub_hash.algorithm => {
                            own.digest == hub_hash.digest
                        }
                        _ if theirs.size.unwrap_or(0) > inner.config.hash_limit => true,
                        _ => {
                            match hash_file(&target, &theirs.path, hub_hash.algorithm, &cancel)
                                .await
                            {
                                Ok(Some(digest)) => digest.as_slice() == hub_hash.digest.as_ref(),
                                // A hash of a kind the engine does not
                                // compute: the details are all there is.
                                Ok(None) => true,
                                Err(_) => false,
                            }
                        }
                    },
                };
                if !verified {
                    report.kept.push(theirs.path.as_str().to_owned());
                    continue;
                }
                let mut item = NewRunItem::new(
                    pair.id,
                    row.path.clone(),
                    ItemAction::Delete,
                    Some(Side::Target),
                );
                item.detail = Some(Reason::ExclusionRemoved.code().to_owned());
                let ids = db.plan_items(run.id, &[item])?;
                db.begin_item(ids[0], None, inner.clock.now())?;
                match target.delete(&theirs.path).await {
                    Ok(()) => {
                        db.complete_item(ids[0], &ItemOutcome::unchanged(), inner.clock.now())?;
                        report.removed += 1;
                        report.freed += theirs.size.unwrap_or(0);
                    }
                    Err(error) => {
                        db.fail_item(ids[0], error.code(), inner.clock.now())?;
                        report.kept.push(theirs.path.as_str().to_owned());
                    }
                }
            }
            // The folders that emptied, deepest first. One that still
            // holds anything stays.
            if target.abilities().has(Ability::Write) {
                let mut folders: Vec<&RelPath> = target_entries
                    .iter()
                    .filter(|e| e.kind == EntryKind::Folder)
                    .map(|e| &e.path)
                    .collect();
                if folder {
                    folders.push(&hub_path);
                }
                delete_emptied(&target, folders).await;
            }
        }
        if !report.kept.is_empty() {
            for exclusion in &report.exclusions {
                db.set_exclusion_kept_copies(exclusion.id, true)?;
            }
        }
        db.finish_run(
            run.id,
            RunResult::Done,
            Some("exclusion"),
            None,
            inner.clock.now(),
        )?;
        Ok(report)
    }

    /// Includes an item again. The next run treats it as on a first run:
    /// what is already there is matched, the rest is copied, nothing is
    /// deleted (SPEC §6.15).
    ///
    /// # Errors
    ///
    /// When there is no such exclusion.
    pub fn include(&self, exclusion: ExclusionId) -> Result<()> {
        Ok(self.inner.db.remove_exclusion(exclusion)?)
    }

    // ---- placeholders (SPEC §6.16) ------------------------------------------

    /// One folder of a sync's target as Browse shows it: the entries
    /// really there, plus the hub's entries that are excluded or not yet
    /// synced, each flagged.
    ///
    /// When the hub cannot be reached the listing holds only what is
    /// really there, and the second value is `false`. Drawing placeholders
    /// from the listing cache while offline is the browser's work, in
    /// phase 2.
    ///
    /// # Errors
    ///
    /// When the pair does not exist or the target cannot be listed.
    pub async fn merged_listing(
        &self,
        pair: PairId,
        dir: &RelPath,
    ) -> Result<(Vec<MergedEntry>, bool)> {
        let inner = &*self.inner;
        let db = &inner.db;
        let pair = db.pair(pair)?;
        let sync = db.sync(pair.sync_id)?;
        let target = inner
            .stores
            .open(&db.location(pair.target_location_id)?)
            .await?;
        let here = match target.list_all(dir).await {
            Ok(entries) => entries,
            Err(error) if error.is_not_found() => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let hub = inner.stores.open(&db.location(sync.hub_location_id)?).await;
        let (there, reachable, hub_case) = match &hub {
            Ok(hub) => match hub.list_all(dir).await {
                Ok(entries) => (entries, true, hub.abilities().has(Ability::CaseSensitive)),
                Err(error) if error.is_not_found() => (Vec::new(), true, true),
                Err(_) => (Vec::new(), false, true),
            },
            Err(_) => (Vec::new(), false, true),
        };
        let case_sensitive = hub_case && target.abilities().has(Ability::CaseSensitive);
        let excluded: Vec<Excluded> = db
            .exclusions_of_pair(pair.id)?
            .iter()
            .filter_map(|x| {
                let path = RelPath::new(&x.path).ok()?;
                Some(Excluded {
                    key: key_of(&path, case_sensitive),
                    folder: x.kind == RowKind::Folder,
                })
            })
            .collect();
        let mut excluded = excluded;
        // SPEC §6.15: and what a `.syncignore` skips, as last known.
        for skip in db.skipped_folders_of_pair(pair.id)? {
            if let Ok(path) = RelPath::new(&skip.path) {
                excluded.push(Excluded {
                    key: key_of(&path, case_sensitive),
                    folder: true,
                });
            }
        }
        let with_git = db.carries_git(&sync)?;
        let filter = Filter::for_sync(&sync.filter_text, None, with_git, !case_sensitive);
        Ok((
            merge_listing(&here, &there, &excluded, &filter, case_sensitive),
            reachable,
        ))
    }
}

// `RunOptions` is part of this module's vocabulary for callers that build
// on it; named here so the import is used on every feature set.
const _: fn() -> RunOptions = RunOptions::manual;

/// Deletes the folders of these that are empty, deepest first. Each is
/// looked at first: where a file has one of the names, it is not a copy
/// of anything and stays.
pub(super) async fn delete_emptied(store: &Arc<dyn Store>, mut folders: Vec<&RelPath>) {
    folders.sort_by_key(|path| std::cmp::Reverse(path.depth()));
    for folder in folders {
        if matches!(store.try_stat(folder).await, Ok(Some(entry)) if entry.kind == EntryKind::Folder)
        {
            let _ = store.delete(folder).await;
        }
    }
}
