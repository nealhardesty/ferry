//! Saving a file of any size from the editor's memory (SPEC §9.3 step 3),
//! and bringing files in from outside every location (SPEC §9.1: Import).
//!
//! `save_small` stops at 1 MB and `save_working_copy` saves a file on the
//! device. Neither serves a long text opened from a vault: the first is
//! too small, and the second means the decrypted file sits in app storage
//! while it uploads. [`Core::begin_save`] is the third way, and the one
//! for anything inside a vault: the editor hands its text over a piece at
//! a time and the pieces go straight into the store's write. Nothing is
//! written to the device on the way.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ferry_db::LocationId;
use ferry_ops::CancelToken;
use tokio::sync::Mutex;

use crate::core::Core;
use crate::error::{ErrorKind, FerryError};
use crate::ops::{ClashPolicy, TransferRecord};
use crate::runtime;
use crate::working::{FileVersion, SaveMode, SaveResult};

/// A save in progress: `write` the file a piece at a time, then `commit`.
/// Made by [`Core::begin_save`].
///
/// Until `commit` returns `saved`, the file at the source is the old one,
/// whole. Dropping the object without committing gives the save up.
#[derive(uniffi::Object)]
pub struct SaveStream {
    stream: Mutex<Option<ferry_ops::SaveStream>>,
    stop: CancelToken,
    changed: bool,
    place: i64,
    written: AtomicU64,
}

impl std::fmt::Debug for SaveStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveStream")
            .field("changed", &self.changed)
            .field("written", &self.written)
            .finish_non_exhaustive()
    }
}

fn ended() -> FerryError {
    FerryError::new(ErrorKind::Conflict, "save.ended")
        .with_retryable(false)
        .with_message("the save was already committed or given up")
}

#[uniffi::export]
impl SaveStream {
    /// The file had already changed at its source when the save began and
    /// the mode was `IfUnchanged`: nothing is being written. `write`
    /// accepts pieces and drops them; `commit` answers `changed`. Ask this
    /// first, and do not send a large file for nothing.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// Bytes taken so far.
    #[must_use]
    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// The largest piece `write` takes: 8 MB. Pieces of 256 KB to 1 MB
    /// are the right size; at most two wait in memory.
    #[must_use]
    pub fn piece_limit(&self) -> u64 {
        ferry_ops::SAVE_PIECE_LIMIT as u64
    }

    /// Sends the next piece. Returns when the store has room for it, so a
    /// loop of `await write(next)` holds the file in memory once, in the
    /// editor, however large it is. One call at a time: pieces are taken
    /// in the order the calls are made.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `store.unsupported.too_large`, for a piece over
    /// the limit; `Conflict`, code `save.ended`, after `commit` or
    /// `abort`; the store's own error when the upload has already failed,
    /// after which the save is over and is begun again.
    pub async fn write(self: Arc<Self>, bytes: Vec<u8>) -> Result<(), FerryError> {
        let save = Arc::clone(&self);
        runtime::run(async move {
            let mut stream = save.stream.lock().await;
            let Some(open) = stream.as_mut() else {
                return Err(ended());
            };
            let length = bytes.len() as u64;
            match open.write(bytes).await {
                Ok(()) => {
                    save.written.fetch_add(length, Ordering::Relaxed);
                    Ok(())
                }
                Err(error) => {
                    // A piece that was refused for its size ends nothing;
                    // any other failure is the upload's, and it is over.
                    if error.code != "unsupported.too_large" {
                        *stream = None;
                    }
                    Err(error.into())
                }
            }
        })
        .await
    }

    /// Says that was the whole file, waits for the store, and returns how
    /// the save ended: `saved`, saved `as_copy`, or `changed` (the file
    /// changed at its source and nothing was written: ask, and save again
    /// with `ConflictCopy` or `Overwrite`).
    ///
    /// # Errors
    ///
    /// `Conflict`, code `save.ended`, when called twice or after `abort`;
    /// the store's own. A file that changed at the very last moment under
    /// `Overwrite` is `Conflict` and retryable: save again.
    pub async fn commit(self: Arc<Self>) -> Result<SaveResult, FerryError> {
        let save = Arc::clone(&self);
        runtime::run(async move {
            let open = save.stream.lock().await.take().ok_or_else(ended)?;
            Ok(SaveResult::of(open.commit().await?, save.place))
        })
        .await
    }

    /// Gives the save up. Nothing appears at the source, and a temporary
    /// file the store was writing is removed. Safe at any time, from any
    /// thread, and after `commit`.
    pub fn abort(&self) {
        self.stop.cancel();
        if let Ok(mut stream) = self.stream.try_lock() {
            *stream = None;
        }
    }
}

impl Drop for SaveStream {
    fn drop(&mut self) {
        // The app let go of it without committing.
        if self.stream.get_mut().is_some() {
            self.stop.cancel();
        }
    }
}

#[uniffi::export]
impl Core {
    /// Begins saving a file of any size from memory, checked against the
    /// version that was opened exactly as [`Core::save_small`] and
    /// [`Core::save_working_copy`] are (SPEC §9.3 steps 3 and 4), in any
    /// location, a vault included. Nothing is written to the device: the
    /// pieces go straight into the store's own write.
    ///
    /// `opened` is what `read_small` or `open_file` gave as the file's
    /// version; `None` for a file that is new. `size` is the whole
    /// length when the editor knows it: stores that want a length up
    /// front get it, and a save that ends short of it fails instead of
    /// leaving a short file.
    ///
    /// The file is looked at before this returns. With `IfUnchanged` and
    /// a file that has changed, the stream's `changed()` is already true.
    ///
    /// # Errors
    ///
    /// `Conflict` when a folder now has the name; `Locked` inside a locked
    /// vault; `Unsupported` for a path that is not one; the store's own.
    pub async fn begin_save(
        &self,
        location_id: i64,
        path: String,
        opened: Option<FileVersion>,
        mode: SaveMode,
        size: Option<u64>,
    ) -> Result<Arc<SaveStream>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.refuse_ferry_own(location_id, &path)?;
            let opened = opened.map(ferry_ops::FileStamp::from);
            let place = shared.db.location(LocationId(location_id))?.place_number;
            let stream = shared
                .ops
                .begin_save(
                    LocationId(location_id),
                    &path,
                    opened.as_ref(),
                    mode.into(),
                    size,
                )
                .await?;
            Ok(Arc::new(SaveStream {
                stop: stream.canceller(),
                changed: stream.changed(),
                place,
                written: AtomicU64::new(0),
                stream: Mutex::new(Some(stream)),
            }))
        })
        .await
    }

    /// Queues an import (SPEC §9.1): copies files and folders that are on
    /// the device but in no location into a folder of one. What a picker,
    /// a drop or the share sheet hands the app is such a file.
    ///
    /// `local_paths` are full paths the app can read for as long as the
    /// job may run: the app's own copies in its own storage, since a
    /// picker's access ends with the call that granted it. A folder comes
    /// in with everything below it. The sources are never changed or
    /// removed; the app removes its copies when the job is `Done`.
    ///
    /// It is a job like a copy: the same events, progress, pause, resume,
    /// cancel and name-clash question. Its kind is `Upload`, it has no
    /// source location, and `source_paths` are the paths given. In a
    /// clash question the incoming item's `location_id` is 0 and its
    /// `path` is its path below the folder it was picked in.
    ///
    /// Into a vault, the paths are kept in memory only (SPEC §10.5): such
    /// a job does not survive the app closing, and fails with
    /// `store.unsupported.names_not_kept` at the next start.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that is not there; `Unsupported` for an
    /// empty selection, a path that is not absolute, or a destination
    /// that is not a path. A source that is missing or unreadable fails
    /// as an item of the job, not here.
    pub fn queue_import(
        &self,
        local_paths: Vec<String>,
        dest_location_id: i64,
        dest_folder: String,
        clash: ClashPolicy,
    ) -> Result<TransferRecord, FerryError> {
        self.shared.ensure_running()?;
        self.shared
            .refuse_into_ferry_own(dest_location_id, &dest_folder, &local_paths)?;
        let _inside = runtime::handle()?.enter();
        Ok(self
            .shared
            .ops
            .import(
                local_paths,
                LocationId(dest_location_id),
                &dest_folder,
                clash.into(),
            )?
            .into())
    }
}

#[cfg(test)]
mod tests;
