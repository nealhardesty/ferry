//! Conflicts: `conflict`.
//!
//! A conflict is a case the engine will not decide silently (SPEC §6.7).
//! Open ones fill the Conflicts inbox; resolved ones are kept for 30 days
//! ([`Db::prune`]).
//!
//! There is at most one open conflict for a path in a pair. Raising it
//! again, as every run does until someone resolves it, updates the same
//! row, so the inbox never fills with repeats.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{
    Cols, ConflictId, EntryKind, Page, PageRequest, PairId, RunId, SideState, SyncId, UnixMillis,
    opt_int, text_enum,
};

text_enum!(
    /// Why a conflict was raised (SPEC §6.7).
    ConflictKind {
        /// Both sides changed to different content.
        BothChanged => "both_changed",
        /// A mirror would overwrite or delete a file Ferry never synced.
        UnknownInMirror => "unknown_in_mirror",
        /// A zero-byte file would replace a non-empty one.
        EmptyReplacement => "empty_replacement",
        /// A file became a folder on one side and changed on the other.
        TypeChanged => "type_changed",
    }
);

text_enum!(
    /// Whether a conflict still waits in the inbox.
    ConflictState {
        /// Waiting for a decision.
        Open => "open",
        /// Decided.
        Resolved => "resolved",
    }
);

text_enum!(
    /// How a conflict ended.
    ConflictResolution {
        /// The hub's copy was kept; the target's went to trash.
        KeepHub => "keep_hub",
        /// The target's copy was kept; the hub's went to trash.
        KeepTarget => "keep_target",
        /// Both were kept, one under a conflict name.
        KeepBoth => "keep_both",
        /// It went away by itself: the copies now match, or one is gone.
        Gone => "gone",
    }
);

/// A conflict to raise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewConflict {
    /// The path, as the snapshot keys it.
    pub path: String,
    /// Why.
    pub kind: ConflictKind,
    /// Whether the item is a file or a folder.
    pub entry_kind: EntryKind,
    /// How the hub's copy looked when the conflict was seen.
    pub hub: SideState,
    /// How the target's copy looked.
    pub target: SideState,
    /// The path of the conflict copy, when the engine kept both
    /// (`name (conflict, <side>, <date> <time>).ext`, SPEC §6.7).
    pub kept_copy: Option<String>,
    /// Set when the engine has already settled it under the sync's standing
    /// rule: the row is stored as resolved, for the record. `None` leaves
    /// it open in the inbox.
    pub resolution: Option<ConflictResolution>,
}

impl NewConflict {
    /// An open conflict on a file.
    #[must_use]
    pub fn new(
        path: impl Into<String>,
        kind: ConflictKind,
        hub: SideState,
        target: SideState,
    ) -> Self {
        Self {
            path: path.into(),
            kind,
            entry_kind: EntryKind::File,
            hub,
            target,
            kept_copy: None,
            resolution: None,
        }
    }
}

/// A conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    /// The row.
    pub id: ConflictId,
    /// The pair it is in.
    pub pair_id: PairId,
    /// That pair's sync.
    pub sync_id: SyncId,
    /// The path.
    pub path: String,
    /// Why it was raised.
    pub kind: ConflictKind,
    /// File or folder.
    pub entry_kind: EntryKind,
    /// How the hub's copy looked.
    pub hub: SideState,
    /// How the target's copy looked.
    pub target: SideState,
    /// The path of the conflict copy, when both were kept.
    pub kept_copy: Option<String>,
    /// Open or resolved.
    pub state: ConflictState,
    /// How it ended, once resolved.
    pub resolution: Option<ConflictResolution>,
    /// The run that last saw it. `None` once that run's history is gone.
    pub run_id: Option<RunId>,
    /// When it was first raised.
    pub raised_at: UnixMillis,
    /// When a run last saw it.
    pub updated_at: UnixMillis,
    /// When it was resolved.
    pub resolved_at: Option<UnixMillis>,
}

const COLS: &str = "c.id, c.pair_id, p.sync_id, c.path, c.kind, c.entry_kind, c.hub_size, c.hub_modified, \
     c.hub_version, c.hub_store_id, c.target_size, c.target_modified, c.target_version, c.target_store_id, \
     c.kept_copy, c.state, c.resolution, c.run_id, c.raised_at, c.updated_at, c.resolved_at";
const FROM: &str = "conflict c JOIN sync_pair p ON p.id = c.pair_id";

fn conflict_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Conflict> {
    let mut c = Cols::new(row);
    Ok(Conflict {
        id: c.get()?,
        pair_id: c.get()?,
        sync_id: c.get()?,
        path: c.get()?,
        kind: c.get()?,
        entry_kind: c.get()?,
        hub: c.side()?,
        target: c.side()?,
        kept_copy: c.get()?,
        state: c.get()?,
        resolution: c.get()?,
        run_id: c.get()?,
        raised_at: c.get()?,
        updated_at: c.get()?,
        resolved_at: c.get()?,
    })
}

fn get_conflict(c: &Sqlite, id: ConflictId) -> Result<Conflict> {
    c.prepare_cached(&format!("SELECT {COLS} FROM {FROM} WHERE c.id = ?1"))?
        .query_row([id], conflict_row)
        .optional()?
        .ok_or_else(|| Error::not_found("conflict", id))
}

/// Raises a conflict on the caller's transaction.
pub(crate) fn raise(
    c: &Sqlite,
    pair: PairId,
    new: &NewConflict,
    run: Option<RunId>,
    now: UnixMillis,
) -> Result<ConflictId> {
    let open: Option<ConflictId> = c
        .prepare_cached(
            "SELECT id FROM conflict WHERE pair_id = ?1 AND path = ?2 AND state = 'open'",
        )?
        .query_row(params![pair, new.path], |r| r.get(0))
        .optional()?;
    let (state, resolved_at) = match new.resolution {
        Some(_) => (ConflictState::Resolved, Some(now)),
        None => (ConflictState::Open, None),
    };
    if let Some(id) = open {
        // Seen again: the same row, with the details as they are now. The
        // name of a copy kept earlier is not lost.
        c.prepare_cached(
            "UPDATE conflict SET kind = ?2, entry_kind = ?3, hub_size = ?4, hub_modified = ?5, hub_version = ?6, \
             hub_store_id = ?7, target_size = ?8, target_modified = ?9, target_version = ?10, target_store_id = ?11, \
             kept_copy = ifnull(?12, kept_copy), state = ?13, resolution = ?14, run_id = ifnull(?15, run_id), \
             updated_at = ?16, resolved_at = ?17 WHERE id = ?1",
        )?
        .execute(params![
            id,
            new.kind,
            new.entry_kind,
            opt_int(new.hub.size)?,
            new.hub.modified,
            new.hub.version,
            new.hub.store_id,
            opt_int(new.target.size)?,
            new.target.modified,
            new.target.version,
            new.target.store_id,
            new.kept_copy,
            state,
            new.resolution,
            run,
            now,
            resolved_at
        ])?;
        return Ok(id);
    }
    c.prepare_cached(
        "INSERT INTO conflict (pair_id, path, kind, entry_kind, hub_size, hub_modified, hub_version, hub_store_id, \
         target_size, target_modified, target_version, target_store_id, kept_copy, state, resolution, run_id, \
         raised_at, updated_at, resolved_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17, ?18)",
    )?
    .execute(params![
        pair,
        new.path,
        new.kind,
        new.entry_kind,
        opt_int(new.hub.size)?,
        new.hub.modified,
        new.hub.version,
        new.hub.store_id,
        opt_int(new.target.size)?,
        new.target.modified,
        new.target.version,
        new.target.store_id,
        new.kept_copy,
        state,
        new.resolution,
        run,
        now,
        resolved_at
    ])
    .map_err(|e| Error::from(e).on("conflict"))?;
    Ok(ConflictId(c.last_insert_rowid()))
}

/// Resolves a conflict on the caller's transaction. Resolving one that is
/// already resolved changes nothing: the first decision stands.
pub(crate) fn resolve(
    c: &Sqlite,
    id: ConflictId,
    resolution: ConflictResolution,
    now: UnixMillis,
) -> Result<()> {
    let n = c
        .prepare_cached(
            "UPDATE conflict SET state = 'resolved', resolution = ?2, resolved_at = ?3 WHERE id = ?1 AND state = 'open'",
        )?
        .execute(params![id, resolution, now])?;
    if n == 0 {
        get_conflict(c, id)?;
    }
    Ok(())
}

/// Which conflicts a list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictFilter {
    /// Only this sync's.
    pub sync: Option<SyncId>,
    /// Only this pair's.
    pub pair: Option<PairId>,
    /// Only open or only resolved ones.
    pub state: Option<ConflictState>,
}

impl ConflictFilter {
    /// The inbox: every open conflict.
    #[must_use]
    pub fn open() -> Self {
        Self {
            state: Some(ConflictState::Open),
            ..Self::default()
        }
    }

    /// The open conflicts of one sync.
    #[must_use]
    pub fn open_in(sync: SyncId) -> Self {
        Self {
            sync: Some(sync),
            state: Some(ConflictState::Open),
            pair: None,
        }
    }
}

/// Conflicts.
impl Db {
    /// Raises a conflict outside a run item. Inside one, put it in the
    /// item's outcome ([`Db::complete_item`]) so that it is recorded
    /// with the action that produced it.
    ///
    /// If the path already has an open conflict in this pair, that row is
    /// updated and its ID returned.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the pair or run does not exist.
    pub fn raise_conflict(
        &self,
        pair: PairId,
        new: &NewConflict,
        run: Option<RunId>,
        now: UnixMillis,
    ) -> Result<ConflictId> {
        self.write(|tx| raise(tx, pair, new, run, now))
    }

    /// One conflict.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn conflict(&self, id: ConflictId) -> Result<Conflict> {
        self.read(|c| get_conflict(c, id))
    }

    /// The open conflict on a path, if there is one.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn open_conflict_at(&self, pair: PairId, path: &str) -> Result<Option<Conflict>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {COLS} FROM {FROM} WHERE c.pair_id = ?1 AND c.path = ?2 AND c.state = 'open'"
            ))?
            .query_row(params![pair, path], conflict_row)
            .optional()?)
        })
    }

    /// Every path with an open conflict in a pair, in path order, with the
    /// conflict's ID. The planner reads this beside the snapshot, and
    /// Browse uses it for the conflict mark (SPEC §17.2).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn open_conflict_paths(&self, pair: PairId) -> Result<Vec<(String, ConflictId)>> {
        self.read(|c| {
            let rows = c
                .prepare_cached("SELECT path, id FROM conflict WHERE pair_id = ?1 AND state = 'open' ORDER BY path")?
                .query_map([pair], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// A page of conflicts, newest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn conflicts(&self, filter: ConflictFilter, page: PageRequest) -> Result<Page<Conflict>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<Conflict> = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM {FROM} WHERE (?1 IS NULL OR p.sync_id = ?1) AND (?2 IS NULL OR c.pair_id = ?2) \
                     AND (?3 IS NULL OR c.state = ?3) AND (?4 IS NULL OR c.id < ?4) ORDER BY c.id DESC LIMIT ?5"
                ))?
                .query_map(params![filter.sync, filter.pair, filter.state, page.after, limit + 1], conflict_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |c| c.id.0))
        })
    }

    /// How many conflicts wait in the inbox, over every sync or in one.
    /// This is the badge on the Conflicts tab.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn open_conflict_count(&self, sync: Option<SyncId>) -> Result<u64> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT count(*) FROM conflict WHERE state = 'open' \
                 AND (?1 IS NULL OR pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1))",
            )?
            .query_row([sync], |r| r.get(0))?)
        })
    }

    /// Marks a conflict resolved, outside a run item. Resolving one that
    /// is already resolved changes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn resolve_conflict(
        &self,
        id: ConflictId,
        resolution: ConflictResolution,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| resolve(tx, id, resolution, now))
    }

    /// Records the path of the conflict copy once the engine has made it.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_conflict_kept_copy(&self, id: ConflictId, kept_copy: Option<&str>) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE conflict SET kept_copy = ?2 WHERE id = ?1",
                params![id, kept_copy],
            )?;
            crate::accounts::changed_one(n, "conflict", id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::LocationSpec;
    use crate::syncs::tests::fixture;

    fn both(path: &str) -> NewConflict {
        NewConflict::new(
            path,
            ConflictKind::BothChanged,
            SideState::file(10, 100),
            SideState::file(12, 200),
        )
    }

    #[test]
    fn raising_twice_updates_the_open_row() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let mut new = both("notes.md");
        new.kept_copy = Some("notes (conflict, iPhone, 2026-12-22 14.32).md".into());
        let id = db.raise_conflict(pair.id, &new, None, 10).unwrap();
        let first = db.conflict(id).unwrap();
        assert_eq!(
            (first.sync_id, first.pair_id, first.state),
            (sync.id, pair.id, ConflictState::Open)
        );
        assert_eq!(
            (first.hub.clone(), first.target.clone()),
            (new.hub.clone(), new.target.clone())
        );
        assert_eq!(
            (first.raised_at, first.updated_at, first.resolved_at),
            (10, 10, None)
        );

        let mut again = both("notes.md");
        again.target = SideState::file(99, 300).with_version("v2");
        again.kind = ConflictKind::EmptyReplacement;
        assert_eq!(db.raise_conflict(pair.id, &again, None, 20).unwrap(), id);
        let second = db.conflict(id).unwrap();
        assert_eq!(second.target, again.target);
        assert_eq!(second.kind, ConflictKind::EmptyReplacement);
        assert_eq!((second.raised_at, second.updated_at), (10, 20));
        assert_eq!(
            second.kept_copy, first.kept_copy,
            "an earlier copy's name is kept"
        );
        assert_eq!(db.open_conflict_count(None).unwrap(), 1);
        assert_eq!(
            db.open_conflict_at(pair.id, "notes.md")
                .unwrap()
                .unwrap()
                .id,
            id
        );
        assert_eq!(db.open_conflict_at(pair.id, "other.md").unwrap(), None);
    }

    #[test]
    fn a_resolved_conflict_leaves_the_inbox_and_a_new_one_can_follow() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let id = db.raise_conflict(pair.id, &both("a"), None, 10).unwrap();
        db.resolve_conflict(id, ConflictResolution::KeepHub, 30)
            .unwrap();
        db.resolve_conflict(id, ConflictResolution::KeepTarget, 40)
            .unwrap();
        let c = db.conflict(id).unwrap();
        assert_eq!(
            (c.state, c.resolution, c.resolved_at),
            (
                ConflictState::Resolved,
                Some(ConflictResolution::KeepHub),
                Some(30)
            )
        );
        assert_eq!(db.open_conflict_count(Some(sync.id)).unwrap(), 0);
        assert!(
            db.resolve_conflict(ConflictId(404), ConflictResolution::Gone, 1)
                .unwrap_err()
                .is_not_found()
        );

        let next = db.raise_conflict(pair.id, &both("a"), None, 50).unwrap();
        assert_ne!(next, id, "a new conflict on the same path is a new row");
        db.set_conflict_kept_copy(next, Some("a (conflict)"))
            .unwrap();
        assert_eq!(
            db.conflict(next).unwrap().kept_copy.as_deref(),
            Some("a (conflict)")
        );
        assert_eq!(
            db.open_conflict_paths(pair.id).unwrap(),
            vec![("a".to_owned(), next)]
        );
    }

    #[test]
    fn a_conflict_settled_by_rule_is_stored_resolved() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let mut new = both("a");
        new.resolution = Some(ConflictResolution::KeepBoth);
        let id = db.raise_conflict(pair.id, &new, None, 10).unwrap();
        let c = db.conflict(id).unwrap();
        assert_eq!(
            (c.state, c.resolved_at),
            (ConflictState::Resolved, Some(10))
        );
        assert_eq!(db.open_conflict_count(None).unwrap(), 0);
        assert!(matches!(
            db.raise_conflict(PairId(404), &new, None, 1),
            Err(Error::InUse("conflict"))
        ));
    }

    #[test]
    fn lists_filter_and_page_newest_first() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let hub = db
            .create_location(&LocationSpec::device("H2", "/h2"), 1)
            .unwrap();
        let (other, other_pairs) = db
            .create_sync(
                &crate::syncs::SyncSpec::new("Other", hub.id, crate::syncs::SyncMode::Mirror),
                &[pair.target_location_id],
                1,
            )
            .unwrap();
        let mut ids = Vec::new();
        for i in 0..7 {
            ids.push(
                db.raise_conflict(pair.id, &both(&format!("f{i}")), None, i)
                    .unwrap(),
            );
        }
        let foreign = db
            .raise_conflict(other_pairs[0].id, &both("x"), None, 100)
            .unwrap();
        db.resolve_conflict(ids[0], ConflictResolution::Gone, 200)
            .unwrap();

        let mut seen = Vec::new();
        let mut request = PageRequest::first(3);
        loop {
            let page = db
                .conflicts(ConflictFilter::open_in(sync.id), request)
                .unwrap();
            seen.extend(page.items.iter().map(|c| c.id));
            match page.next {
                Some(next) => request = PageRequest::after(next, 3),
                None => break,
            }
        }
        let mut expected: Vec<_> = ids[1..].to_vec();
        expected.reverse();
        assert_eq!(seen, expected);

        assert_eq!(
            db.conflicts(ConflictFilter::open(), PageRequest::first(100))
                .unwrap()
                .items
                .len(),
            7
        );
        assert_eq!(
            db.conflicts(ConflictFilter::default(), PageRequest::first(100))
                .unwrap()
                .items
                .len(),
            8
        );
        let resolved = ConflictFilter {
            state: Some(ConflictState::Resolved),
            ..Default::default()
        };
        assert_eq!(
            db.conflicts(resolved, PageRequest::default())
                .unwrap()
                .items[0]
                .id,
            ids[0]
        );
        let by_pair = ConflictFilter {
            pair: Some(other_pairs[0].id),
            ..Default::default()
        };
        assert_eq!(
            db.conflicts(by_pair, PageRequest::default()).unwrap().items[0].id,
            foreign
        );
        assert_eq!(
            (
                db.open_conflict_count(None).unwrap(),
                db.open_conflict_count(Some(other.id)).unwrap()
            ),
            (7, 1)
        );
    }
}
