//! Exclusions and issues: `exclusion`, `sync_issue`.
//!
//! An **exclusion** is one specific item left out of a sync by hand
//! (SPEC §6.15). It belongs to one target of a sync or to all of them, and
//! is stored as the hub path plus the item's stable ID where the store has
//! one, so that it can follow a rename.
//!
//! An **issue** is a file a sync cannot handle: a name the target cannot
//! hold, a link, a Google Doc (SPEC §6.5). Each appears once in the sync's
//! Issues list however many runs meet it.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{Error, Result};
use crate::syncs::get_pair;
use crate::types::{
    Cols, EntryKind, ExclusionId, Page, PageRequest, PairId, RunId, Side, SyncId, UnixMillis,
};

/// An item to leave out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewExclusion {
    /// The sync.
    pub sync_id: SyncId,
    /// The one target it is left out of. `None`: every target.
    pub pair_id: Option<PairId>,
    /// The item's path in the hub.
    pub path: String,
    /// File or folder. A folder takes everything below it.
    pub kind: EntryKind,
    /// The hub item's stable ID, where the store has one.
    pub store_id: Option<String>,
    /// True when the copies already on the target were kept rather than
    /// removed. Browse marks them "kept, not syncing" (SPEC §17.2).
    pub kept_copies: bool,
}

/// An item left out of a sync by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusion {
    /// The row.
    pub id: ExclusionId,
    /// The sync.
    pub sync_id: SyncId,
    /// The one target it is left out of. `None`: every target.
    pub pair_id: Option<PairId>,
    /// The item's path in the hub.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// The hub item's stable ID, where the store has one.
    pub store_id: Option<String>,
    /// Whether the target's copies were kept.
    pub kept_copies: bool,
    /// When it was made.
    pub created_at: UnixMillis,
}

impl Exclusion {
    /// True when this exclusion covers `path`: the item itself, or, for a
    /// folder, anything below it.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        match path.strip_prefix(self.path.as_str()) {
            Some("") => true,
            Some(rest) => {
                self.kind == EntryKind::Folder && (self.path.is_empty() || rest.starts_with('/'))
            }
            None => false,
        }
    }
}

const COLS: &str = "id, sync_id, pair_id, path, kind, store_id, kept_copies, created_at";

fn exclusion_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Exclusion> {
    let mut c = Cols::new(row);
    Ok(Exclusion {
        id: c.get()?,
        sync_id: c.get()?,
        pair_id: c.get()?,
        path: c.get()?,
        kind: c.get()?,
        store_id: c.get()?,
        kept_copies: c.get()?,
        created_at: c.get()?,
    })
}

fn get_exclusion(c: &Sqlite, id: ExclusionId) -> Result<Exclusion> {
    c.prepare_cached(&format!("SELECT {COLS} FROM exclusion WHERE id = ?1"))?
        .query_row([id], exclusion_row)
        .optional()?
        .ok_or_else(|| Error::not_found("exclusion", id))
}

/// A file a sync cannot handle, as a run found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewIssue {
    /// The path.
    pub path: String,
    /// Why, as a code the apps turn into words: `name_not_allowed`,
    /// `case_clash`, `path_too_long`, `link`, `google_doc`,
    /// `duplicate_name`.
    pub code: String,
    /// The side it was found on.
    pub side: Option<Side>,
    /// Anything the wording needs: the other name of a clash, the limit.
    pub detail: Option<String>,
}

impl NewIssue {
    /// An issue with no side and no detail.
    #[must_use]
    pub fn new(path: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            code: code.into(),
            side: None,
            detail: None,
        }
    }
}

/// A file a sync cannot handle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncIssue {
    /// The row; also the list's paging key.
    pub id: i64,
    /// The pair.
    pub pair_id: PairId,
    /// The path.
    pub path: String,
    /// Why, as a code.
    pub code: String,
    /// The side it was found on.
    pub side: Option<Side>,
    /// Anything the wording needs.
    pub detail: Option<String>,
    /// When a run first met it.
    pub first_seen_at: UnixMillis,
    /// When a run last met it.
    pub last_seen_at: UnixMillis,
    /// The run that last met it. `None` once that run's history is gone.
    pub last_run_id: Option<RunId>,
}

const ISSUE_COLS: &str =
    "id, pair_id, path, code, side, detail, first_seen_at, last_seen_at, last_run_id";

fn issue_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SyncIssue> {
    let mut c = Cols::new(row);
    Ok(SyncIssue {
        id: c.get()?,
        pair_id: c.get()?,
        path: c.get()?,
        code: c.get()?,
        side: c.get()?,
        detail: c.get()?,
        first_seen_at: c.get()?,
        last_seen_at: c.get()?,
        last_run_id: c.get()?,
    })
}

/// Exclusions.
impl Db {
    /// Leaves an item out of a sync, and **drops it from the snapshot in
    /// the same transaction**: the item's row and, for a folder, every row
    /// below it, in the one pair or in all of the sync's pairs. An excluded
    /// path is never in the snapshot (SPEC §6.15), which is what makes a
    /// run ignore it on both sides and makes including it again behave as
    /// a first run.
    ///
    /// When the user chose to remove the target's copies, the engine reads
    /// what it must confirm ([`Db::snapshot_subtree`]) **before** calling
    /// this.
    ///
    /// Excluding the same item of the same pair again updates the row.
    ///
    /// # Errors
    ///
    /// [`Error::Invalid`] if the pair belongs to another sync;
    /// [`Error::InUse`] if the sync does not exist.
    pub fn add_exclusion(&self, new: &NewExclusion, now: UnixMillis) -> Result<Exclusion> {
        self.write(|tx| {
            let pairs: Vec<PairId> = match new.pair_id {
                Some(pair) => {
                    if get_pair(tx, pair)?.sync_id != new.sync_id {
                        return Err(Error::Invalid("the pair belongs to another sync"));
                    }
                    vec![pair]
                }
                None => tx
                    .prepare_cached("SELECT id FROM sync_pair WHERE sync_id = ?1")?
                    .query_map([new.sync_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
            };
            tx.prepare_cached(
                "INSERT INTO exclusion (sync_id, pair_id, path, kind, store_id, kept_copies, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (sync_id, ifnull(pair_id, 0), path) \
                 DO UPDATE SET kind = excluded.kind, store_id = excluded.store_id, kept_copies = excluded.kept_copies",
            )?
            .execute(params![new.sync_id, new.pair_id, new.path, new.kind, new.store_id, new.kept_copies, now])
            .map_err(|e| Error::from(e).on("exclusion"))?;
            let id: ExclusionId = tx
                .prepare_cached("SELECT id FROM exclusion WHERE sync_id = ?1 AND ifnull(pair_id, 0) = ifnull(?2, 0) AND path = ?3")?
                .query_row(params![new.sync_id, new.pair_id, new.path], |r| r.get(0))?;
            for pair in pairs {
                match new.kind {
                    EntryKind::Folder => crate::snapshot::forget_tree(tx, pair, &new.path)?,
                    EntryKind::File => {
                        tx.prepare_cached("DELETE FROM snapshot_entry WHERE pair_id = ?1 AND path = ?2")?
                            .execute(params![pair, new.path])?;
                    }
                }
            }
            get_exclusion(tx, id)
        })
    }

    /// One exclusion.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn exclusion(&self, id: ExclusionId) -> Result<Exclusion> {
        self.read(|c| get_exclusion(c, id))
    }

    /// Why one path of a pair cannot be synced, when a run found that.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn issue_at(&self, pair: PairId, path: &str) -> Result<Option<SyncIssue>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {ISSUE_COLS} FROM sync_issue WHERE pair_id = ?1 AND path = ?2 LIMIT 1"
            ))?
            .query_row(params![pair, path], issue_row)
            .optional()?)
        })
    }

    /// Every exclusion of a sync, by path: the Choose What Syncs screen,
    /// and the configuration export (SPEC §13).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn exclusions(&self, sync: SyncId) -> Result<Vec<Exclusion>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM exclusion WHERE sync_id = ?1 ORDER BY path, id"
                ))?
                .query_map([sync], exclusion_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The exclusions that apply to one pair: its own, and those of its
    /// sync that cover every pair. By path. This is what the planner reads.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn exclusions_of_pair(&self, pair: PairId) -> Result<Vec<Exclusion>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM exclusion WHERE sync_id = (SELECT sync_id FROM sync_pair WHERE id = ?1) \
                     AND (pair_id IS NULL OR pair_id = ?1) ORDER BY path, id"
                ))?
                .query_map([pair], exclusion_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Moves an exclusion to a new path, when the item it names was
    /// renamed or moved on the hub and was recognised by its stable ID
    /// (SPEC §6.15).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID;
    /// [`Error::Duplicate`] if the new path is already excluded for the
    /// same pair.
    pub fn move_exclusion(&self, id: ExclusionId, new_path: &str) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE exclusion SET path = ?2 WHERE id = ?1",
                    params![id, new_path],
                )
                .map_err(|e| Error::from(e).on("exclusion"))?;
            crate::accounts::changed_one(n, "exclusion", id)
        })
    }

    /// Records whether the target's copies of an excluded item were kept.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_exclusion_kept_copies(&self, id: ExclusionId, kept_copies: bool) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE exclusion SET kept_copies = ?2 WHERE id = ?1",
                params![id, kept_copies],
            )?;
            crate::accounts::changed_one(n, "exclusion", id)
        })
    }

    /// Includes an item again. Its paths are not in the snapshot, so the
    /// next run treats them as on a first run: what is already there is
    /// matched, the rest is copied, nothing is deleted (SPEC §6.15).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn remove_exclusion(&self, id: ExclusionId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute("DELETE FROM exclusion WHERE id = ?1", [id])?;
            crate::accounts::changed_one(n, "exclusion", id)
        })
    }
}

/// Issues.
impl Db {
    /// Records the files a run could not handle in one pair. An issue
    /// already known for the same path and reason keeps its first-seen
    /// time and gets the new run, so the list shows each once (SPEC §6.5).
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the pair or the run does not exist.
    pub fn report_issues(
        &self,
        pair: PairId,
        run: Option<RunId>,
        issues: &[NewIssue],
        now: UnixMillis,
    ) -> Result<()> {
        if issues.is_empty() {
            return Ok(());
        }
        self.write(|tx| {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO sync_issue (pair_id, path, code, side, detail, first_seen_at, last_seen_at, last_run_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7) \
                 ON CONFLICT (pair_id, path, code) DO UPDATE SET side = excluded.side, detail = excluded.detail, \
                 last_seen_at = excluded.last_seen_at, last_run_id = excluded.last_run_id",
            )?;
            for i in issues {
                stmt.execute(params![pair, i.path, i.code, i.side, i.detail, now, run])
                    .map_err(|e| Error::from(e).on("sync_issue"))?;
            }
            Ok(())
        })
    }

    /// Drops the issues of a pair that a run did not meet again: the file
    /// was renamed, removed or filtered. Call it when a run has scanned
    /// the pair completely, after [`Db::report_issues`]. Returns how many
    /// went.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_issues_not_seen_in(&self, pair: PairId, run: RunId) -> Result<u64> {
        self.write(|tx| {
            let n = tx.execute(
                "DELETE FROM sync_issue WHERE pair_id = ?1 AND (last_run_id IS NULL OR last_run_id != ?2)",
                params![pair, run],
            )?;
            Ok(n as u64)
        })
    }

    /// A page of a sync's Issues list, by path.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn issues(&self, sync: SyncId, page: PageRequest) -> Result<Page<SyncIssue>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<SyncIssue> = c
                .prepare_cached(&format!(
                    "SELECT {ISSUE_COLS} \
                     FROM sync_issue WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1) \
                     AND (?2 IS NULL OR id > ?2) ORDER BY id LIMIT ?3"
                ))?
                .query_map(params![sync, page.after, limit + 1], issue_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |i| i.id))
        })
    }

    /// How many issues a sync has.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn issue_count(&self, sync: SyncId) -> Result<u64> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT count(*) FROM sync_issue WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1)",
            )?
            .query_row([sync], |r| r.get(0))?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::LocationSpec;
    use crate::runs::{RunResult, RunTrigger};
    use crate::snapshot::SnapshotChange;
    use crate::syncs::tests::{entry, fixture};

    fn folder(sync: SyncId, pair: Option<PairId>, path: &str) -> NewExclusion {
        NewExclusion {
            sync_id: sync,
            pair_id: pair,
            path: path.into(),
            kind: EntryKind::Folder,
            store_id: None,
            kept_copies: false,
        }
    }

    #[test]
    fn an_exclusion_belongs_to_one_target_or_to_all() {
        let db = Db::open_in_memory().unwrap();
        let (sync, phone) = fixture(&db);
        let server_loc = db
            .create_location(&LocationSpec::device("Server", "/srv"), 1)
            .unwrap();
        let server = db.add_pair(sync.id, server_loc.id, 1).unwrap();

        // The brief's example: all of Drive to the server, and without
        // movies/ to the phone.
        let movies = db
            .add_exclusion(&folder(sync.id, Some(phone.id), "movies"), 10)
            .unwrap();
        let mut junk = folder(sync.id, None, "junk.bin");
        junk.kind = EntryKind::File;
        junk.store_id = Some("id-7".into());
        junk.kept_copies = true;
        let junk = db.add_exclusion(&junk, 11).unwrap();
        assert_eq!(
            (junk.pair_id, junk.store_id.as_deref(), junk.kept_copies),
            (None, Some("id-7"), true)
        );
        assert_eq!(db.exclusion(movies.id).unwrap(), movies);

        let of = |pair| {
            db.exclusions_of_pair(pair)
                .unwrap()
                .into_iter()
                .map(|e| e.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(of(phone.id), ["junk.bin", "movies"]);
        assert_eq!(of(server.id), ["junk.bin"]);
        assert_eq!(db.exclusions(sync.id).unwrap().len(), 2);

        // The same item again is the same row, updated.
        let mut again = folder(sync.id, Some(phone.id), "movies");
        again.kept_copies = true;
        let updated = db.add_exclusion(&again, 99).unwrap();
        assert_eq!(
            (updated.id, updated.kept_copies, updated.created_at),
            (movies.id, true, 10)
        );
        // The same path for every pair is a different exclusion.
        let all = db
            .add_exclusion(&folder(sync.id, None, "movies"), 12)
            .unwrap();
        assert_ne!(all.id, movies.id);

        db.set_exclusion_kept_copies(movies.id, false).unwrap();
        db.move_exclusion(movies.id, "films").unwrap();
        assert_eq!(db.exclusion(movies.id).unwrap().path, "films");
        assert!(matches!(
            db.move_exclusion(junk.id, "movies"),
            Err(Error::Duplicate("exclusion"))
        ));

        db.remove_exclusion(movies.id).unwrap();
        assert!(db.exclusion(movies.id).unwrap_err().is_not_found());
        assert!(db.remove_exclusion(movies.id).unwrap_err().is_not_found());

        // Removing a pair takes its own exclusions and leaves the sync's.
        db.add_exclusion(&folder(sync.id, Some(phone.id), "private"), 13)
            .unwrap();
        db.remove_pair(phone.id, 14).unwrap();
        assert_eq!(
            db.exclusions(sync.id)
                .unwrap()
                .iter()
                .map(|e| e.path.as_str())
                .collect::<Vec<_>>(),
            ["junk.bin", "movies"]
        );
    }

    #[test]
    fn excluding_drops_the_paths_from_the_snapshot() {
        let db = Db::open_in_memory().unwrap();
        let (sync, phone) = fixture(&db);
        let server_loc = db
            .create_location(&LocationSpec::device("Server", "/srv"), 1)
            .unwrap();
        let server = db.add_pair(sync.id, server_loc.id, 1).unwrap();
        for pair in [phone.id, server.id] {
            let rows: Vec<_> = [
                "movies",
                "movies/a.mkv",
                "movies/x/b.mkv",
                "movies.txt",
                "notes.md",
            ]
            .iter()
            .map(|p| SnapshotChange::Put(entry(p, 1)))
            .collect();
            db.apply_snapshot_changes(pair, &rows).unwrap();
        }
        let left = |pair| {
            db.load_snapshot(pair)
                .unwrap()
                .into_iter()
                .map(|e| e.path)
                .collect::<Vec<_>>()
        };

        db.add_exclusion(&folder(sync.id, Some(phone.id), "movies"), 10)
            .unwrap();
        assert_eq!(left(phone.id), ["movies.txt", "notes.md"]);
        assert_eq!(
            left(server.id).len(),
            5,
            "the other target still syncs the folder"
        );

        let mut file = folder(sync.id, None, "notes.md");
        file.kind = EntryKind::File;
        db.add_exclusion(&file, 11).unwrap();
        assert_eq!(left(phone.id), ["movies.txt"]);
        assert_eq!(
            left(server.id),
            ["movies", "movies.txt", "movies/a.mkv", "movies/x/b.mkv"]
        );
    }

    #[test]
    fn an_exclusion_must_name_a_pair_of_its_own_sync() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let hub = db
            .create_location(&LocationSpec::device("H2", "/h2"), 1)
            .unwrap();
        let (other, _) = db
            .create_sync(
                &crate::syncs::SyncSpec::new("o", hub.id, crate::syncs::SyncMode::Mirror),
                &[pair.target_location_id],
                1,
            )
            .unwrap();
        assert!(matches!(
            db.add_exclusion(&folder(other.id, Some(pair.id), "x"), 1),
            Err(Error::Invalid(_))
        ));
        assert!(
            db.add_exclusion(&folder(sync.id, Some(PairId(404)), "x"), 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(matches!(
            db.add_exclusion(&folder(SyncId(404), None, "x"), 1),
            Err(Error::InUse("exclusion"))
        ));
    }

    #[test]
    fn covers_respects_folder_boundaries() {
        let ex = |path: &str, kind| Exclusion {
            id: ExclusionId(1),
            sync_id: SyncId(1),
            pair_id: None,
            path: path.into(),
            kind,
            store_id: None,
            kept_copies: false,
            created_at: 0,
        };
        let movies = ex("movies", EntryKind::Folder);
        assert!(
            movies.covers("movies") && movies.covers("movies/a") && movies.covers("movies/a/b")
        );
        assert!(
            !movies.covers("movies.txt") && !movies.covers("movie") && !movies.covers("my/movies")
        );
        let file = ex("a/b.txt", EntryKind::File);
        assert!(file.covers("a/b.txt") && !file.covers("a/b.txt/c") && !file.covers("a/b.txtx"));
        assert!(ex("", EntryKind::Folder).covers("anything/at/all"));
    }

    #[test]
    fn an_issue_appears_once_however_many_runs_meet_it() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let run = |t| {
            let r = db.start_run(sync.id, RunTrigger::Manual, t).unwrap();
            db.finish_run(r.id, RunResult::DoneWithIssues, None, None, t + 1)
                .unwrap()
                .id
        };
        let (r1, r2) = (run(10), run(20));
        let mut colon = NewIssue::new("a:b.txt", "name_not_allowed");
        colon.side = Some(Side::Hub);
        let link = NewIssue::new("shortcut", "link");
        db.report_issues(pair.id, Some(r1), &[colon.clone(), link.clone()], 10)
            .unwrap();
        colon.detail = Some(":".into());
        db.report_issues(pair.id, Some(r2), &[colon], 20).unwrap();
        db.report_issues(pair.id, Some(r2), &[], 20).unwrap();

        assert_eq!(db.issue_count(sync.id).unwrap(), 2);
        let page = db.issues(sync.id, PageRequest::first(1)).unwrap();
        let first = &page.items[0];
        assert_eq!(
            (first.path.as_str(), first.code.as_str(), first.side),
            ("a:b.txt", "name_not_allowed", Some(Side::Hub))
        );
        assert_eq!(
            (first.first_seen_at, first.last_seen_at, first.last_run_id),
            (10, 20, Some(r2))
        );
        assert_eq!(first.detail.as_deref(), Some(":"));
        let rest = db
            .issues(sync.id, PageRequest::after(page.next.unwrap(), 1))
            .unwrap();
        assert_eq!((rest.items[0].path.as_str(), rest.next), ("shortcut", None));

        // The second run did not meet the link again: it is gone.
        assert_eq!(db.clear_issues_not_seen_in(pair.id, r2).unwrap(), 1);
        assert_eq!(db.issue_count(sync.id).unwrap(), 1);
        assert!(matches!(
            db.report_issues(PairId(404), None, &[link], 1),
            Err(Error::InUse("sync_issue"))
        ));
    }
}
