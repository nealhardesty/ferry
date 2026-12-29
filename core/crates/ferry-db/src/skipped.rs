//! Folders skipped by a `.syncignore` file: `skipped_folder` (SPEC §6.14,
//! §6.15).
//!
//! The file in the folder is what skips it. A row here is what the last
//! plan of a pair found, or what the user has just asked for; it is read
//! where asking the stores would cost too much, and it is how a folder that
//! was deleted together with its file is told from one that never had any.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{Error, Result};
use crate::snapshot::forget_tree;
use crate::types::{Cols, PairId, Side, SyncId, UnixMillis};

/// A folder a pair skips, and whose file says so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFolder {
    /// The side the file is on.
    pub side: Side,
    /// The folder, as that side spells it. `""` is the side's top.
    pub path: String,
    /// The folder is not on that side any more, and its file with it.
    pub gone: bool,
}

/// A [`SkippedFolder`] with the pair it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedFolderRow {
    /// The pair.
    pub pair_id: PairId,
    /// The folder.
    pub folder: SkippedFolder,
    /// When it was first known to be skipped.
    pub since: UnixMillis,
}

const COLS: &str = "pair_id, side, path, gone, since";

fn skipped_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SkippedFolderRow> {
    let mut c = Cols::new(row);
    Ok(SkippedFolderRow {
        pair_id: c.get()?,
        folder: SkippedFolder {
            side: c.get()?,
            path: c.get()?,
            gone: c.get()?,
        },
        since: c.get()?,
    })
}

fn put(
    tx: &rusqlite::Connection,
    pair: PairId,
    folder: &SkippedFolder,
    now: UnixMillis,
) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO skipped_folder (pair_id, side, path, gone, since) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (pair_id, side, path) DO UPDATE SET gone = excluded.gone",
    )?
    .execute(params![pair, folder.side, folder.path, folder.gone, now])
    .map_err(|e| Error::from(e).on("skipped_folder"))?;
    Ok(())
}

impl Db {
    /// The folders a pair is known to skip, by path.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn skipped_folders_of_pair(&self, pair: PairId) -> Result<Vec<SkippedFolder>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM skipped_folder WHERE pair_id = ?1 ORDER BY path, side"
                ))?
                .query_map([pair], |row| Ok(skipped_row(row)?.folder))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The folders every pair of a sync is known to skip, by path.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn skipped_folders(&self, sync: SyncId) -> Result<Vec<SkippedFolderRow>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM skipped_folder \
                     WHERE pair_id IN (SELECT id FROM sync_pair WHERE sync_id = ?1) \
                     ORDER BY path, side, pair_id"
                ))?
                .query_map([sync], skipped_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Records what a plan found: `found` is skipped, and `dropped`, unless
    /// it is among them, is not any more. A row that is in neither stays:
    /// it was written after the plan was begun.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the pair does not exist.
    pub fn set_skipped_folders(
        &self,
        pair: PairId,
        found: &[SkippedFolder],
        dropped: &[SkippedFolder],
        now: UnixMillis,
    ) -> Result<()> {
        if found.is_empty() && dropped.is_empty() {
            return Ok(());
        }
        self.write(|tx| {
            for folder in found {
                put(tx, pair, folder, now)?;
            }
            for old in dropped {
                if !found
                    .iter()
                    .any(|new| new.side == old.side && new.path == old.path)
                {
                    tx.prepare_cached(
                        "DELETE FROM skipped_folder WHERE pair_id = ?1 AND side = ?2 AND path = ?3",
                    )?
                    .execute(params![pair, old.side, old.path])?;
                }
            }
            Ok(())
        })
    }

    /// Records that a folder has just been skipped.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the pair does not exist.
    pub fn note_skipped_folder(
        &self,
        pair: PairId,
        side: Side,
        path: &str,
        now: UnixMillis,
    ) -> Result<()> {
        let folder = SkippedFolder {
            side,
            path: path.to_owned(),
            gone: false,
        };
        self.write(|tx| put(tx, pair, &folder, now))
    }

    /// Folders are synced again. Their rows go, and **in the same
    /// transaction** everything the snapshot says of what is in them: it is
    /// older than the time they were skipped, and a file that was deleted
    /// meanwhile must not be taken for one to delete on the other side
    /// (SPEC §6.15: resuming is a first run for the folder).
    ///
    /// Each folder is its row and the key the snapshot has for it.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn resume_skipped_folders(
        &self,
        pair: PairId,
        folders: &[(SkippedFolder, String)],
    ) -> Result<()> {
        self.write(|tx| {
            for (folder, key) in folders {
                tx.prepare_cached(
                    "DELETE FROM skipped_folder WHERE pair_id = ?1 AND side = ?2 AND path = ?3",
                )?
                .execute(params![pair, folder.side, folder.path])?;
                forget_tree(tx, pair, key)?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{SnapshotChange, SnapshotEntry};
    use crate::syncs::tests::fixture;
    use crate::types::SideState;

    fn folder(side: Side, path: &str) -> SkippedFolder {
        SkippedFolder {
            side,
            path: path.to_owned(),
            gone: false,
        }
    }

    #[test]
    fn spec_6_15_what_a_plan_found_replaces_what_the_last_one_did() {
        let db = Db::open_in_memory().unwrap();
        let (sync, pair) = fixture(&db);
        let pair = pair.id;
        let (a, b) = (folder(Side::Hub, "a"), folder(Side::Target, "b"));
        db.set_skipped_folders(pair, &[a.clone(), b.clone()], &[], 5)
            .unwrap();
        db.note_skipped_folder(pair, Side::Hub, "just now", 6)
            .unwrap();
        let gone = SkippedFolder {
            gone: true,
            ..b.clone()
        };
        db.set_skipped_folders(pair, std::slice::from_ref(&gone), &[a, b], 9)
            .unwrap();
        assert_eq!(
            db.skipped_folders_of_pair(pair).unwrap(),
            [gone, folder(Side::Hub, "just now")],
            "what was asked for after the plan began stays"
        );
        let rows = db.skipped_folders(sync.id).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].since, 5, "since it was first known");
    }

    #[test]
    fn spec_6_15_resuming_a_folder_forgets_what_the_snapshot_says_of_it() {
        let db = Db::open_in_memory().unwrap();
        let pair = fixture(&db).1.id;
        let row = |path: &str| {
            SnapshotChange::Put(SnapshotEntry::file(
                path,
                SideState::default(),
                SideState::default(),
                1,
            ))
        };
        db.apply_snapshot_changes(pair, &[row("d/x"), row("d/e/y"), row("dx"), row("z")])
            .unwrap();
        db.note_skipped_folder(pair, Side::Target, "D", 2).unwrap();
        db.resume_skipped_folders(pair, &[(folder(Side::Target, "D"), "d".to_owned())])
            .unwrap();
        assert!(db.skipped_folders_of_pair(pair).unwrap().is_empty());
        let left: Vec<String> = db
            .load_snapshot(pair)
            .unwrap()
            .into_iter()
            .map(|row| row.path)
            .collect();
        assert_eq!(left, ["dx", "z"]);
    }
}
