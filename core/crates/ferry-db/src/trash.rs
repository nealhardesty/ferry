//! The trash's records: `trash_entry`.
//!
//! Each side of each pair has its own trash folder (SPEC §6.8). The files
//! are in the store; this table is the index that lets Ferry list them,
//! restore one, expire them, and purge the oldest when a store is full.
//! Rows are written by the engine in the same transaction as the run item
//! that moved the file ([`Db::complete_item`]).

use rusqlite::{Connection as Sqlite, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{
    Cols, DAY_MS, EntryKind, Page, PageRequest, PairId, RunId, Side, SyncId, TrashId, UnixMillis,
    opt_int,
};

/// A file that was just moved to trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTrashEntry {
    /// The side whose trash holds it.
    pub side: Side,
    /// Where it was, relative to that side's root.
    pub original_path: String,
    /// Where it is now: `.sync-trash/<date of run>/<original path>` under
    /// that side's root (SPEC §6.8), or the store's own trash ID on Drive.
    pub trash_path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// Its size, if known.
    pub size: Option<u64>,
    /// When it may be purged.
    pub expires_at: UnixMillis,
}

impl NewTrashEntry {
    /// A trashed file that expires `days` after `now`.
    #[must_use]
    pub fn file(
        side: Side,
        original_path: impl Into<String>,
        trash_path: impl Into<String>,
        size: Option<u64>,
        now: UnixMillis,
        days: u32,
    ) -> Self {
        Self {
            side,
            original_path: original_path.into(),
            trash_path: trash_path.into(),
            kind: EntryKind::File,
            size,
            expires_at: now.saturating_add(i64::from(days).saturating_mul(DAY_MS)),
        }
    }
}

/// A file in a sync's trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashEntry {
    /// The row.
    pub id: TrashId,
    /// The pair whose trash it is in.
    pub pair_id: PairId,
    /// The side.
    pub side: Side,
    /// Where it was.
    pub original_path: String,
    /// Where it is.
    pub trash_path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// Its size, if known.
    pub size: Option<u64>,
    /// The run that moved it. `None` once that run's history is gone.
    pub run_id: Option<RunId>,
    /// When it was moved.
    pub trashed_at: UnixMillis,
    /// When it may be purged.
    pub expires_at: UnixMillis,
}

/// How much a trash holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashSummary {
    /// Entries.
    pub entries: u64,
    /// The sum of their known sizes.
    pub bytes: u64,
}

const COLS: &str =
    "id, pair_id, side, original_path, trash_path, kind, size, run_id, trashed_at, expires_at";

fn trash_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrashEntry> {
    let mut c = Cols::new(row);
    Ok(TrashEntry {
        id: c.get()?,
        pair_id: c.get()?,
        side: c.get()?,
        original_path: c.get()?,
        trash_path: c.get()?,
        kind: c.get()?,
        size: c.get()?,
        run_id: c.get()?,
        trashed_at: c.get()?,
        expires_at: c.get()?,
    })
}

/// Records trashed files on the caller's transaction.
pub(crate) fn record(
    c: &Sqlite,
    pair: PairId,
    entries: &[NewTrashEntry],
    run: Option<RunId>,
    now: UnixMillis,
) -> Result<()> {
    for e in entries {
        c.prepare_cached(
            "INSERT INTO trash_entry (pair_id, side, original_path, trash_path, kind, size, run_id, trashed_at, \
             expires_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?
        .execute(params![pair, e.side, e.original_path, e.trash_path, e.kind, opt_int(e.size)?, run, now, e.expires_at])
        .map_err(|e| Error::from(e).on("trash_entry"))?;
        c.prepare_cached("DELETE FROM meta WHERE key = ?1")?
            .execute([on_its_way(pair, e.side, &e.trash_path)])?;
    }
    Ok(())
}

/// The key in `meta` of a file on its way to the trash. With no path, what
/// the keys of a pair's side begin with.
fn on_its_way(pair: PairId, side: Side, trash_path: &str) -> String {
    format!("to_trash:{}:{}:{trash_path}", pair.0, side.as_str())
}

/// The key in `meta` of a folder a run is about to remove.
fn owed(pair: PairId, side: Side, path: &str) -> String {
    format!("remove_folder:{}:{}:{path}", pair.0, side.as_str())
}

/// Trash.
impl Db {
    /// Records files moved to trash outside a run item. Inside one, put
    /// them in the item's outcome ([`Db::complete_item`]).
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the pair or run does not exist.
    pub fn record_trash(
        &self,
        pair: PairId,
        entries: &[NewTrashEntry],
        run: Option<RunId>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| record(tx, pair, entries, run, now))
    }

    /// Writes down that a file is about to go to the trash, or a copy of it.
    /// Recording it there strikes this off, in the same transaction. What is
    /// left was cut off in between, or its answer was lost: the next run
    /// looks whether it arrived (SPEC §6.8).
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn note_to_trash(&self, pair: PairId, entry: &NewTrashEntry) -> Result<()> {
        let text = serde_json::to_string(entry)?;
        self.set_meta(&on_its_way(pair, entry.side, &entry.trash_path), &text)
    }

    /// Strikes off what [`Db::note_to_trash`] wrote down.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_to_trash(&self, pair: PairId, side: Side, trash_path: &str) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached("DELETE FROM meta WHERE key = ?1")?
                .execute([on_its_way(pair, side, trash_path)])?;
            Ok(())
        })
    }

    /// What is written down as on its way to a pair's trash.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn on_the_way_to_trash(&self, pair: PairId) -> Result<Vec<NewTrashEntry>> {
        let mut out = Vec::new();
        for side in [Side::Hub, Side::Target] {
            let texts: Vec<String> = self.read(|c| {
                Ok(c.prepare_cached(
                    "SELECT value FROM meta WHERE key >= ?1 AND substr(key, 1, length(?1)) = ?1 ORDER BY key",
                )?
                .query_map([on_its_way(pair, side, "")], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
            })?;
            for text in texts {
                out.push(serde_json::from_str(&text)?);
            }
        }
        Ok(out)
    }

    /// Writes down the folders a run is about to remove on each side of a
    /// pair, in place of those an earlier run wrote down.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn owe_folders(&self, pair: PairId, folders: &[(Side, String)]) -> Result<()> {
        if folders.is_empty() && self.owed_folders(pair)?.is_empty() {
            return Ok(());
        }
        self.write(|tx| {
            for side in [Side::Hub, Side::Target] {
                tx.prepare_cached("DELETE FROM meta WHERE substr(key, 1, length(?1)) = ?1")?
                    .execute([owed(pair, side, "")])?;
            }
            for (side, path) in folders {
                tx.prepare_cached("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)")?
                    .execute(params![owed(pair, *side, path), path])?;
            }
            Ok(())
        })
    }

    /// Strikes off a folder that is removed, or stays.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn folder_settled(&self, pair: PairId, side: Side, path: &str) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached("DELETE FROM meta WHERE key = ?1")?
                .execute([owed(pair, side, path)])?;
            Ok(())
        })
    }

    /// The folders a run was removing when it was cut off.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn owed_folders(&self, pair: PairId) -> Result<Vec<(Side, String)>> {
        let mut out = Vec::new();
        for side in [Side::Hub, Side::Target] {
            let paths: Vec<String> = self.read(|c| {
                Ok(c.prepare_cached(
                    "SELECT value FROM meta WHERE key >= ?1 AND substr(key, 1, length(?1)) = ?1 ORDER BY key",
                )?
                .query_map([owed(pair, side, "")], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
            })?;
            out.extend(paths.into_iter().map(|path| (side, path)));
        }
        Ok(out)
    }

    /// Whether a trash lists a file at this place in the folder on one side
    /// of a pair: that pair's, or another's that has the same folder.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn lists_in_trash(&self, pair: PairId, side: Side, trash_path: &str) -> Result<bool> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "WITH folder AS (
                     SELECT p.id AS pair_id, 'hub' AS side, s.hub_location_id AS location
                       FROM sync_pair p JOIN sync s ON s.id = p.sync_id
                     UNION ALL
                     SELECT id, 'target', target_location_id FROM sync_pair)
                 SELECT EXISTS (
                     SELECT 1 FROM trash_entry t
                       JOIN folder f ON f.pair_id = t.pair_id AND f.side = t.side
                      WHERE t.trash_path = ?3
                        AND f.location = (SELECT location FROM folder WHERE pair_id = ?1 AND side = ?2))",
            )?
            .query_row(params![pair, side, trash_path], |row| row.get(0))?)
        })
    }

    /// A page of a pair's trash, most recently trashed first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn trash_entries(&self, pair: PairId, page: PageRequest) -> Result<Page<TrashEntry>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<TrashEntry> = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM trash_entry WHERE pair_id = ?1 AND (?2 IS NULL OR id < ?2) \
                     ORDER BY id DESC LIMIT ?3"
                ))?
                .query_map(params![pair, page.after, limit + 1], trash_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |t| t.id.0))
        })
    }

    /// The trashed versions of one path on one side, newest first: what a
    /// Restore action offers.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn trash_of_path(
        &self,
        pair: PairId,
        side: Side,
        original_path: &str,
    ) -> Result<Vec<TrashEntry>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM trash_entry WHERE pair_id = ?1 AND side = ?2 AND original_path = ?3 \
                     ORDER BY trashed_at DESC, id DESC"
                ))?
                .query_map(params![pair, side, original_path], trash_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Up to `limit` entries whose time is up, soonest-expired first, over
    /// every pair or in one. The engine purges these at the start of a run
    /// (SPEC §6.8), deleting each file and then calling
    /// [`Db::forget_trash`].
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn expired_trash(
        &self,
        pair: Option<PairId>,
        now: UnixMillis,
        limit: u32,
    ) -> Result<Vec<TrashEntry>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM trash_entry WHERE expires_at <= ?2 AND (?1 IS NULL OR pair_id = ?1) \
                     ORDER BY expires_at, id LIMIT ?3"
                ))?
                .query_map(params![pair, now, limit.max(1)], trash_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Up to `limit` of the oldest entries on one side of a pair, expired
    /// or not. When a store runs out of space the oldest trash is purged
    /// first (SPEC §6.8).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn oldest_trash(&self, pair: PairId, side: Side, limit: u32) -> Result<Vec<TrashEntry>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM trash_entry WHERE pair_id = ?1 AND side = ?2 ORDER BY trashed_at, id LIMIT ?3"
                ))?
                .query_map(params![pair, side, limit.max(1)], trash_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Removes records, after their files were purged or restored. IDs
    /// that no longer exist are ignored.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_trash(&self, ids: &[TrashId]) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.write(|tx| {
            for id in ids {
                tx.prepare_cached("DELETE FROM trash_entry WHERE id = ?1")?
                    .execute([id])?;
            }
            Ok(())
        })
    }

    /// How much one pair's trash holds, on one side or both.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn trash_summary(&self, pair: PairId, side: Option<Side>) -> Result<TrashSummary> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT count(*), ifnull(sum(size), 0) FROM trash_entry WHERE pair_id = ?1 AND (?2 IS NULL OR side = ?2)",
            )?
            .query_row(params![pair, side], |r| Ok(TrashSummary { entries: r.get(0)?, bytes: r.get(1)? }))?)
        })
    }

    /// How much a whole sync's trash holds: the number shown when deleting
    /// a sync offers to empty its trash (SPEC §6.18).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn trash_summary_of_sync(&self, sync: SyncId) -> Result<TrashSummary> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT count(*), ifnull(sum(size), 0) FROM trash_entry \
                 WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1)",
            )?
            .query_row([sync], |r| {
                Ok(TrashSummary {
                    entries: r.get(0)?,
                    bytes: r.get(1)?,
                })
            })?)
        })
    }

    /// Re-dates a sync's trash after its "trash kept for" setting changed:
    /// every entry now expires `days` after it was trashed.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reschedule_trash(&self, sync: SyncId, days: u32) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE trash_entry SET expires_at = trashed_at + ?2 \
                 WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1)",
                params![sync, i64::from(days) * DAY_MS],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syncs::tests::fixture;

    #[test]
    fn trash_is_listed_expired_and_forgotten() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let day = DAY_MS;
        let entries = [
            NewTrashEntry::file(
                Side::Target,
                "a.txt",
                ".sync-trash/2026-12-01/a.txt",
                Some(10),
                0,
                30,
            ),
            NewTrashEntry::file(
                Side::Target,
                "a.txt",
                ".sync-trash/2026-12-02/a.txt",
                Some(20),
                day,
                30,
            ),
            NewTrashEntry::file(
                Side::Hub,
                "b/c.txt",
                ".sync-trash/2026-12-02/b/c.txt",
                None,
                day,
                1,
            ),
        ];
        db.record_trash(pair.id, &entries[..1], None, 0).unwrap();
        db.record_trash(pair.id, &entries[1..], None, day).unwrap();

        let all = db.trash_entries(pair.id, PageRequest::first(2)).unwrap();
        assert_eq!(all.items.len(), 2);
        assert_eq!(all.items[0].original_path, "b/c.txt", "newest first");
        let rest = db
            .trash_entries(pair.id, PageRequest::after(all.next.unwrap(), 2))
            .unwrap();
        assert_eq!((rest.items.len(), rest.next), (1, None));
        let first = &rest.items[0];
        assert_eq!(
            (first.side, first.size, first.trashed_at, first.expires_at),
            (Side::Target, Some(10), 0, 30 * day)
        );

        let versions = db.trash_of_path(pair.id, Side::Target, "a.txt").unwrap();
        assert_eq!(
            versions.iter().map(|t| t.size).collect::<Vec<_>>(),
            [Some(20), Some(10)]
        );
        assert!(
            db.trash_of_path(pair.id, Side::Hub, "a.txt")
                .unwrap()
                .is_empty()
        );

        assert_eq!(
            db.trash_summary(pair.id, None).unwrap(),
            TrashSummary {
                entries: 3,
                bytes: 30
            }
        );
        assert_eq!(
            db.trash_summary(pair.id, Some(Side::Hub)).unwrap(),
            TrashSummary {
                entries: 1,
                bytes: 0
            }
        );
        assert_eq!(db.trash_summary_of_sync(sync.id).unwrap().entries, 3);

        assert!(db.expired_trash(None, day, 10).unwrap().is_empty());
        let expired = db.expired_trash(Some(pair.id), 2 * day, 10).unwrap();
        assert_eq!(
            expired
                .iter()
                .map(|t| t.original_path.as_str())
                .collect::<Vec<_>>(),
            ["b/c.txt"]
        );
        assert_eq!(
            db.expired_trash(None, 40 * day, 2).unwrap().len(),
            2,
            "the limit holds"
        );
        assert!(
            db.expired_trash(Some(PairId(404)), 40 * day, 10)
                .unwrap()
                .is_empty()
        );

        let oldest = db.oldest_trash(pair.id, Side::Target, 1).unwrap();
        assert_eq!(oldest[0].trash_path, ".sync-trash/2026-12-01/a.txt");

        db.forget_trash(&[oldest[0].id, TrashId(9999)]).unwrap();
        db.forget_trash(&[]).unwrap();
        assert_eq!(db.trash_summary(pair.id, None).unwrap().entries, 2);
    }

    #[test]
    fn changing_trash_days_re_dates_what_is_there() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        db.record_trash(
            pair.id,
            &[NewTrashEntry::file(Side::Hub, "a", "t/a", None, 1000, 30)],
            None,
            1000,
        )
        .unwrap();
        db.reschedule_trash(sync.id, 2).unwrap();
        assert_eq!(
            db.oldest_trash(pair.id, Side::Hub, 1).unwrap()[0].expires_at,
            1000 + 2 * DAY_MS
        );
        assert!(matches!(
            db.record_trash(
                PairId(404),
                &[NewTrashEntry::file(Side::Hub, "a", "t/a", None, 0, 1)],
                None,
                0
            ),
            Err(Error::InUse("trash_entry"))
        ));
    }

    /// Written down before the file goes, struck off when it is listed, and
    /// known by its side: the same file often goes to the trash on both.
    #[test]
    fn what_is_on_its_way_to_the_trash_is_known_until_it_is_listed() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let place = ".sync-trash/2026-12-01/a%_.txt";
        let entry = |side| NewTrashEntry::file(side, "a%_.txt", place, Some(10), 0, 30);
        for side in [Side::Hub, Side::Target] {
            db.note_to_trash(pair.id, &entry(side)).unwrap();
            db.note_to_trash(pair.id, &entry(side)).unwrap();
        }
        assert_eq!(
            db.on_the_way_to_trash(pair.id).unwrap(),
            [entry(Side::Hub), entry(Side::Target)]
        );
        assert!(
            db.on_the_way_to_trash(PairId(pair.id.0 + 1))
                .unwrap()
                .is_empty()
        );

        db.record_trash(pair.id, &[entry(Side::Hub)], None, 0)
            .unwrap();
        assert!(db.lists_in_trash(pair.id, Side::Hub, place).unwrap());
        assert!(!db.lists_in_trash(pair.id, Side::Target, place).unwrap());
        assert_eq!(
            db.on_the_way_to_trash(pair.id).unwrap(),
            [entry(Side::Target)]
        );
        db.forget_to_trash(pair.id, Side::Target, place).unwrap();
        assert!(db.on_the_way_to_trash(pair.id).unwrap().is_empty());
    }

    #[test]
    fn the_folders_a_run_is_removing_are_known_until_it_did() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let of = |side, path: &str| (side, path.to_owned());
        db.owe_folders(pair.id, &[of(Side::Hub, "a"), of(Side::Target, "a")])
            .unwrap();
        db.folder_settled(pair.id, Side::Hub, "a").unwrap();
        assert_eq!(db.owed_folders(pair.id).unwrap(), [of(Side::Target, "a")]);
        db.owe_folders(pair.id, &[of(Side::Hub, "b")]).unwrap();
        assert_eq!(db.owed_folders(pair.id).unwrap(), [of(Side::Hub, "b")]);
        db.owe_folders(pair.id, &[]).unwrap();
        assert!(db.owed_folders(pair.id).unwrap().is_empty());
    }
}
