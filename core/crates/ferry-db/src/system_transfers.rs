//! Files handed to the system to transfer: `system_transfer`
//! (migration 5, ARCHITECTURE §9.4).
//!
//! The one rule that matters is in [`Db::end_system_transfer`]: a
//! transfer ends once, and the snapshot row that says the file is now in
//! step is written in the same transaction as the state that says so.
//! Told twice that a transfer finished, the second telling changes
//! nothing.

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::Result;
use crate::snapshot::{SnapshotChange, apply_changes};
use crate::types::{PairId, Side, SyncId, SystemTransferId, UnixMillis, text_enum};

text_enum!(
    /// Where a system transfer stands.
    SystemTransferState {
        /// Recorded; the system has not been given it yet.
        Prepared => "prepared",
        /// In the system's hands.
        Handed => "handed",
        /// Arrived, verified, and recorded in the snapshot.
        Done => "done",
        /// Did not arrive, or what arrived could not be verified.
        Failed => "failed",
        /// Taken back before it ended.
        Withdrawn => "withdrawn",
    }
);

impl SystemTransferState {
    /// Whether nothing more will happen to it.
    #[must_use]
    pub const fn is_ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Withdrawn)
    }
}

/// A file to hand over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSystemTransfer {
    /// The sync it belongs to.
    pub sync_id: SyncId,
    /// The pair.
    pub pair_id: PairId,
    /// The path as the snapshot keys it.
    pub snapshot_key: String,
    /// Where the file is read from, on the side that is not `to_side`.
    pub source_path: String,
    /// Where it goes.
    pub dest_path: String,
    /// The side written to.
    pub to_side: Side,
    /// Its size.
    pub size: u64,
    /// The source's modified time as planned.
    pub source_modified: Option<UnixMillis>,
    /// The source's version tag as planned.
    pub source_version: Option<String>,
    /// When the request stops working.
    pub good_until: UnixMillis,
}

/// One row of `system_transfer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemTransfer {
    /// Its ID.
    pub id: SystemTransferId,
    /// The sync it belongs to.
    pub sync_id: SyncId,
    /// The pair.
    pub pair_id: PairId,
    /// The path as the snapshot keys it.
    pub snapshot_key: String,
    /// Where the file is read from.
    pub source_path: String,
    /// Where it goes.
    pub dest_path: String,
    /// The side written to.
    pub to_side: Side,
    /// Its size.
    pub size: u64,
    /// The source's modified time as planned.
    pub source_modified: Option<UnixMillis>,
    /// The source's version tag as planned.
    pub source_version: Option<String>,
    /// Where it stands.
    pub state: SystemTransferState,
    /// Bytes the system last reported moved.
    pub bytes_done: u64,
    /// Why it failed or was withdrawn.
    pub error_code: Option<String>,
    /// When the request stops working.
    pub good_until: UnixMillis,
    /// When it was recorded.
    pub created_at: UnixMillis,
    /// When it ended.
    pub finished_at: Option<UnixMillis>,
}

const COLUMNS: &str = "id, sync_id, pair_id, snapshot_key, source_path, dest_path, to_side, size, \
     source_modified, source_version, state, bytes_done, error_code, good_until, created_at, finished_at";

fn from_row(r: &Row<'_>) -> rusqlite::Result<SystemTransfer> {
    Ok(SystemTransfer {
        id: r.get(0)?,
        sync_id: r.get(1)?,
        pair_id: r.get(2)?,
        snapshot_key: r.get(3)?,
        source_path: r.get(4)?,
        dest_path: r.get(5)?,
        to_side: r.get(6)?,
        size: r.get(7)?,
        source_modified: r.get(8)?,
        source_version: r.get(9)?,
        state: r.get(10)?,
        bytes_done: r.get(11)?,
        error_code: r.get(12)?,
        good_until: r.get(13)?,
        created_at: r.get(14)?,
        finished_at: r.get(15)?,
    })
}

impl Db {
    /// Records a file about to be handed over. `None` when the file
    /// already has a transfer that has not ended: one file is in the
    /// system's hands once.
    ///
    /// # Errors
    ///
    /// If the sync or pair does not exist, or the database cannot be
    /// written.
    pub fn create_system_transfer(
        &self,
        new: &NewSystemTransfer,
        now: UnixMillis,
    ) -> Result<Option<SystemTransfer>> {
        self.write(|tx| {
            let made = tx
                .prepare_cached(
                    "INSERT OR IGNORE INTO system_transfer (sync_id, pair_id, snapshot_key, source_path, \
                     dest_path, to_side, size, source_modified, source_version, good_until, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                )?
                .execute(params![
                    new.sync_id,
                    new.pair_id,
                    new.snapshot_key,
                    new.source_path,
                    new.dest_path,
                    new.to_side,
                    new.size,
                    new.source_modified,
                    new.source_version,
                    new.good_until,
                    now,
                ])
                .map_err(|e| crate::error::Error::from(e).on("system_transfer"))?;
            if made == 0 {
                return Ok(None);
            }
            let id = tx.last_insert_rowid();
            Ok(Some(tx.query_row(
                &format!("SELECT {COLUMNS} FROM system_transfer WHERE id = ?1"),
                [id],
                from_row,
            )?))
        })
    }

    /// One transfer.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is none with this ID.
    pub fn system_transfer(&self, id: SystemTransferId) -> Result<SystemTransfer> {
        self.read(|c| {
            c.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM system_transfer WHERE id = ?1"
            ))?
            .query_row([id], from_row)
            .optional()?
            .ok_or_else(|| crate::error::Error::not_found("system_transfer", id))
        })
    }

    /// The transfers of a sync, or of every sync, newest first; with
    /// `live` only those that have not ended.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn system_transfers(
        &self,
        sync: Option<SyncId>,
        live: bool,
    ) -> Result<Vec<SystemTransfer>> {
        self.read(|c| {
            let mut statement = c.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM system_transfer \
                 WHERE (?1 IS NULL OR sync_id = ?1) AND (?2 = 0 OR state IN ('prepared', 'handed')) \
                 ORDER BY id DESC LIMIT 1000"
            ))?;
            let rows = statement.query_map(params![sync, live], from_row)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Marks a prepared transfer as in the system's hands. `false` when
    /// it was not waiting to be.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn hand_system_transfer(&self, id: SystemTransferId) -> Result<bool> {
        self.write(|tx| {
            Ok(tx
                .prepare_cached(
                    "UPDATE system_transfer SET state = 'handed' WHERE id = ?1 AND state = 'prepared'",
                )?
                .execute([id])?
                == 1)
        })
    }

    /// Notes how far a transfer in the system's hands has got. Ignored
    /// for one that has ended.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn note_system_transfer_progress(&self, id: SystemTransferId, bytes: u64) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached(
                "UPDATE system_transfer SET bytes_done = ?2 WHERE id = ?1 AND state = 'handed'",
            )?
            .execute(params![id, bytes])?;
            Ok(())
        })
    }

    /// Ends a transfer, once. With `snapshot`, the rows that record the
    /// file as in step are written in the same transaction, so there is
    /// no moment at which the transfer is done and the snapshot does not
    /// say so, or the reverse.
    ///
    /// Returns `false`, having changed nothing, when the transfer had
    /// already ended: whoever ended it first is the one whose ending
    /// stands.
    ///
    /// `false` too when `state` is not an ending.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn end_system_transfer(
        &self,
        id: SystemTransferId,
        state: SystemTransferState,
        error_code: Option<&str>,
        snapshot: Option<(PairId, &[SnapshotChange])>,
        now: UnixMillis,
    ) -> Result<bool> {
        if !state.is_ended() {
            return Ok(false);
        }
        self.write(|tx| {
            let ended = tx
                .prepare_cached(
                    "UPDATE system_transfer SET state = ?2, error_code = ?3, finished_at = ?4, \
                     bytes_done = CASE WHEN ?2 = 'done' THEN size ELSE bytes_done END \
                     WHERE id = ?1 AND state IN ('prepared', 'handed')",
                )?
                .execute(params![id, state, error_code, now])?
                == 1;
            if ended && let Some((pair, changes)) = snapshot {
                apply_changes(tx, pair, changes).map_err(|e| e.on("snapshot_entry"))?;
            }
            Ok(ended)
        })
    }

    /// Removes ended transfers that ended before `before`. Returns how
    /// many.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn prune_system_transfers(&self, before: UnixMillis) -> Result<u64> {
        self.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM system_transfer WHERE state NOT IN ('prepared', 'handed') AND finished_at < ?1",
                [before],
            )? as u64)
        })
    }
}

/// Removes ended transfers that ended before `before`, inside a
/// transaction of the caller's (retention).
pub(crate) fn prune(c: &rusqlite::Connection, before: UnixMillis) -> Result<u64> {
    Ok(c.execute(
        "DELETE FROM system_transfer WHERE state NOT IN ('prepared', 'handed') AND finished_at < ?1",
        [before],
    )? as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syncs::tests::{entry, fixture};

    fn new(db: &Db) -> (NewSystemTransfer, PairId) {
        let (sync, pair) = fixture(db);
        (
            NewSystemTransfer {
                sync_id: sync.id,
                pair_id: pair.id,
                snapshot_key: "a/b.bin".into(),
                source_path: "a/b.bin".into(),
                dest_path: "a/b.bin".into(),
                to_side: Side::Target,
                size: 3,
                source_modified: Some(77),
                source_version: None,
                good_until: 10_000,
            },
            pair.id,
        )
    }

    #[test]
    fn one_file_is_handed_over_once_and_ends_once() {
        let db = Db::open_in_memory().unwrap();
        let (new, pair) = new(&db);
        let first = db.create_system_transfer(&new, 100).unwrap().unwrap();
        assert_eq!(first.state, SystemTransferState::Prepared);
        assert_eq!(
            (first.size, first.source_modified, first.created_at),
            (3, Some(77), 100)
        );
        // The same file again, while the first has not ended: no.
        assert_eq!(db.create_system_transfer(&new, 101).unwrap(), None);

        assert!(db.hand_system_transfer(first.id).unwrap());
        assert!(!db.hand_system_transfer(first.id).unwrap());
        db.note_system_transfer_progress(first.id, 2).unwrap();
        assert_eq!(db.system_transfer(first.id).unwrap().bytes_done, 2);
        assert_eq!(
            db.system_transfers(Some(new.sync_id), true).unwrap().len(),
            1
        );

        // Done, with its snapshot row, together.
        let row = [SnapshotChange::Put(entry("a/b.bin", 3))];
        assert!(db.load_snapshot(pair).unwrap().is_empty());
        assert!(
            db.end_system_transfer(
                first.id,
                SystemTransferState::Done,
                None,
                Some((pair, &row)),
                200
            )
            .unwrap()
        );
        let done = db.system_transfer(first.id).unwrap();
        assert_eq!(
            (done.state, done.bytes_done, done.finished_at),
            (SystemTransferState::Done, 3, Some(200))
        );
        assert_eq!(db.load_snapshot(pair).unwrap().len(), 1);

        // Told again, as failed this time, with another snapshot row:
        // nothing changes, the row included.
        let other = [SnapshotChange::Put(entry("other.bin", 9))];
        assert!(
            !db.end_system_transfer(
                first.id,
                SystemTransferState::Failed,
                Some("late"),
                Some((pair, &other)),
                300
            )
            .unwrap()
        );
        assert_eq!(db.system_transfer(first.id).unwrap(), done);
        assert_eq!(db.load_snapshot(pair).unwrap().len(), 1);
        db.note_system_transfer_progress(first.id, 1).unwrap();
        assert_eq!(db.system_transfer(first.id).unwrap().bytes_done, 3);

        // Ended, the file may be handed over again.
        let second = db.create_system_transfer(&new, 400).unwrap().unwrap();
        assert!(
            db.end_system_transfer(
                second.id,
                SystemTransferState::Withdrawn,
                Some("run_starting"),
                None,
                500
            )
            .unwrap()
        );
        assert!(db.system_transfers(None, true).unwrap().is_empty());
        assert_eq!(db.system_transfers(None, false).unwrap().len(), 2);
        // Not an ending.
        assert!(
            !db.end_system_transfer(second.id, SystemTransferState::Handed, None, None, 600)
                .unwrap()
        );

        assert_eq!(db.prune_system_transfers(450).unwrap(), 1);
        assert_eq!(db.system_transfers(None, false).unwrap().len(), 1);
        // And they go with their sync.
        db.delete_sync(new.sync_id).unwrap();
        assert!(db.system_transfers(None, false).unwrap().is_empty());
    }
}
