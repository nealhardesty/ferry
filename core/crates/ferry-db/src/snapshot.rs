//! The snapshot: `snapshot_entry`.
//!
//! The snapshot is the engine's record of how each file looked on each side
//! when it was last synced. Change detection compares each side with its
//! own half of the row and never with the other side (SPEC §6.1).
//!
//! Rows are clustered on `(pair, path)`: a whole pair loads as one range
//! scan in path order, and a folder's subtree is a sub-range.
//!
//! # Paths
//!
//! A path here is the engine's key for the item: relative to the pair's
//! roots, `/`-separated, no leading or trailing slash. The engine decides
//! the Unicode form and letter case of the key (SPEC §6.5); this crate
//! compares bytes.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::Result;
use crate::types::{
    Cols, ContentHash, EntryKind, PairId, SideState, UnixMillis, opt_int, subtree_range,
};

/// One file or folder in a pair's snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotEntry {
    /// The engine's key for the item.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// How the hub's copy looked.
    pub hub: SideState,
    /// How the target's copy looked.
    pub target: SideState,
    /// The content hash, where one was cheap (SPEC §6.1). The content is
    /// the same on both sides at the moment of syncing, so there is one.
    pub hash: Option<ContentHash>,
    /// When the row was written.
    pub synced_at: UnixMillis,
}

impl SnapshotEntry {
    /// A file's row.
    #[must_use]
    pub fn file(
        path: impl Into<String>,
        hub: SideState,
        target: SideState,
        synced_at: UnixMillis,
    ) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::File,
            hub,
            target,
            hash: None,
            synced_at,
        }
    }

    /// A folder's row.
    #[must_use]
    pub fn folder(
        path: impl Into<String>,
        hub: SideState,
        target: SideState,
        synced_at: UnixMillis,
    ) -> Self {
        Self {
            path: path.into(),
            kind: EntryKind::Folder,
            hub,
            target,
            hash: None,
            synced_at,
        }
    }

    /// Adds a content hash.
    #[must_use]
    pub fn with_hash(mut self, hash: ContentHash) -> Self {
        self.hash = Some(hash);
        self
    }
}

/// One change to a pair's snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SnapshotChange {
    /// Write this row, replacing any row with the same path.
    Put(SnapshotEntry),
    /// Remove the row for this path, if there is one. Its descendants stay.
    Forget(String),
    /// Remove the row for this path and every row below it.
    ForgetTree(String),
    /// Re-key the row for `from`, and every row below it, under `to`: a
    /// rename or move applied on both sides (SPEC §6.4). Rows already at
    /// the destination are replaced. The moved rows keep their details; a
    /// following [`SnapshotChange::Put`] corrects any that changed.
    Move {
        /// The old path.
        from: String,
        /// The new path.
        to: String,
    },
}

/// The size of a pair's snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSummary {
    /// Files.
    pub files: u64,
    /// Folders.
    pub folders: u64,
    /// The sum of the hub's file sizes.
    pub bytes: u64,
}

const COLS: &str = "path, kind, hub_size, hub_modified, hub_version, hub_store_id, target_size, target_modified, \
     target_version, target_store_id, hash_kind, hash, synced_at";

fn entry_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SnapshotEntry> {
    let mut c = Cols::new(row);
    Ok(SnapshotEntry {
        path: c.get()?,
        kind: c.get()?,
        hub: c.side()?,
        target: c.side()?,
        hash: c.hash()?,
        synced_at: c.get()?,
    })
}

/// Applies changes to one pair's snapshot, in order, on the caller's
/// transaction.
pub(crate) fn apply_changes(c: &Sqlite, pair: PairId, changes: &[SnapshotChange]) -> Result<()> {
    for change in changes {
        match change {
            SnapshotChange::Put(e) => {
                c.prepare_cached(
                    "INSERT OR REPLACE INTO snapshot_entry (pair_id, path, kind, hub_size, hub_modified, hub_version, \
                     hub_store_id, target_size, target_modified, target_version, target_store_id, hash_kind, hash, \
                     synced_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                )?
                .execute(params![
                    pair,
                    e.path,
                    e.kind,
                    opt_int(e.hub.size)?,
                    e.hub.modified,
                    e.hub.version,
                    e.hub.store_id,
                    opt_int(e.target.size)?,
                    e.target.modified,
                    e.target.version,
                    e.target.store_id,
                    e.hash.as_ref().map(|h| h.kind.as_str()),
                    e.hash.as_ref().map(|h| h.digest.as_slice()),
                    e.synced_at
                ])?;
            }
            SnapshotChange::Forget(path) => {
                c.prepare_cached("DELETE FROM snapshot_entry WHERE pair_id = ?1 AND path = ?2")?
                    .execute(params![pair, path])?;
            }
            SnapshotChange::ForgetTree(path) => forget_tree(c, pair, path)?,
            SnapshotChange::Move { from, to } => {
                if from == to {
                    continue;
                }
                let (lo, hi) = subtree_range(from);
                // Clear the destination first, so a row there that has no
                // counterpart under `from` does not survive the move.
                // (Unless the source is inside the destination: clearing
                // would then remove the rows being moved.)
                if !is_below(from, to) {
                    forget_tree(c, pair, to)?;
                }
                // The moved rows cannot collide with each other, and the
                // destination is empty, unless one path is inside the
                // other; OR REPLACE keeps that case well defined.
                c.prepare_cached(
                    "UPDATE OR REPLACE snapshot_entry SET path = ?3 || substr(path, length(?2) + 1) \
                     WHERE pair_id = ?1 AND (path = ?2 OR (path >= ?4 AND path < ?5))",
                )?
                .execute(params![pair, from, to, lo, hi])?;
            }
        }
    }
    Ok(())
}

/// True when `path` is somewhere below `dir`.
fn is_below(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Removes `path` and everything below it. The root, `""`, is everything.
pub(crate) fn forget_tree(c: &Sqlite, pair: PairId, path: &str) -> Result<()> {
    if path.is_empty() {
        c.prepare_cached("DELETE FROM snapshot_entry WHERE pair_id = ?1")?
            .execute([pair])?;
    } else {
        let (lo, hi) = subtree_range(path);
        c.prepare_cached(
            "DELETE FROM snapshot_entry WHERE pair_id = ?1 AND (path = ?2 OR (path >= ?3 AND path < ?4))",
        )?
        .execute(params![pair, path, lo, hi])?;
    }
    Ok(())
}

/// The snapshot.
impl Db {
    /// A pair's whole snapshot, in path order.
    ///
    /// This is the planner's bulk read. 100,000 rows take a fraction of a
    /// second and some tens of megabytes (the crate's `bench` test prints
    /// the measurement); from asynchronous code call it through
    /// `spawn_blocking`.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn load_snapshot(&self, pair: PairId) -> Result<Vec<SnapshotEntry>> {
        self.read(|c| {
            let n: usize = c
                .prepare_cached("SELECT count(*) FROM snapshot_entry WHERE pair_id = ?1")?
                .query_row([pair], |r| r.get(0))?;
            let mut out = Vec::with_capacity(n);
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 ORDER BY path"
            ))?;
            for row in stmt.query_map([pair], entry_row)? {
                out.push(row?);
            }
            Ok(out)
        })
    }

    /// Calls `visit` for each row of a pair's snapshot, in path order,
    /// without holding them all in memory. The rows are read at one
    /// moment: changes made while visiting are not seen.
    ///
    /// # Errors
    ///
    /// The first error `visit` returns, or a read failure.
    pub fn for_each_snapshot_entry(
        &self,
        pair: PairId,
        mut visit: impl FnMut(SnapshotEntry) -> Result<()>,
    ) -> Result<()> {
        self.read(|c| {
            let mut stmt = c.prepare_cached(&format!(
                "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 ORDER BY path"
            ))?;
            for row in stmt.query_map([pair], entry_row)? {
                visit(row?)?;
            }
            Ok(())
        })
    }

    /// Up to `limit` rows of a pair's snapshot in path order, starting
    /// after the path `after`. Pass the last path of one page to get the
    /// next; an empty result is the end.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_page(
        &self,
        pair: PairId,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<SnapshotEntry>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 AND (?2 IS NULL OR path > ?2) \
                     ORDER BY path LIMIT ?3"
                ))?
                .query_map(params![pair, after, limit.max(1)], entry_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The row for one path, if it is in the snapshot.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_entry(&self, pair: PairId, path: &str) -> Result<Option<SnapshotEntry>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 AND path = ?2"
            ))?
            .query_row(params![pair, path], entry_row)
            .optional()?)
        })
    }

    /// The row for `dir` and every row below it, in path order. `""` is the
    /// whole snapshot.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_subtree(&self, pair: PairId, dir: &str) -> Result<Vec<SnapshotEntry>> {
        if dir.is_empty() {
            return self.load_snapshot(pair);
        }
        let (lo, hi) = subtree_range(dir);
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM snapshot_entry \
                     WHERE pair_id = ?1 AND (path = ?2 OR (path >= ?3 AND path < ?4)) ORDER BY path"
                ))?
                .query_map(params![pair, dir, lo, hi], entry_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The rows directly inside `dir`, in path order: what Browse needs to
    /// mark a folder's files as synced (SPEC §17.2). `""` is the root.
    ///
    /// This reads the folder's whole subtree and keeps the direct children,
    /// so its cost follows the size of the subtree, not of the folder.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_children(&self, pair: PairId, dir: &str) -> Result<Vec<SnapshotEntry>> {
        self.read(|c| {
            let rows = if dir.is_empty() {
                c.prepare_cached(&format!(
                    "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 AND instr(path, '/') = 0 ORDER BY path"
                ))?
                .query_map([pair], entry_row)?
                .collect::<rusqlite::Result<_>>()?
            } else {
                let (lo, hi) = subtree_range(dir);
                c.prepare_cached(&format!(
                    "SELECT {COLS} FROM snapshot_entry WHERE pair_id = ?1 AND path >= ?2 AND path < ?3 \
                     AND instr(substr(path, length(?2) + 1), '/') = 0 ORDER BY path"
                ))?
                .query_map(params![pair, lo, hi], entry_row)?
                .collect::<rusqlite::Result<_>>()?
            };
            Ok(rows)
        })
    }

    /// How many rows a pair's snapshot has.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_count(&self, pair: PairId) -> Result<u64> {
        self.read(|c| {
            Ok(
                c.prepare_cached("SELECT count(*) FROM snapshot_entry WHERE pair_id = ?1")?
                    .query_row([pair], |r| r.get(0))?,
            )
        })
    }

    /// Files, folders and bytes in a pair's snapshot. Reads every row.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn snapshot_summary(&self, pair: PairId) -> Result<SnapshotSummary> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT ifnull(sum(kind = 'file'), 0), ifnull(sum(kind = 'folder'), 0), \
                 ifnull(sum(CASE WHEN kind = 'file' THEN hub_size END), 0) FROM snapshot_entry WHERE pair_id = ?1",
            )?
            .query_row([pair], |r| Ok(SnapshotSummary { files: r.get(0)?, folders: r.get(1)?, bytes: r.get(2)? }))?)
        })
    }

    /// Applies changes to a pair's snapshot in one transaction, in order.
    ///
    /// **This is for changes that moved no bytes**: recording files found
    /// already identical on a first run (SPEC §6.10), and dropping paths
    /// that became filtered (SPEC §6.14). An action that changes a file on
    /// either side is journalled, and its snapshot change goes through
    /// [`Db::complete_item`], which is what makes interruption safe.
    ///
    /// # Errors
    ///
    /// If the database cannot be written. Nothing is applied then.
    pub fn apply_snapshot_changes(&self, pair: PairId, changes: &[SnapshotChange]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.write(|tx| apply_changes(tx, pair, changes).map_err(|e| e.on("snapshot_entry")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;
    use crate::syncs::tests::{entry, fixture};

    fn paths(rows: &[SnapshotEntry]) -> Vec<&str> {
        rows.iter().map(|e| e.path.as_str()).collect()
    }

    fn put_all(db: &Db, pair: PairId, all: &[&str]) {
        let changes: Vec<_> = all
            .iter()
            .map(|p| SnapshotChange::Put(entry(p, 3)))
            .collect();
        db.apply_snapshot_changes(pair, &changes).unwrap();
    }

    #[test]
    fn every_field_round_trips() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let full = SnapshotEntry {
            path: "docs/résumé (final).pdf".into(),
            kind: EntryKind::File,
            hub: SideState {
                size: Some(i64::MAX as u64),
                modified: Some(-5),
                version: Some("\"etag-1\"".into()),
                store_id: Some("inode:42".into()),
            },
            target: SideState {
                size: Some(0),
                modified: None,
                version: None,
                store_id: None,
            },
            hash: Some(ContentHash {
                kind: "md5".into(),
                digest: vec![0, 1, 254, 255],
            }),
            synced_at: 77,
        };
        let folder = SnapshotEntry::folder(
            "docs",
            SideState::default(),
            SideState::default().with_store_id("d1"),
            78,
        );
        db.apply_snapshot_changes(
            pair.id,
            &[
                SnapshotChange::Put(full.clone()),
                SnapshotChange::Put(folder.clone()),
            ],
        )
        .unwrap();
        assert_eq!(
            db.snapshot_entry(pair.id, &full.path).unwrap(),
            Some(full.clone())
        );
        assert_eq!(
            db.snapshot_entry(pair.id, "docs").unwrap(),
            Some(folder.clone())
        );
        assert_eq!(db.snapshot_entry(pair.id, "absent").unwrap(), None);
        assert_eq!(db.load_snapshot(pair.id).unwrap(), vec![folder, full]);

        let too_big =
            SnapshotEntry::file("big", SideState::file(u64::MAX, 0), SideState::default(), 1);
        assert!(matches!(
            db.apply_snapshot_changes(
                pair.id,
                &[
                    SnapshotChange::Put(entry("ok", 1)),
                    SnapshotChange::Put(too_big)
                ]
            ),
            Err(Error::Unstorable(_))
        ));
        assert_eq!(
            db.snapshot_entry(pair.id, "ok").unwrap(),
            None,
            "a failed batch applies nothing"
        );
    }

    #[test]
    fn put_replaces_and_snapshots_are_per_pair() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let other_loc = db
            .create_location(&crate::locations::LocationSpec::device("O", "/o"), 1)
            .unwrap();
        let other = db.add_pair(sync.id, other_loc.id, 1).unwrap();
        put_all(&db, pair.id, &["a", "b"]);
        put_all(&db, other.id, &["a"]);
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("a", 99))])
            .unwrap();
        assert_eq!(
            db.snapshot_entry(pair.id, "a").unwrap().unwrap().hub.size,
            Some(99)
        );
        assert_eq!(
            db.snapshot_entry(other.id, "a").unwrap().unwrap().hub.size,
            Some(3)
        );
        assert_eq!(
            (
                db.snapshot_count(pair.id).unwrap(),
                db.snapshot_count(other.id).unwrap()
            ),
            (2, 1)
        );
        assert!(matches!(
            db.apply_snapshot_changes(PairId(404), &[SnapshotChange::Put(entry("a", 1))]),
            Err(Error::InUse("snapshot_entry"))
        ));
    }

    #[test]
    fn subtrees_and_children_follow_path_boundaries() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        put_all(
            &db,
            pair.id,
            &[
                "a", "a/b", "a/b/c", "a/b/d/e", "a/bc", "a.txt", "a0", "top", "z/y",
            ],
        );
        db.apply_snapshot_changes(
            pair.id,
            &[SnapshotChange::Put(SnapshotEntry::folder(
                "a/b/d",
                SideState::default(),
                SideState::default(),
                1,
            ))],
        )
        .unwrap();

        assert_eq!(
            paths(&db.snapshot_subtree(pair.id, "a/b").unwrap()),
            ["a/b", "a/b/c", "a/b/d", "a/b/d/e"]
        );
        assert_eq!(
            paths(&db.snapshot_subtree(pair.id, "a").unwrap()),
            ["a", "a/b", "a/b/c", "a/b/d", "a/b/d/e", "a/bc"]
        );
        assert_eq!(db.snapshot_subtree(pair.id, "").unwrap().len(), 10);
        assert!(db.snapshot_subtree(pair.id, "nope").unwrap().is_empty());

        assert_eq!(
            paths(&db.snapshot_children(pair.id, "a/b").unwrap()),
            ["a/b/c", "a/b/d"]
        );
        assert_eq!(
            paths(&db.snapshot_children(pair.id, "a").unwrap()),
            ["a/b", "a/bc"]
        );
        assert_eq!(
            paths(&db.snapshot_children(pair.id, "").unwrap()),
            ["a", "a.txt", "a0", "top"]
        );

        let s = db.snapshot_summary(pair.id).unwrap();
        assert_eq!((s.files, s.folders, s.bytes), (9, 1, 27));
        assert_eq!(
            db.snapshot_summary(PairId(404)).unwrap(),
            SnapshotSummary::default()
        );
    }

    #[test]
    fn forget_removes_one_row_and_forget_tree_a_subtree() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        put_all(&db, pair.id, &["a", "a/b", "a/b/c", "a/bc", "ab"]);
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::Forget("a".into())])
            .unwrap();
        assert_eq!(
            paths(&db.load_snapshot(pair.id).unwrap()),
            ["a/b", "a/b/c", "a/bc", "ab"]
        );
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::ForgetTree("a/b".into())])
            .unwrap();
        assert_eq!(paths(&db.load_snapshot(pair.id).unwrap()), ["a/bc", "ab"]);
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::Forget("absent".into())])
            .unwrap();
        db.apply_snapshot_changes(pair.id, &[SnapshotChange::ForgetTree(String::new())])
            .unwrap();
        assert_eq!(db.snapshot_count(pair.id).unwrap(), 0);
    }

    #[test]
    fn move_rekeys_a_file_or_a_whole_folder() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        put_all(
            &db,
            pair.id,
            &["old", "old/x", "old/sub/y", "older", "new/stale", "ünï/ø"],
        );
        db.apply_snapshot_changes(
            pair.id,
            &[SnapshotChange::Move {
                from: "old".into(),
                to: "new".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            paths(&db.load_snapshot(pair.id).unwrap()),
            ["new", "new/sub/y", "new/x", "older", "ünï/ø"]
        );

        // Multi-byte names: the prefix is cut by characters, not bytes.
        db.apply_snapshot_changes(
            pair.id,
            &[SnapshotChange::Move {
                from: "ünï".into(),
                to: "é/ü".into(),
            }],
        )
        .unwrap();
        assert!(db.snapshot_entry(pair.id, "é/ü/ø").unwrap().is_some());

        // A move in order with a correction to the moved row.
        db.apply_snapshot_changes(
            pair.id,
            &[
                SnapshotChange::Move {
                    from: "older".into(),
                    to: "newer".into(),
                },
                SnapshotChange::Put(entry("newer", 500)),
                SnapshotChange::Move {
                    from: "newer".into(),
                    to: "newer".into(),
                },
            ],
        )
        .unwrap();
        assert_eq!(
            db.snapshot_entry(pair.id, "newer")
                .unwrap()
                .unwrap()
                .hub
                .size,
            Some(500)
        );
        assert_eq!(db.snapshot_entry(pair.id, "older").unwrap(), None);

        // Into its own subtree: every row ends up under the new prefix.
        db.apply_snapshot_changes(
            pair.id,
            &[SnapshotChange::Move {
                from: "new".into(),
                to: "new/deeper".into(),
            }],
        )
        .unwrap();
        assert_eq!(
            paths(&db.snapshot_subtree(pair.id, "new").unwrap()),
            ["new/deeper", "new/deeper/sub/y", "new/deeper/x"]
        );
    }

    #[test]
    fn pages_and_visits_walk_in_path_order() {
        let db = Db::open_in_memory().unwrap();
        let (_, pair) = fixture(&db);
        let names: Vec<String> = (0..25).map(|i| format!("f{i:02}")).collect();
        put_all(
            &db,
            pair.id,
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        );

        let mut seen = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = db.snapshot_page(pair.id, after.as_deref(), 10).unwrap();
            let Some(last) = page.last() else { break };
            after = Some(last.path.clone());
            seen.extend(page.into_iter().map(|e| e.path));
        }
        assert_eq!(seen, names);

        let mut visited = 0;
        db.for_each_snapshot_entry(pair.id, |e| {
            assert_eq!(e.path, names[visited]);
            visited += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(visited, 25);

        let stopped = db.for_each_snapshot_entry(pair.id, |_| Err(Error::Invalid("stop")));
        assert!(matches!(stopped, Err(Error::Invalid("stop"))));
    }
}
