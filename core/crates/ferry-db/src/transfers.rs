//! The manual queue's records: `transfer`.
//!
//! Everything the user does by hand in Browse runs through one queue
//! (SPEC §9.2). A row here is one job in the Transfers sheet. It is what
//! lets a job interrupted by the app closing show as interrupted and be
//! resumed; the files already copied are found again by comparing sizes
//! and times, not from this table.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{
    AsJson, Cols, LocationId, Page, PageRequest, TransferId, UnixMillis, opt_int, text_enum,
};

text_enum!(
    /// What a job does (SPEC §9.1).
    TransferKind {
        /// Copy.
        Copy => "copy",
        /// Move: copy, verify, then delete each source.
        Move => "move",
        /// Delete.
        Delete => "delete",
        /// Create a zip beside the selection.
        Compress => "compress",
        /// Extract a zip into a new folder.
        Extract => "extract",
        /// Compare two folders by content. Changes nothing.
        Verify => "verify",
        /// Download a remote file to a working copy for opening (SPEC §9.3).
        Download => "download",
        /// Upload an edited working copy.
        Upload => "upload",
    }
);

text_enum!(
    /// Where a job is in its life.
    TransferState {
        /// Waiting its turn: two jobs run at once.
        Queued => "queued",
        /// Running.
        Running => "running",
        /// Paused by the user.
        Paused => "paused",
        /// Cut short by the app closing. Can be resumed.
        Interrupted => "interrupted",
        /// Finished.
        Done => "done",
        /// Gave up, with an error.
        Failed => "failed",
        /// Cancelled by the user.
        Cancelled => "cancelled",
    }
);

impl TransferState {
    /// True once the job will do nothing more.
    #[must_use]
    pub const fn is_finished(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

text_enum!(
    /// What a job does when a name is already taken (SPEC §9.2).
    ClashPolicy {
        /// Ask, once.
        Ask => "ask",
        /// Replace the file that is there.
        Replace => "replace",
        /// Keep both, under a numbered name.
        KeepBoth => "keep_both",
        /// Skip the file.
        Skip => "skip",
    }
);

/// A job to queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTransfer {
    /// What it does.
    pub kind: TransferKind,
    /// Where the selection is.
    pub source_location: Option<LocationId>,
    /// The selected paths.
    pub source_paths: Vec<String>,
    /// Where it goes. `None` for a delete.
    pub dest_location: Option<LocationId>,
    /// The folder, or the file name, it goes to.
    pub dest_path: Option<String>,
    /// What to do on a name clash.
    pub clash: ClashPolicy,
    /// The bytes to move, once counted.
    pub bytes_total: Option<u64>,
    /// The files to handle, once counted.
    pub files_total: Option<u64>,
}

impl NewTransfer {
    /// A job on a selection, with nowhere to go yet and nothing counted.
    #[must_use]
    pub fn new(kind: TransferKind, source: LocationId, paths: Vec<String>) -> Self {
        Self {
            kind,
            source_location: Some(source),
            source_paths: paths,
            dest_location: None,
            dest_path: None,
            clash: ClashPolicy::Ask,
            bytes_total: None,
            files_total: None,
        }
    }

    /// Sets the destination.
    #[must_use]
    pub fn to(mut self, location: LocationId, path: impl Into<String>) -> Self {
        self.dest_location = Some(location);
        self.dest_path = Some(path.into());
        self
    }
}

/// A job in the transfer queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    /// The row.
    pub id: TransferId,
    /// What it does.
    pub kind: TransferKind,
    /// Where the selection is.
    pub source_location: Option<LocationId>,
    /// The selected paths.
    pub source_paths: Vec<String>,
    /// Where it goes.
    pub dest_location: Option<LocationId>,
    /// The folder, or the file name, it goes to.
    pub dest_path: Option<String>,
    /// Where it is in its life.
    pub state: TransferState,
    /// What it does on a name clash.
    pub clash: ClashPolicy,
    /// Bytes moved so far.
    pub bytes_done: u64,
    /// Bytes to move, once counted.
    pub bytes_total: Option<u64>,
    /// Files handled so far.
    pub files_done: u64,
    /// Files to handle, once counted.
    pub files_total: Option<u64>,
    /// Why it failed, as a code.
    pub error_code: Option<String>,
    /// The path it failed on.
    pub error_path: Option<String>,
    /// When it was queued.
    pub created_at: UnixMillis,
    /// When it first ran.
    pub started_at: Option<UnixMillis>,
    /// When it finished.
    pub finished_at: Option<UnixMillis>,
}

const COLS: &str = "id, kind, source_location, source_paths, dest_location, dest_path, state, clash, bytes_done, \
     bytes_total, files_done, files_total, error_code, error_path, created_at, started_at, finished_at";

fn transfer_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Transfer> {
    let mut c = Cols::new(row);
    Ok(Transfer {
        id: c.get()?,
        kind: c.get()?,
        source_location: c.get()?,
        source_paths: c.json()?,
        dest_location: c.get()?,
        dest_path: c.get()?,
        state: c.get()?,
        clash: c.get()?,
        bytes_done: c.get()?,
        bytes_total: c.get()?,
        files_done: c.get()?,
        files_total: c.get()?,
        error_code: c.get()?,
        error_path: c.get()?,
        created_at: c.get()?,
        started_at: c.get()?,
        finished_at: c.get()?,
    })
}

fn get_transfer(c: &Sqlite, id: TransferId) -> Result<Transfer> {
    c.prepare_cached(&format!("SELECT {COLS} FROM transfer WHERE id = ?1"))?
        .query_row([id], transfer_row)
        .optional()?
        .ok_or_else(|| Error::not_found("transfer", id))
}

/// Transfers.
impl Db {
    /// Adds a job to the end of the queue.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if a location does not exist.
    pub fn enqueue_transfer(&self, new: &NewTransfer, now: UnixMillis) -> Result<Transfer> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO transfer (kind, source_location, source_paths, dest_location, dest_path, clash, \
                 bytes_total, files_total, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    new.kind,
                    new.source_location,
                    AsJson(&new.source_paths),
                    new.dest_location,
                    new.dest_path,
                    new.clash,
                    opt_int(new.bytes_total)?,
                    opt_int(new.files_total)?,
                    now
                ],
            )
            .map_err(|e| Error::from(e).on("transfer"))?;
            get_transfer(tx, TransferId(tx.last_insert_rowid()))
        })
    }

    /// One job.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn transfer(&self, id: TransferId) -> Result<Transfer> {
        self.read(|c| get_transfer(c, id))
    }

    /// A page of every job, newest first: the Transfers sheet.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn transfers(&self, page: PageRequest) -> Result<Page<Transfer>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<Transfer> = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM transfer WHERE (?1 IS NULL OR id < ?1) ORDER BY id DESC LIMIT ?2"
                ))?
                .query_map(params![page.after, limit + 1], transfer_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |t| t.id.0))
        })
    }

    /// Every job that is not finished, oldest first: queued, running,
    /// paused or interrupted.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn unfinished_transfers(&self) -> Result<Vec<Transfer>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM transfer WHERE state IN ('queued', 'running', 'paused', 'interrupted') ORDER BY id"
                ))?
                .query_map([], transfer_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Every job that reads from or writes to one of `locations` and may
    /// still do something, by itself or when it is resumed: all but the done
    /// and the cancelled, oldest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn open_transfers_on(&self, locations: &[LocationId]) -> Result<Vec<Transfer>> {
        self.read(|c| {
            let rows: Vec<Transfer> = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM transfer WHERE state NOT IN ('done', 'cancelled') ORDER BY id"
                ))?
                .query_map([], transfer_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows
                .into_iter()
                .filter(|row| row.is_on(locations))
                .collect())
        })
    }

    /// The queued job that has waited longest, if any.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn next_queued_transfer(&self) -> Result<Option<Transfer>> {
        self.read(|c| {
            Ok(c.prepare_cached(&format!(
                "SELECT {COLS} FROM transfer WHERE state = 'queued' ORDER BY id LIMIT 1"
            ))?
            .query_row([], transfer_row)
            .optional()?)
        })
    }

    /// Moves a job to a new state. The first move to running sets its
    /// start time; a move to a finished state sets its finish time; a move
    /// back to queued (resume, retry) clears the error.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_transfer_state(
        &self,
        id: TransferId,
        state: TransferState,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE transfer SET state = ?2, \
                 started_at = CASE WHEN ?2 = 'running' THEN ifnull(started_at, ?3) ELSE started_at END, \
                 finished_at = CASE WHEN ?2 IN ('done', 'failed', 'cancelled') THEN ?3 ELSE NULL END, \
                 error_code = CASE WHEN ?2 = 'queued' THEN NULL ELSE error_code END, \
                 error_path = CASE WHEN ?2 = 'queued' THEN NULL ELSE error_path END WHERE id = ?1",
                params![id, state, now],
            )?;
            changed_one(n, "transfer", id)
        })
    }

    /// Records how far a job has got, and its totals once they are known.
    /// The live display is driven by events; write this a few times a
    /// minute, not per chunk.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn note_transfer_progress(
        &self,
        id: TransferId,
        bytes_done: u64,
        files_done: u64,
        bytes_total: Option<u64>,
        files_total: Option<u64>,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .prepare_cached(
                    "UPDATE transfer SET bytes_done = ?2, files_done = ?3, bytes_total = ifnull(?4, bytes_total), \
                     files_total = ifnull(?5, files_total) WHERE id = ?1",
                )?
                .execute(params![id, bytes_done, files_done, opt_int(bytes_total)?, opt_int(files_total)?])?;
            changed_one(n, "transfer", id)
        })
    }

    /// Ends a job as failed, with an error code and the path it failed on.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn fail_transfer(
        &self,
        id: TransferId,
        error_code: &str,
        error_path: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE transfer SET state = 'failed', error_code = ?2, error_path = ?3, finished_at = ?4 WHERE id = ?1",
                params![id, error_code, error_path, now],
            )?;
            changed_one(n, "transfer", id)
        })
    }

    /// Records the answer to the name-clash question, when the user chose
    /// to apply it to the rest of the job (SPEC §9.2).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_transfer_clash(&self, id: TransferId, clash: ClashPolicy) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE transfer SET clash = ?2 WHERE id = ?1",
                params![id, clash],
            )?;
            changed_one(n, "transfer", id)
        })
    }

    /// Called once at start-up: every job that was running when the app
    /// closed becomes interrupted, to be shown and resumed (SPEC §9.2).
    /// Returns how many.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn interrupt_running_transfers(&self) -> Result<u64> {
        self.write(|tx| {
            Ok(tx.execute(
                "UPDATE transfer SET state = 'interrupted' WHERE state = 'running'",
                [],
            )? as u64)
        })
    }

    /// Removes one job from the list.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn delete_transfer(&self, id: TransferId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute("DELETE FROM transfer WHERE id = ?1", [id])?;
            changed_one(n, "transfer", id)
        })
    }

    /// Clears finished jobs from the list: all of them, or those that
    /// finished before a time. Returns how many went.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_finished_transfers(&self, finished_before: Option<UnixMillis>) -> Result<u64> {
        self.write(|tx| clear_finished(tx, finished_before))
    }
}

/// The error code of a job that was ended because a location it reads from or
/// writes to came to lead elsewhere ([`Db::redirect_connection`]).
pub const LED_ELSEWHERE: &str = "led_elsewhere";

impl Transfer {
    /// Whether it reads from or writes to one of `locations`.
    #[must_use]
    pub fn is_on(&self, locations: &[LocationId]) -> bool {
        [self.source_location, self.dest_location]
            .iter()
            .flatten()
            .any(|side| locations.contains(side))
    }
}

/// Ends every job on `location`, whose paths were chosen at another place.
/// One that failed is ended too: it could be resumed.
///
/// An import is kept instead, paused, to begin anew when a person says so:
/// nothing in it was chosen at the old place but the folder it goes into, it
/// deletes nothing, and the files it brings in may exist nowhere else (an
/// app's own copies of what was shared to it). What was answered about names
/// that were taken there is asked again.
pub(crate) fn end_led_elsewhere(c: &Sqlite, location: LocationId, now: UnixMillis) -> Result<()> {
    let on_it =
        "state NOT IN ('done', 'cancelled') AND (source_location = ?1 OR dest_location = ?1)";
    c.execute(
        &format!(
            "UPDATE transfer SET state = CASE state WHEN 'failed' THEN 'failed' ELSE 'paused' END, \
             error_code = ?2, error_path = NULL, clash = 'ask', started_at = NULL, \
             bytes_done = 0, files_done = 0 WHERE kind = 'upload' AND {on_it}"
        ),
        params![location, LED_ELSEWHERE],
    )?;
    c.execute(
        &format!(
            "UPDATE transfer SET state = 'failed', error_code = ?2, error_path = NULL, \
             finished_at = ifnull(finished_at, ?3) WHERE kind <> 'upload' AND {on_it}"
        ),
        params![location, LED_ELSEWHERE, now],
    )?;
    Ok(())
}

pub(crate) fn clear_finished(c: &Sqlite, finished_before: Option<UnixMillis>) -> Result<u64> {
    Ok(c.execute(
        "DELETE FROM transfer WHERE state IN ('done', 'failed', 'cancelled') AND (?1 IS NULL OR finished_at < ?1)",
        [finished_before],
    )? as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::LocationSpec;

    fn setup() -> (Db, LocationId, LocationId) {
        let db = Db::open_in_memory().unwrap();
        let a = db
            .create_location(&LocationSpec::device("a", "/a"), 1)
            .unwrap()
            .id;
        let b = db
            .create_location(&LocationSpec::device("b", "/b"), 1)
            .unwrap()
            .id;
        (db, a, b)
    }

    #[test]
    fn a_job_moves_through_the_queue() {
        let (db, a, b) = setup();
        let new = NewTransfer::new(TransferKind::Copy, a, vec!["x.txt".into(), "dir".into()])
            .to(b, "inbox");
        let job = db.enqueue_transfer(&new, 10).unwrap();
        assert_eq!(
            (job.state, job.clash, job.created_at),
            (TransferState::Queued, ClashPolicy::Ask, 10)
        );
        assert_eq!(job.source_paths, ["x.txt", "dir"]);
        assert_eq!(
            (job.dest_location, job.dest_path.as_deref()),
            (Some(b), Some("inbox"))
        );
        assert_eq!(db.next_queued_transfer().unwrap().unwrap().id, job.id);

        db.set_transfer_state(job.id, TransferState::Running, 20)
            .unwrap();
        db.note_transfer_progress(job.id, 50, 1, Some(200), Some(4))
            .unwrap();
        db.note_transfer_progress(job.id, 80, 2, None, None)
            .unwrap();
        db.set_transfer_clash(job.id, ClashPolicy::KeepBoth)
            .unwrap();
        db.set_transfer_state(job.id, TransferState::Paused, 30)
            .unwrap();
        db.set_transfer_state(job.id, TransferState::Running, 40)
            .unwrap();
        let running = db.transfer(job.id).unwrap();
        assert_eq!(
            (
                running.bytes_done,
                running.bytes_total,
                running.files_done,
                running.files_total
            ),
            (80, Some(200), 2, Some(4))
        );
        assert_eq!(
            (running.started_at, running.clash),
            (Some(20), ClashPolicy::KeepBoth),
            "the first start time is kept"
        );
        assert!(db.next_queued_transfer().unwrap().is_none());

        db.set_transfer_state(job.id, TransferState::Done, 50)
            .unwrap();
        let done = db.transfer(job.id).unwrap();
        assert_eq!(done.finished_at, Some(50));
        assert!(done.state.is_finished());
        assert!(db.unfinished_transfers().unwrap().is_empty());
    }

    #[test]
    fn a_failed_job_keeps_its_error_until_it_is_queued_again() {
        let (db, a, _) = setup();
        let job = db
            .enqueue_transfer(
                &NewTransfer::new(TransferKind::Delete, a, vec!["x".into()]),
                1,
            )
            .unwrap();
        db.fail_transfer(job.id, "permission", Some("x"), 5)
            .unwrap();
        let failed = db.transfer(job.id).unwrap();
        assert_eq!(
            (
                failed.state,
                failed.error_code.as_deref(),
                failed.error_path.as_deref()
            ),
            (TransferState::Failed, Some("permission"), Some("x"))
        );
        assert_eq!(failed.finished_at, Some(5));
        db.set_transfer_state(job.id, TransferState::Queued, 6)
            .unwrap();
        let retried = db.transfer(job.id).unwrap();
        assert_eq!(
            (retried.error_code, retried.error_path, retried.finished_at),
            (None, None, None)
        );
    }

    #[test]
    fn running_jobs_become_interrupted_at_start_up() {
        let (db, a, _) = setup();
        let ids: Vec<_> = (0..4)
            .map(|i| {
                db.enqueue_transfer(
                    &NewTransfer::new(TransferKind::Copy, a, vec![format!("f{i}")]),
                    i,
                )
                .unwrap()
                .id
            })
            .collect();
        db.set_transfer_state(ids[0], TransferState::Running, 10)
            .unwrap();
        db.set_transfer_state(ids[1], TransferState::Running, 10)
            .unwrap();
        db.set_transfer_state(ids[2], TransferState::Done, 10)
            .unwrap();
        assert_eq!(db.interrupt_running_transfers().unwrap(), 2);
        let states: Vec<_> = db
            .unfinished_transfers()
            .unwrap()
            .into_iter()
            .map(|t| t.state)
            .collect();
        assert_eq!(
            states,
            [
                TransferState::Interrupted,
                TransferState::Interrupted,
                TransferState::Queued
            ]
        );

        let first = db.transfers(PageRequest::first(3)).unwrap();
        assert_eq!(
            first.items.iter().map(|t| t.id).collect::<Vec<_>>(),
            [ids[3], ids[2], ids[1]]
        );
        assert_eq!(
            db.transfers(PageRequest::after(first.next.unwrap(), 3))
                .unwrap()
                .items
                .len(),
            1
        );

        db.set_transfer_state(ids[3], TransferState::Cancelled, 20)
            .unwrap();
        assert_eq!(
            db.clear_finished_transfers(Some(15)).unwrap(),
            1,
            "only the one finished before 15"
        );
        assert_eq!(db.clear_finished_transfers(None).unwrap(), 1);
        db.delete_transfer(ids[0]).unwrap();
        assert!(db.transfer(ids[0]).unwrap_err().is_not_found());
        assert!(db.delete_transfer(ids[0]).unwrap_err().is_not_found());
        assert!(
            db.set_transfer_state(ids[0], TransferState::Done, 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.note_transfer_progress(ids[0], 1, 1, None, None)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.fail_transfer(ids[0], "x", None, 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.set_transfer_clash(ids[0], ClashPolicy::Skip)
                .unwrap_err()
                .is_not_found()
        );
    }

    #[test]
    fn a_job_must_name_real_locations_and_goes_with_them() {
        let (db, a, b) = setup();
        let ghost = NewTransfer::new(TransferKind::Copy, LocationId(404), vec![]);
        assert!(matches!(
            db.enqueue_transfer(&ghost, 1),
            Err(Error::InUse("transfer"))
        ));
        db.enqueue_transfer(
            &NewTransfer::new(TransferKind::Move, a, vec!["x".into()]).to(b, ""),
            1,
        )
        .unwrap();
        db.delete_location(b).unwrap();
        assert!(
            db.transfers(PageRequest::default())
                .unwrap()
                .items
                .is_empty()
        );
    }
}
