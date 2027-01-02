//! Syncs and their pairs: `sync`, `sync_pair`.
//!
//! The rules of SPEC §6.18 about what a change to a sync does to its
//! snapshots are kept here, inside the same transaction as the change, so
//! no caller can change a folder and forget to discard the snapshot.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::runs::{Run, RunResult};
use crate::types::{
    AsJson, Cols, LocationId, PairId, RunId, SyncId, UnixMillis, opt_int, text_enum,
};

text_enum!(
    /// What a sync does (SPEC §5.1).
    SyncMode {
        /// The target becomes a copy of the hub. Nothing flows back.
        Mirror => "mirror",
        /// Changes on either side reach the other.
        TwoWay => "two_way",
        /// New and changed files go from hub to target. Nothing is deleted.
        AddOnly => "add_only",
    }
);

text_enum!(
    /// What a sync does with a conflict (SPEC §6.7).
    ConflictRule {
        /// Keep both copies; the default (D-15).
        KeepBoth => "keep_both",
        /// The copy modified last wins.
        NewestWins => "newest_wins",
        /// The hub's copy wins.
        HubWins => "hub_wins",
        /// The target's copy wins.
        TargetWins => "target_wins",
    }
);

/// The part of a sync that is chosen when it is made or edited.
///
/// The defaults of [`SyncSpec::new`] are the built-in ones of SPEC §18; the
/// layer above overrides them from the user's Sync defaults settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSpec {
    /// The name shown in the interface.
    pub name: String,
    /// The hub: the source, or the centre of the star.
    pub hub_location_id: LocationId,
    /// What the sync does.
    pub mode: SyncMode,
    /// What it does with a conflict.
    pub conflict_rule: ConflictRule,
    /// Its triggers (SPEC §5.3), in the engine's own form. Stored whole.
    pub triggers: serde_json::Value,
    /// Its conditions (SPEC §5.4), in the engine's own form. `None`: the
    /// global default in Settings.
    pub conditions: Option<serde_json::Value>,
    /// Its own filter patterns, in `.gitignore` syntax (SPEC §6.14).
    pub filter_text: String,
    /// Sync `.git/` folders too. Off unless the sync opts in (SPEC §6.14).
    pub include_git: bool,
    /// Skip files larger than this many bytes.
    pub max_file_size: Option<u64>,
    /// Skip files modified before this time.
    pub oldest_modified: Option<UnixMillis>,
    /// A smaller size limit that applies on mobile data.
    pub mobile_max_size: Option<u64>,
    /// The mass-change guard: stop when a run would delete or overwrite
    /// more than this percentage of a side (SPEC §6.9).
    pub guard_percent: u8,
    /// How long trash is kept, in days (SPEC §6.8).
    pub trash_days: u32,
    /// Whether removed and overwritten files go to trash. Can be switched
    /// off for S3 buckets that keep versions (SPEC §6.8).
    pub use_trash: bool,
    /// Whether its triggers fire. A disabled sync still runs by hand.
    pub enabled: bool,
    /// Review the first run before it applies (SPEC §6.10). Off unless
    /// the sync opts in: a first run then asks only when it would raise
    /// a conflict or merge two folders that share nothing.
    #[serde(default)]
    pub review_first_run: bool,
}

impl SyncSpec {
    /// A sync with the built-in defaults: keep both, manual and on-open
    /// triggers, the global conditions, a 25% guard and 30 days of trash.
    #[must_use]
    pub fn new(name: impl Into<String>, hub: LocationId, mode: SyncMode) -> Self {
        Self {
            name: name.into(),
            hub_location_id: hub,
            mode,
            conflict_rule: ConflictRule::KeepBoth,
            triggers: serde_json::json!(["manual", "on_open"]),
            conditions: None,
            filter_text: String::new(),
            include_git: false,
            max_file_size: None,
            oldest_modified: None,
            mobile_max_size: None,
            guard_percent: 25,
            trash_days: 30,
            use_trash: true,
            enabled: true,
            review_first_run: false,
        }
    }
}

/// A sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sync {
    /// The row.
    pub id: SyncId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: SyncSpec,
    /// The next run must show its plan before applying it: the mode or
    /// the targets of a sync that has run changed, or it was reset
    /// (SPEC §6.18). A new sync is not flagged: its first run asks only
    /// when it is risky (SPEC §6.10). Cleared by
    /// [`Db::set_sync_needs_preview`] once a plan has been approved.
    pub needs_preview: bool,
    /// Its place in the list.
    pub position: i64,
    /// When it was made.
    pub created_at: UnixMillis,
    /// When its definition last changed.
    pub updated_at: UnixMillis,
}

impl std::ops::Deref for Sync {
    type Target = SyncSpec;
    fn deref(&self) -> &SyncSpec {
        &self.spec
    }
}

const SYNC_COLS: &str = "id, name, hub_location_id, mode, conflict_rule, triggers, conditions, filter_text, \
     include_git, max_file_size, oldest_modified, mobile_max_size, guard_percent, trash_days, use_trash, enabled, \
     review_first_run, needs_preview, position, created_at, updated_at";

fn sync_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Sync> {
    let mut c = Cols::new(row);
    Ok(Sync {
        id: c.get()?,
        spec: SyncSpec {
            name: c.get()?,
            hub_location_id: c.get()?,
            mode: c.get()?,
            conflict_rule: c.get()?,
            triggers: c.json()?,
            conditions: c.opt_json()?,
            filter_text: c.get()?,
            include_git: c.get()?,
            max_file_size: c.get()?,
            oldest_modified: c.get()?,
            mobile_max_size: c.get()?,
            guard_percent: c.get()?,
            trash_days: c.get()?,
            use_trash: c.get()?,
            enabled: c.get()?,
            review_first_run: c.get()?,
        },
        needs_preview: c.get()?,
        position: c.get()?,
        created_at: c.get()?,
        updated_at: c.get()?,
    })
}

pub(crate) fn get_sync(c: &Sqlite, id: SyncId) -> Result<Sync> {
    c.prepare_cached(&format!("SELECT {SYNC_COLS} FROM sync WHERE id = ?1"))?
        .query_row([id], sync_row)
        .optional()?
        .ok_or_else(|| Error::not_found("sync", id))
}

/// The hub and one target of a sync. Each pair has its own snapshot
/// (SPEC §5.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPair {
    /// The row.
    pub id: PairId,
    /// The sync it belongs to.
    pub sync_id: SyncId,
    /// The target.
    pub target_location_id: LocationId,
    /// Its place among the sync's targets. Pairs run in this order
    /// (SPEC §6.11).
    pub position: i64,
    /// Whether runs include it.
    pub enabled: bool,
    /// Since when the pair has had a trustworthy snapshot. **`None` means
    /// the next run is a first run** (SPEC §6.10): nothing is deleted, in
    /// any mode. An empty snapshot is not the same thing: two empty folders
    /// that have been synced have a snapshot with no rows.
    pub snapshot_since: Option<UnixMillis>,
    /// The hub's identity marker when the snapshot was taken (SPEC §6.19).
    pub hub_marker: Option<String>,
    /// The target's identity marker when the snapshot was taken.
    pub target_marker: Option<String>,
    /// The last run that included this pair.
    pub last_run_id: Option<RunId>,
    /// When that run dealt with this pair.
    pub last_run_at: Option<UnixMillis>,
    /// How it went for this pair alone: one target can be waiting while
    /// the others are done (SPEC §6.11).
    pub last_result: Option<RunResult>,
    /// The error code or the unmet condition behind the result.
    pub last_detail: Option<String>,
    /// When this pair last finished as done.
    pub last_success_at: Option<UnixMillis>,
    /// When the target was added.
    pub created_at: UnixMillis,
}

impl SyncPair {
    /// True when the pair has no trustworthy snapshot, so the next run is
    /// a first run (SPEC §6.10).
    #[must_use]
    pub fn is_first_run(&self) -> bool {
        self.snapshot_since.is_none()
    }
}

const PAIR_COLS: &str = "id, sync_id, target_location_id, position, enabled, snapshot_since, hub_marker, \
     target_marker, last_run_id, last_run_at, last_result, last_detail, last_success_at, created_at";

fn pair_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncPair> {
    let mut c = Cols::new(row);
    Ok(SyncPair {
        id: c.get()?,
        sync_id: c.get()?,
        target_location_id: c.get()?,
        position: c.get()?,
        enabled: c.get()?,
        snapshot_since: c.get()?,
        hub_marker: c.get()?,
        target_marker: c.get()?,
        last_run_id: c.get()?,
        last_run_at: c.get()?,
        last_result: c.get()?,
        last_detail: c.get()?,
        last_success_at: c.get()?,
        created_at: c.get()?,
    })
}

pub(crate) fn get_pair(c: &Sqlite, id: PairId) -> Result<SyncPair> {
    c.prepare_cached(&format!("SELECT {PAIR_COLS} FROM sync_pair WHERE id = ?1"))?
        .query_row([id], pair_row)
        .optional()?
        .ok_or_else(|| Error::not_found("sync_pair", id))
}

fn pairs_of(c: &Sqlite, sync: SyncId) -> Result<Vec<SyncPair>> {
    let rows = c
        .prepare_cached(&format!(
            "SELECT {PAIR_COLS} FROM sync_pair WHERE sync_id = ?1 ORDER BY position, id"
        ))?
        .query_map([sync], pair_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Discards a pair's snapshot (SPEC §6.18): the rows, the time it was
/// established and the markers it was taken against. The next run of the
/// pair is a first run.
pub(crate) fn discard_snapshot(c: &Sqlite, pair: PairId) -> Result<()> {
    c.prepare_cached("DELETE FROM snapshot_entry WHERE pair_id = ?1")?
        .execute([pair])?;
    c.prepare_cached(
        "UPDATE sync_pair SET snapshot_since = NULL, hub_marker = NULL, target_marker = NULL WHERE id = ?1",
    )?
    .execute([pair])?;
    Ok(())
}

fn insert_pair(
    c: &Sqlite,
    sync: SyncId,
    hub: LocationId,
    target: LocationId,
    now: UnixMillis,
) -> Result<PairId> {
    if hub == target {
        // SPEC §6.12. Nested folders across two locations are the engine's
        // to refuse: only it can resolve paths.
        return Err(Error::Invalid(
            "a sync's hub and target are the same location",
        ));
    }
    c.prepare_cached(
        "INSERT INTO sync_pair (sync_id, target_location_id, position, created_at) \
         VALUES (?1, ?2, (SELECT ifnull(max(position), -1) + 1 FROM sync_pair WHERE sync_id = ?1), ?3)",
    )?
    .execute(params![sync, target, now])
    .map_err(|e| Error::from(e).on("sync_pair"))?;
    Ok(PairId(c.last_insert_rowid()))
}

/// One row of the Syncs screen: a sync with everything its row shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOverview {
    /// The sync.
    pub sync: Sync,
    /// Its pairs, in order.
    pub pairs: Vec<SyncPair>,
    /// Its newest run, open or ended.
    pub last_run: Option<Run>,
    /// Conflicts waiting in the inbox.
    pub open_conflicts: u64,
    /// Files it cannot handle (SPEC §6.5).
    pub issues: u64,
}

/// Syncs.
impl Db {
    /// Makes a sync and its pairs, one per target, in one transaction. The
    /// new sync has no snapshot, so its first run is a first run
    /// (SPEC §6.10). It is not flagged to show its plan: whether a first
    /// run asks is the engine's to decide from what the run would do.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when a target is the hub or there is no target;
    /// [`Error::Duplicate`] when a target is listed twice; [`Error::InUse`]
    /// when a location does not exist.
    pub fn create_sync(
        &self,
        spec: &SyncSpec,
        targets: &[LocationId],
        now: UnixMillis,
    ) -> Result<(Sync, Vec<SyncPair>)> {
        if targets.is_empty() {
            return Err(Error::Invalid("a sync needs at least one target"));
        }
        self.write(|tx| {
            tx.execute(
                "INSERT INTO sync (name, hub_location_id, mode, conflict_rule, triggers, conditions, filter_text, \
                 include_git, max_file_size, oldest_modified, mobile_max_size, guard_percent, trash_days, use_trash, \
                 enabled, review_first_run, needs_preview, position, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?17, 0, \
                 (SELECT ifnull(max(position), -1) + 1 FROM sync), ?16, ?16)",
                params![
                    spec.name,
                    spec.hub_location_id,
                    spec.mode,
                    spec.conflict_rule,
                    AsJson(&spec.triggers),
                    spec.conditions.as_ref().map(AsJson),
                    spec.filter_text,
                    spec.include_git,
                    opt_int(spec.max_file_size)?,
                    spec.oldest_modified,
                    opt_int(spec.mobile_max_size)?,
                    spec.guard_percent,
                    spec.trash_days,
                    spec.use_trash,
                    spec.enabled,
                    now,
                    spec.review_first_run
                ],
            )
            .map_err(|e| Error::from(e).on("sync"))?;
            let id = SyncId(tx.last_insert_rowid());
            for target in targets {
                insert_pair(tx, id, spec.hub_location_id, *target, now)?;
            }
            Ok((get_sync(tx, id)?, pairs_of(tx, id)?))
        })
    }

    /// One sync.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn sync(&self, id: SyncId) -> Result<Sync> {
        self.read(|c| get_sync(c, id))
    }

    /// Every sync, in list order.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn syncs(&self) -> Result<Vec<Sync>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {SYNC_COLS} FROM sync ORDER BY position, id"
                ))?
                .query_map([], sync_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Every sync with its pairs, newest run and counts, in list order:
    /// the Syncs screen in one call, read at one moment.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn sync_overviews(&self) -> Result<Vec<SyncOverview>> {
        self.read(|c| {
            let syncs: Vec<Sync> = c
                .prepare_cached(&format!(
                    "SELECT {SYNC_COLS} FROM sync ORDER BY position, id"
                ))?
                .query_map([], sync_row)?
                .collect::<rusqlite::Result<_>>()?;
            let mut out = Vec::with_capacity(syncs.len());
            for sync in syncs {
                let id = sync.id;
                out.push(SyncOverview {
                    pairs: pairs_of(c, id)?,
                    last_run: crate::runs::newest_run(c, id)?,
                    open_conflicts: c
                        .prepare_cached(
                            "SELECT count(*) FROM conflict WHERE state = 'open' \
                             AND pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1)",
                        )?
                        .query_row([id], |r| r.get(0))?,
                    issues: c
                        .prepare_cached(
                            "SELECT count(*) FROM sync_issue \
                             WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1)",
                        )?
                        .query_row([id], |r| r.get(0))?,
                    sync,
                });
            }
            Ok(out)
        })
    }

    /// Replaces a sync's definition, applying SPEC §6.18 in the same
    /// transaction:
    ///
    /// * a changed **hub** discards every pair's snapshot, so the next run
    ///   is a first run;
    /// * a changed **mode** keeps the snapshots and makes the next run show
    ///   its plan.
    ///
    /// Either flags the sync to show its plan only if it has run: a sync
    /// with no trusted snapshot on any pair has nothing a change could be
    /// measured against, and is still new (SPEC §6.20, 26).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID; [`Error::Invalid`]
    /// if the new hub is one of its targets.
    pub fn update_sync(&self, id: SyncId, spec: &SyncSpec, now: UnixMillis) -> Result<Sync> {
        self.write(|tx| {
            let before = get_sync(tx, id)?;
            let pairs = pairs_of(tx, id)?;
            let hub_changed = before.hub_location_id != spec.hub_location_id;
            if pairs.iter().any(|p| p.target_location_id == spec.hub_location_id) {
                return Err(Error::Invalid("a sync's hub and target are the same location"));
            }
            let preview = before.needs_preview
                || ((hub_changed || before.mode != spec.mode) && has_run(&pairs));
            tx.execute(
                "UPDATE sync SET name = ?2, hub_location_id = ?3, mode = ?4, conflict_rule = ?5, triggers = ?6, \
                 conditions = ?7, filter_text = ?8, include_git = ?9, max_file_size = ?10, oldest_modified = ?11, \
                 mobile_max_size = ?12, guard_percent = ?13, trash_days = ?14, use_trash = ?15, enabled = ?16, \
                 needs_preview = ?17, updated_at = ?18, review_first_run = ?19 WHERE id = ?1",
                params![
                    id,
                    spec.name,
                    spec.hub_location_id,
                    spec.mode,
                    spec.conflict_rule,
                    AsJson(&spec.triggers),
                    spec.conditions.as_ref().map(AsJson),
                    spec.filter_text,
                    spec.include_git,
                    opt_int(spec.max_file_size)?,
                    spec.oldest_modified,
                    opt_int(spec.mobile_max_size)?,
                    spec.guard_percent,
                    spec.trash_days,
                    spec.use_trash,
                    spec.enabled,
                    preview,
                    now,
                    spec.review_first_run
                ],
            )
            .map_err(|e| Error::from(e).on("sync"))?;
            if hub_changed {
                for pair in &pairs {
                    discard_snapshot(tx, pair.id)?;
                }
            }
            get_sync(tx, id)
        })
    }

    /// Switches a sync's triggers on or off.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_sync_enabled(&self, id: SyncId, enabled: bool, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE sync SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, enabled, now],
            )?;
            changed_one(n, "sync", id)
        })
    }

    /// Sets or clears the flag that makes the next run show its plan. The
    /// engine clears it when a previewed plan is approved.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_sync_needs_preview(&self, id: SyncId, needs_preview: bool) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE sync SET needs_preview = ?2 WHERE id = ?1",
                params![id, needs_preview],
            )?;
            changed_one(n, "sync", id)
        })
    }

    /// Puts the syncs in the given order. Syncs not named keep their
    /// relative order after the named ones.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reorder_syncs(&self, order: &[SyncId]) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE sync SET position = position + ?1",
                [i64::try_from(order.len()).unwrap_or(i64::MAX)],
            )?;
            for (i, id) in order.iter().enumerate() {
                tx.prepare_cached("UPDATE sync SET position = ?2 WHERE id = ?1")?
                    .execute(params![id, i64::try_from(i).unwrap_or(i64::MAX)])?;
            }
            Ok(())
        })
    }

    /// Deletes a sync: its definition, pairs, snapshots, runs, conflicts,
    /// trash records, exclusions and issues, in one transaction.
    /// **It never touches files on either side** (SPEC §6.18). Emptying the
    /// sync's trash folders, if the user asked for that, is the engine's
    /// job and must happen first, while the trash records still exist.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn delete_sync(&self, id: SyncId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute("DELETE FROM sync WHERE id = ?1", [id])?;
            changed_one(n, "sync", id)
        })
    }

    /// Reset (SPEC §6.18): discards the snapshot of every pair, so the next
    /// run is a first run, and makes it show its plan. History, conflicts,
    /// trash and exclusions are kept.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn reset_sync(&self, id: SyncId, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE sync SET needs_preview = 1, updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            changed_one(n, "sync", id)?;
            for pair in pairs_of(tx, id)? {
                discard_snapshot(tx, pair.id)?;
            }
            Ok(())
        })
    }
}

/// Whether any of a sync's pairs has a trusted snapshot. A change to a
/// sync's mode, hub or targets makes the next run show its plan only then
/// (SPEC §6.18, and §6.20, 26): a sync that has never finished a run is
/// still new, and its first run asks for the reasons of SPEC §6.10 alone.
fn has_run(pairs: &[SyncPair]) -> bool {
    pairs.iter().any(|pair| !pair.is_first_run())
}

/// Notes that a sync's definition changed and, if `flag`, makes its next
/// run show its plan. The flag is only ever raised here, never lowered.
pub(crate) fn touch_sync(tx: &Sqlite, sync: SyncId, flag: bool, now: UnixMillis) -> Result<()> {
    tx.execute(
        "UPDATE sync SET needs_preview = max(needs_preview, ?3), updated_at = ?2 WHERE id = ?1",
        params![sync, now, flag],
    )?;
    Ok(())
}

/// Pairs.
impl Db {
    /// One pair.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn pair(&self, id: PairId) -> Result<SyncPair> {
        self.read(|c| get_pair(c, id))
    }

    /// A sync's pairs, in the order they run.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn pairs(&self, sync: SyncId) -> Result<Vec<SyncPair>> {
        self.read(|c| pairs_of(c, sync))
    }

    /// Every pair with a side at this location, as hub or as target. This
    /// is how Browse finds the syncs that cover a folder, and how the
    /// engine finds the runs that must not overlap (SPEC §6.12).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn pairs_at_location(&self, location: LocationId) -> Result<Vec<SyncPair>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {PAIR_COLS} FROM sync_pair WHERE target_location_id = ?1 \
                     OR sync_id IN (SELECT id FROM sync WHERE hub_location_id = ?1) ORDER BY sync_id, position, id"
                ))?
                .query_map([location], pair_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Adds a target to a sync. The other pairs keep their snapshots; the
    /// next run shows its plan (SPEC §6.18).
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when the target is the hub; [`Error::Duplicate`]
    /// when the sync already has this target.
    pub fn add_pair(&self, sync: SyncId, target: LocationId, now: UnixMillis) -> Result<SyncPair> {
        self.write(|tx| {
            let hub = get_sync(tx, sync)?.hub_location_id;
            let flag = has_run(&pairs_of(tx, sync)?);
            let id = insert_pair(tx, sync, hub, target, now)?;
            touch_sync(tx, sync, flag, now)?;
            get_pair(tx, id)
        })
    }

    /// Removes a target from a sync, with its snapshot, its conflicts,
    /// trash records, issues, its own exclusions and its run items. The
    /// other pairs keep their snapshots; the next run shows its plan
    /// (SPEC §6.18). **No file is touched.**
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn remove_pair(&self, id: PairId, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let pair = get_pair(tx, id)?;
            let flag = has_run(&pairs_of(tx, pair.sync_id)?);
            tx.execute("DELETE FROM sync_pair WHERE id = ?1", [id])?;
            touch_sync(tx, pair.sync_id, flag, now)?;
            Ok(())
        })
    }

    /// Points a pair at a different target folder, and **discards its
    /// snapshot in the same transaction** (SPEC §6.18): the next run is a
    /// first run. Setting the location it already has changes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] when the target is the hub; [`Error::Duplicate`]
    /// when the sync already has this target.
    pub fn set_pair_target(
        &self,
        id: PairId,
        target: LocationId,
        now: UnixMillis,
    ) -> Result<SyncPair> {
        self.write(|tx| {
            let pair = get_pair(tx, id)?;
            if pair.target_location_id == target {
                return Ok(pair);
            }
            if get_sync(tx, pair.sync_id)?.hub_location_id == target {
                return Err(Error::Invalid(
                    "a sync's hub and target are the same location",
                ));
            }
            tx.execute(
                "UPDATE sync_pair SET target_location_id = ?2 WHERE id = ?1",
                params![id, target],
            )
            .map_err(|e| Error::from(e).on("sync_pair"))?;
            let flag = has_run(&pairs_of(tx, pair.sync_id)?);
            discard_snapshot(tx, id)?;
            touch_sync(tx, pair.sync_id, flag, now)?;
            get_pair(tx, id)
        })
    }

    /// Includes a pair in runs, or leaves it out. Its snapshot is kept.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_pair_enabled(&self, id: PairId, enabled: bool) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE sync_pair SET enabled = ?2 WHERE id = ?1",
                params![id, enabled],
            )?;
            changed_one(n, "sync_pair", id)
        })
    }

    /// Puts a sync's pairs in the given order (SPEC §6.11).
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reorder_pairs(&self, sync: SyncId, order: &[PairId]) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE sync_pair SET position = position + ?2 WHERE sync_id = ?1",
                params![sync, i64::try_from(order.len()).unwrap_or(i64::MAX)],
            )?;
            for (i, id) in order.iter().enumerate() {
                tx.prepare_cached(
                    "UPDATE sync_pair SET position = ?3 WHERE id = ?1 AND sync_id = ?2",
                )?
                .execute(params![
                    id,
                    sync,
                    i64::try_from(i).unwrap_or(i64::MAX)
                ])?;
            }
            Ok(())
        })
    }

    /// Discards one pair's snapshot, so its next run is a first run. Used
    /// when an identity marker is missing or wrong (SPEC §6.19): the
    /// snapshot is set aside and nothing is deleted.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn reset_pair(&self, id: PairId) -> Result<()> {
        self.write(|tx| {
            get_pair(tx, id)?;
            discard_snapshot(tx, id)
        })
    }

    /// Declares the pair's snapshot trustworthy from now on, and records
    /// the identity markers it was taken against (SPEC §6.19). The engine
    /// calls this when a first run has finished for the pair; until then
    /// every run of the pair is a first run, however many rows an
    /// interrupted first run has already written.
    ///
    /// Calling it again keeps the original time and replaces the markers.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn establish_snapshot(
        &self,
        id: PairId,
        hub_marker: Option<&str>,
        target_marker: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE sync_pair SET snapshot_since = ifnull(snapshot_since, ?4), hub_marker = ?2, target_marker = ?3 \
                 WHERE id = ?1",
                params![id, hub_marker, target_marker, now],
            )?;
            changed_one(n, "sync_pair", id)
        })
    }

    /// Records how a run went for one pair.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is no such pair; [`Error::InUse`] if
    /// there is no such run.
    pub fn record_pair_result(
        &self,
        id: PairId,
        run: RunId,
        result: RunResult,
        detail: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE sync_pair SET last_run_id = ?2, last_run_at = ?5, last_result = ?3, last_detail = ?4, \
                     last_success_at = CASE WHEN ?3 = 'done' THEN ?5 ELSE last_success_at END WHERE id = ?1",
                    params![id, run, result, detail, now],
                )
                .map_err(|e| Error::from(e).on("sync_pair"))?;
            changed_one(n, "sync_pair", id)
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::locations::LocationSpec;
    use crate::runs::RunTrigger;
    use crate::snapshot::{SnapshotChange, SnapshotEntry};
    use crate::types::SideState;

    /// A database with two device locations and a two-way sync between
    /// them: the fixture most tests start from.
    pub(crate) fn fixture(db: &Db) -> (Sync, SyncPair) {
        let hub = db
            .create_location(&LocationSpec::device("Hub", "/hub"), 1)
            .unwrap();
        let target = db
            .create_location(&LocationSpec::device("Target", "/target"), 1)
            .unwrap();
        let (sync, mut pairs) = db
            .create_sync(
                &SyncSpec::new("Notes", hub.id, SyncMode::TwoWay),
                &[target.id],
                1,
            )
            .unwrap();
        (sync, pairs.remove(0))
    }

    pub(crate) fn entry(path: &str, size: u64) -> SnapshotEntry {
        SnapshotEntry::file(
            path,
            SideState::file(size, 1000),
            SideState::file(size, 2000),
            5,
        )
    }

    fn put(db: &Db, pair: PairId, paths: &[&str]) {
        let changes: Vec<_> = paths
            .iter()
            .map(|p| SnapshotChange::Put(entry(p, 1)))
            .collect();
        db.apply_snapshot_changes(pair, &changes).unwrap();
    }

    #[test]
    fn a_new_sync_has_the_spec_defaults_and_no_snapshot() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        assert_eq!(sync.conflict_rule, ConflictRule::KeepBoth);
        assert_eq!(
            (
                sync.guard_percent,
                sync.trash_days,
                sync.use_trash,
                sync.enabled
            ),
            (25, 30, true, true)
        );
        assert!(
            !sync.needs_preview && !sync.review_first_run,
            "a new sync is not flagged: its first run asks only when it is risky (SPEC §6.10)"
        );
        assert!(pair.is_first_run());
        assert_eq!(db.sync(sync.id).unwrap(), sync);
        assert_eq!(db.pair(pair.id).unwrap(), pair);
        assert_eq!(db.pairs(sync.id).unwrap(), vec![pair]);
    }

    #[test]
    fn every_field_of_a_sync_round_trips() {
        let db = Db::open_in_memory().unwrap();
        let (sync, _) = fixture(&db);
        let spec = SyncSpec {
            name: "Everything".into(),
            hub_location_id: sync.hub_location_id,
            mode: SyncMode::TwoWay,
            conflict_rule: ConflictRule::NewestWins,
            triggers: serde_json::json!([{ "scheduled": { "at": "02:00" } }]),
            conditions: Some(serde_json::json!({ "wifi_only": false, "charging": true })),
            filter_text: "*.tmp\n!keep.tmp\n".into(),
            include_git: true,
            max_file_size: Some(5_000_000_000),
            oldest_modified: Some(-1),
            mobile_max_size: Some(1 << 20),
            guard_percent: 40,
            trash_days: 7,
            use_trash: false,
            enabled: false,
            review_first_run: true,
        };
        let updated = db.update_sync(sync.id, &spec, 9).unwrap();
        assert_eq!(updated.spec, spec);
        assert_eq!((updated.created_at, updated.updated_at), (1, 9));
        assert!(
            db.update_sync(SyncId(99), &spec, 9)
                .unwrap_err()
                .is_not_found()
        );
    }

    #[test]
    fn a_sync_refuses_its_hub_as_target_and_needs_a_target() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let spec = SyncSpec::new("x", sync.hub_location_id, SyncMode::Mirror);
        assert!(matches!(
            db.create_sync(&spec, &[], 1),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            db.create_sync(&spec, &[sync.hub_location_id], 1),
            Err(Error::Invalid(_))
        ));
        assert_eq!(
            db.syncs().unwrap().len(),
            1,
            "a refused sync leaves nothing behind"
        );
        assert!(matches!(
            db.add_pair(sync.id, sync.hub_location_id, 1),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            db.add_pair(sync.id, pair.target_location_id, 1),
            Err(Error::Duplicate("sync_pair"))
        ));
        assert!(matches!(
            db.set_pair_target(pair.id, sync.hub_location_id, 1),
            Err(Error::Invalid(_))
        ));
        let mut to_target = sync.spec.clone();
        to_target.hub_location_id = pair.target_location_id;
        assert!(matches!(
            db.update_sync(sync.id, &to_target, 1),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            db.create_sync(
                &SyncSpec::new("y", LocationId(77), SyncMode::Mirror),
                &[pair.target_location_id],
                1
            ),
            Err(Error::InUse("sync"))
        ));
    }

    #[test]
    fn changing_mode_keeps_the_snapshot_and_asks_for_a_preview() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        put(&db, pair.id, &["a", "b"]);
        db.establish_snapshot(pair.id, Some("H"), Some("T"), 50)
            .unwrap();
        db.set_sync_needs_preview(sync.id, false).unwrap();

        let mut spec = sync.spec.clone();
        spec.name = "Renamed".into();
        assert!(
            !db.update_sync(sync.id, &spec, 60).unwrap().needs_preview,
            "a rename needs no preview"
        );

        spec.mode = SyncMode::Mirror;
        assert!(db.update_sync(sync.id, &spec, 61).unwrap().needs_preview);
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 2);
        assert!(!db.pair(pair.id).unwrap().is_first_run());
    }

    /// SPEC §6.20, 26: a sync with no trusted snapshot is still new.
    /// Changing it before it has run flags nothing, so its first run asks
    /// for the reasons of SPEC §6.10 alone. A reset is the exception, and
    /// its flag survives whatever is changed afterwards.
    #[test]
    fn changing_a_sync_that_has_never_run_asks_for_no_preview() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let other = db
            .create_location(&LocationSpec::device("Other", "/other"), 1)
            .unwrap();
        let third = db
            .create_location(&LocationSpec::device("Third", "/third"), 1)
            .unwrap();
        let hub2 = db
            .create_location(&LocationSpec::device("Hub 2", "/hub2"), 1)
            .unwrap();
        let flagged = || db.sync(sync.id).unwrap().needs_preview;

        let mut spec = sync.spec.clone();
        spec.mode = SyncMode::Mirror;
        assert!(!db.update_sync(sync.id, &spec, 2).unwrap().needs_preview);
        spec.hub_location_id = hub2.id;
        assert!(!db.update_sync(sync.id, &spec, 3).unwrap().needs_preview);
        let second = db.add_pair(sync.id, other.id, 4).unwrap();
        assert!(!flagged());
        db.set_pair_target(second.id, third.id, 5).unwrap();
        assert!(!flagged());
        db.remove_pair(second.id, 6).unwrap();
        assert!(!flagged());
        assert_eq!(db.sync(sync.id).unwrap().updated_at, 6);

        // Once a pair has a snapshot, each of them flags the sync.
        db.establish_snapshot(pair.id, Some("H"), Some("T"), 50)
            .unwrap();
        let second = db.add_pair(sync.id, other.id, 7).unwrap();
        assert!(flagged(), "adding a target to a sync that has run");
        db.set_sync_needs_preview(sync.id, false).unwrap();
        db.set_pair_target(second.id, third.id, 8).unwrap();
        assert!(flagged(), "changing a folder of a sync that has run");
        db.set_sync_needs_preview(sync.id, false).unwrap();
        db.remove_pair(second.id, 9).unwrap();
        assert!(flagged(), "removing a target of a sync that has run");
        db.set_sync_needs_preview(sync.id, false).unwrap();
        // The one pair with a snapshot loses it with its folder: the
        // change is still flagged, because the sync had run.
        db.set_pair_target(pair.id, third.id, 10).unwrap();
        assert!(flagged());

        // A reset sync has no snapshot either, and keeps asking.
        db.set_sync_needs_preview(sync.id, false).unwrap();
        db.reset_sync(sync.id, 11).unwrap();
        spec.mode = SyncMode::TwoWay;
        assert!(db.update_sync(sync.id, &spec, 12).unwrap().needs_preview);
        db.add_pair(sync.id, other.id, 13).unwrap();
        assert!(flagged());
    }

    #[test]
    fn changing_a_folder_discards_that_snapshot() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let other = db
            .create_location(&LocationSpec::device("Other", "/other"), 1)
            .unwrap();
        let second = db.add_pair(sync.id, other.id, 2).unwrap();
        for p in [pair.id, second.id] {
            put(&db, p, &["a", "b"]);
            db.establish_snapshot(p, Some("H"), Some("T"), 50).unwrap();
        }
        db.set_sync_needs_preview(sync.id, false).unwrap();

        // The same target: nothing happens.
        db.set_pair_target(pair.id, pair.target_location_id, 3)
            .unwrap();
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 2);

        // A new target folder: that pair alone starts again.
        let third = db
            .create_location(&LocationSpec::device("Third", "/third"), 1)
            .unwrap();
        let moved = db.set_pair_target(pair.id, third.id, 4).unwrap();
        assert!(moved.is_first_run());
        assert_eq!((moved.hub_marker, moved.target_marker), (None, None));
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 0);
        assert_eq!(
            db.snapshot_count(second.id).unwrap(),
            2,
            "the other pair keeps its snapshot"
        );
        assert!(db.sync(sync.id).unwrap().needs_preview);

        // A new hub: every pair starts again.
        let hub2 = db
            .create_location(&LocationSpec::device("Hub 2", "/hub2"), 1)
            .unwrap();
        let mut spec = sync.spec.clone();
        spec.hub_location_id = hub2.id;
        db.update_sync(sync.id, &spec, 5).unwrap();
        assert_eq!(db.snapshot_count(second.id).unwrap(), 0);
        assert!(db.pair(second.id).unwrap().is_first_run());
    }

    #[test]
    fn reset_discards_snapshots_and_keeps_history() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        put(&db, pair.id, &["a", "b", "c"]);
        db.establish_snapshot(pair.id, Some("H"), Some("T"), 50)
            .unwrap();
        let run = db.start_run(sync.id, RunTrigger::Manual, 60).unwrap();
        db.finish_run(run.id, RunResult::Done, None, None, 61)
            .unwrap();
        db.set_sync_needs_preview(sync.id, false).unwrap();

        db.reset_sync(sync.id, 70).unwrap();
        let after = db.pair(pair.id).unwrap();
        assert!(after.is_first_run());
        assert_eq!((after.hub_marker, after.target_marker), (None, None));
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 0);
        assert!(db.sync(sync.id).unwrap().needs_preview);
        assert_eq!(
            db.runs(sync.id, Default::default()).unwrap().items.len(),
            1,
            "history survives a reset"
        );
        assert!(db.reset_sync(SyncId(99), 1).unwrap_err().is_not_found());

        put(&db, pair.id, &["a"]);
        db.reset_pair(pair.id).unwrap();
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 0);
        assert!(db.reset_pair(PairId(99)).unwrap_err().is_not_found());
    }

    #[test]
    fn establishing_a_snapshot_keeps_the_first_time_and_updates_markers() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        db.establish_snapshot(pair.id, Some("H1"), None, 50)
            .unwrap();
        db.establish_snapshot(pair.id, Some("H2"), Some("T2"), 90)
            .unwrap();
        let p = db.pair(pair.id).unwrap();
        assert_eq!(p.snapshot_since, Some(50));
        assert_eq!(
            (p.hub_marker.as_deref(), p.target_marker.as_deref()),
            (Some("H2"), Some("T2"))
        );
    }

    #[test]
    fn pair_results_are_kept_per_pair() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let run = db.start_run(sync.id, RunTrigger::Scheduled, 10).unwrap();
        db.record_pair_result(pair.id, run.id, RunResult::Done, None, 20)
            .unwrap();
        db.record_pair_result(pair.id, run.id, RunResult::Waiting, Some("unreachable"), 30)
            .unwrap();
        let p = db.pair(pair.id).unwrap();
        assert_eq!(p.last_result, Some(RunResult::Waiting));
        assert_eq!(p.last_detail.as_deref(), Some("unreachable"));
        assert_eq!(
            (p.last_run_at, p.last_success_at, p.last_run_id),
            (Some(30), Some(20), Some(run.id))
        );
        assert!(matches!(
            db.record_pair_result(pair.id, RunId(999), RunResult::Done, None, 1),
            Err(Error::InUse("sync_pair"))
        ));
    }

    #[test]
    fn pairs_and_syncs_keep_their_order() {
        let db = Db::open_in_memory().unwrap();
        let (sync, first) = fixture(&db);
        let b = db
            .create_location(&LocationSpec::device("B", "/b"), 1)
            .unwrap();
        let c = db
            .create_location(&LocationSpec::device("C", "/c"), 1)
            .unwrap();
        let second = db.add_pair(sync.id, b.id, 2).unwrap();
        let third = db.add_pair(sync.id, c.id, 2).unwrap();
        let ids = |db: &Db| {
            db.pairs(sync.id)
                .unwrap()
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&db), [first.id, second.id, third.id]);
        db.reorder_pairs(sync.id, &[third.id, first.id]).unwrap();
        assert_eq!(
            ids(&db),
            [third.id, first.id, second.id],
            "unnamed pairs follow the named ones"
        );

        db.set_pair_enabled(second.id, false).unwrap();
        assert!(!db.pair(second.id).unwrap().enabled);

        let (other, _) = db
            .create_sync(&SyncSpec::new("Other", b.id, SyncMode::Mirror), &[c.id], 3)
            .unwrap();
        db.reorder_syncs(&[other.id, sync.id]).unwrap();
        let names: Vec<_> = db
            .syncs()
            .unwrap()
            .into_iter()
            .map(|s| s.spec.name)
            .collect();
        assert_eq!(names, ["Other", "Notes"]);

        // B is a target of the first sync and the hub of the second.
        let at_b: Vec<_> = db
            .pairs_at_location(b.id)
            .unwrap()
            .iter()
            .map(|p| p.sync_id)
            .collect();
        assert_eq!(at_b, [sync.id, other.id]);

        db.remove_pair(second.id, 4).unwrap();
        assert_eq!(ids(&db), [third.id, first.id]);
        assert!(db.remove_pair(second.id, 4).unwrap_err().is_not_found());

        db.set_sync_enabled(sync.id, false, 5).unwrap();
        assert!(!db.sync(sync.id).unwrap().enabled);
    }

    #[test]
    fn deleting_a_sync_removes_everything_it_owned_and_nothing_else() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let (keep, keep_pair) = {
            let hub = db
                .create_location(&LocationSpec::device("K", "/k"), 1)
                .unwrap();
            let target = db
                .create_location(&LocationSpec::device("KT", "/kt"), 1)
                .unwrap();
            let (s, mut p) = db
                .create_sync(
                    &SyncSpec::new("Keep", hub.id, SyncMode::Mirror),
                    &[target.id],
                    1,
                )
                .unwrap();
            (s, p.remove(0))
        };
        for (s, p) in [(&sync, &pair), (&keep, &keep_pair)] {
            crate::runs::tests::populate(&db, s.id, p.id);
        }
        let counts = |db: &Db| {
            let stats = db.stats().unwrap();
            [
                "sync",
                "sync_pair",
                "snapshot_entry",
                "run",
                "run_item",
                "conflict",
                "trash_entry",
                "exclusion",
                "sync_issue",
            ]
            .map(|t| stats.rows(t))
        };
        let both = counts(&db);
        assert!(
            both.iter().all(|n| *n >= 2),
            "the fixture fills every table: {both:?}"
        );

        let kept = db.load_snapshot(keep_pair.id).unwrap();
        assert!(matches!(
            db.delete_location(sync.hub_location_id),
            Err(Error::InUse("location"))
        ));
        db.delete_sync(sync.id).unwrap();
        assert_eq!(
            counts(&db),
            both.map(|n| n / 2),
            "exactly one sync's rows went"
        );
        assert_eq!(db.load_snapshot(keep_pair.id).unwrap(), kept);
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 0);
        assert!(db.integrity_check().unwrap().is_ok());

        // With the sync gone its folders are free to be removed.
        db.delete_location(sync.hub_location_id).unwrap();
        db.delete_location(pair.target_location_id).unwrap();
        assert!(db.delete_sync(sync.id).unwrap_err().is_not_found());
    }

    #[test]
    fn the_overview_gathers_a_row_of_the_syncs_screen() {
        let db = Db::open_in_memory().unwrap();
        assert!(db.sync_overviews().unwrap().is_empty());
        let (sync, pair) = fixture(&db);
        crate::runs::tests::populate(&db, sync.id, pair.id);
        let rows = db.sync_overviews().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sync.id, sync.id);
        assert_eq!(rows[0].pairs.len(), 1);
        assert!(rows[0].last_run.is_some());
        assert_eq!((rows[0].open_conflicts, rows[0].issues), (1, 1));
    }
}
