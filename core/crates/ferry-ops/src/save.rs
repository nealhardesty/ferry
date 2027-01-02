//! Saving a file of any size from memory (SPEC §9.3 step 3).
//!
//! [`Ops::write_small`] takes a whole file as bytes and stops at 1 MB.
//! An editor holds more than that: a long text, a file inside a vault that
//! was never written to the device. [`Ops::begin_save`] is the same save,
//! with the same check and the same choices, fed a piece at a time:
//!
//! ```text
//! begin_save ──▶ write, write, … ──▶ commit ──▶ SaveOutcome
//!                      │
//!                      └────────────▶ abort (or just drop it)
//! ```
//!
//! **The pieces go straight into the store's write.** They are never
//! gathered into a file on the device, and never all in memory here: at
//! most a few pieces wait between the caller and the store, and `write`
//! does not return until there is room. For a file inside a vault that
//! means the plain text exists only in the editor's memory and in the
//! pieces on their way to be encrypted (SPEC §10.5).
//!
//! Why a stream and not a scratch file in the working-copy area: a file
//! there is wiped when its vault locks, but it is still decrypted bytes on
//! flash for as long as the upload takes, and flash does not forget on
//! demand. Not writing them is the only rule that needs no cleaning up.
//!
//! What it costs: the body can be read once, so the retry layer does not
//! repeat a failed upload (ARCHITECTURE §6.4). The editor still has the
//! text; it saves again.

use std::sync::Arc;

use bytes::Bytes;
use ferry_db::LocationId;
use ferry_store::{
    Body, ByteStream, CancelToken, Entry, Error, ErrorKind, RelPath, Result, StoreExt, WriteOptions,
};
use futures_util::stream;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::error::{OpsError, OpsResult, rel};
use crate::open::{SaveMode, SaveOutcome};
use crate::ops::Ops;
use crate::transfer::{in_pieces, is_late_clash, write_safely};
use crate::types::{FileStamp, Item};

/// How many pieces may wait between the caller and the store. With pieces
/// of 1 MB this is the most the save holds in memory.
const PIECES_WAITING: usize = 2;

/// The longest piece [`SaveStream::write`] takes in one call. A caller
/// that sends more is not streaming.
pub const SAVE_PIECE_LIMIT: usize = 8 * 1024 * 1024;

enum Piece {
    Bytes(Bytes),
    /// The caller said that was all. Without this the store is told the
    /// body failed, so a save that is dropped half-way can never be taken
    /// for a short file.
    End,
}

/// A save in progress ([`Ops::begin_save`]).
#[derive(Debug)]
pub struct SaveStream {
    location: LocationId,
    path: String,
    /// `None` once the end has been sent, or when nothing is being
    /// written.
    pieces: Option<mpsc::Sender<Piece>>,
    work: Option<JoinHandle<Result<SaveOutcome>>>,
    /// The answer already known when the save began: the file had changed.
    refused: Option<SaveOutcome>,
    token: CancelToken,
    written: u64,
}

impl std::fmt::Debug for Piece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bytes(bytes) => write!(f, "{} bytes", bytes.len()),
            Self::End => f.write_str("end"),
        }
    }
}

impl SaveStream {
    /// The file had already changed at its source when the save began,
    /// and the mode was [`SaveMode::IfUnchanged`]: nothing is being
    /// written, `write` takes pieces and drops them, and `commit` answers
    /// [`SaveOutcome::Changed`]. Ask this before sending a large file for
    /// nothing.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.refused.is_some()
    }

    /// A token that gives the save up from anywhere, as
    /// [`abort`](Self::abort) does: for a caller that holds the stream
    /// behind a lock while a `write` is waiting.
    #[must_use]
    pub fn canceller(&self) -> CancelToken {
        self.token.clone()
    }

    /// Bytes taken so far.
    #[must_use]
    pub fn written(&self) -> u64 {
        self.written
    }

    /// Sends the next piece of the file. Returns when the store has room
    /// for it, which is what keeps memory flat however large the file.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `unsupported.too_large`, for a piece over
    /// [`SAVE_PIECE_LIMIT`]; the store's error when the upload has already
    /// failed, after which the save is over.
    pub async fn write(&mut self, bytes: Vec<u8>) -> OpsResult<()> {
        if bytes.len() > SAVE_PIECE_LIMIT {
            return Err(OpsError::new(
                ErrorKind::Unsupported,
                format!(
                    "a piece of {} bytes is more than the {SAVE_PIECE_LIMIT} a save takes at once",
                    bytes.len()
                ),
            )
            .with_detail("too_large")
            .at(&self.path));
        }
        if self.refused.is_some() || bytes.is_empty() {
            return Ok(());
        }
        let Some(pieces) = &self.pieces else {
            return Err(OpsError::new(ErrorKind::Conflict, "the save has ended").at(&self.path));
        };
        let length = bytes.len() as u64;
        if pieces.send(Piece::Bytes(Bytes::from(bytes))).await.is_err() {
            // The store stopped taking the body: it failed. Say why.
            return Err(self.ended_early().await);
        }
        self.written += length;
        Ok(())
    }

    /// Says that was the whole file, waits for the store, and returns how
    /// the save ended. Until this returns `Saved`, the file at the source
    /// is the old one, whole.
    ///
    /// # Errors
    ///
    /// The store's error when the upload fails; `Conflict` when the file
    /// changed under an [`SaveMode::Overwrite`] at the last moment and the
    /// store refused: save again.
    pub async fn commit(mut self) -> OpsResult<SaveOutcome> {
        if let Some(outcome) = self.refused.take() {
            return Ok(outcome);
        }
        if let Some(pieces) = self.pieces.take() {
            // A closed channel means the store already gave up; its error
            // is what the work returns.
            let _ = pieces.send(Piece::End).await;
        }
        let Some(work) = self.work.take() else {
            return Err(OpsError::new(ErrorKind::Conflict, "the save has ended").at(&self.path));
        };
        let location = self.location;
        match work.await {
            Ok(outcome) => outcome.map_err(|error| OpsError::from(error).in_location(location)),
            Err(_) => Err(OpsError::new(
                ErrorKind::Internal,
                "the save stopped unexpectedly",
            )),
        }
    }

    /// Gives the save up. Nothing appears at the source, and a temporary
    /// file the store was writing is removed. Dropping the stream does the
    /// same.
    pub fn abort(self) {
        drop(self);
    }

    async fn ended_early(&mut self) -> OpsError {
        self.pieces = None;
        let location = self.location;
        match self.work.take() {
            Some(work) => match work.await {
                Ok(Err(error)) => OpsError::from(error).in_location(location),
                _ => OpsError::new(ErrorKind::Internal, "the save stopped unexpectedly"),
            },
            None => OpsError::new(ErrorKind::Conflict, "the save has ended"),
        }
    }
}

impl Drop for SaveStream {
    fn drop(&mut self) {
        // Committed: the work was taken and awaited. Anything else is an
        // abandoned save, and the store is told so before the channel
        // closes under it.
        if self.work.is_some() {
            self.token.cancel();
        }
    }
}

/// The pieces as the body of one write. It ends cleanly only after
/// [`Piece::End`]; a channel that closes without it is a failed body.
fn body_of(receiver: mpsc::Receiver<Piece>, token: &CancelToken) -> ByteStream {
    let pieces = stream::unfold(Some(receiver), |receiver| async move {
        let mut receiver = receiver?;
        match receiver.recv().await {
            Some(Piece::Bytes(bytes)) => Some((Ok(bytes), Some(receiver))),
            Some(Piece::End) => None,
            None => Some((Err(Error::cancelled()), None)),
        }
    });
    token.guard_bytes(in_pieces(Box::pin(pieces)))
}

/// Saving from memory, a piece at a time.
impl Ops {
    /// Begins saving a file of any size from pieces the caller holds in
    /// memory, with the check and the choices of [`Ops::write_small`]
    /// (SPEC §9.3 steps 3 and 4).
    ///
    /// `opened` is the stamp of the version that was read (`None`: there
    /// is nothing to compare with, as for a new file). `size`, when the
    /// caller knows it, lets the store announce a length and lets the
    /// write be checked against it.
    ///
    /// The file is looked at now. With [`SaveMode::IfUnchanged`] and a
    /// file that has changed, nothing is written and the stream says so
    /// ([`SaveStream::changed`]). Otherwise the write starts at once and
    /// waits for pieces: to a temporary name where the store has no atomic
    /// write, so the old file stays whole until `commit`.
    ///
    /// # Errors
    ///
    /// `Conflict` when a folder now has the name; `Locked` inside a locked
    /// vault; the store's error when it cannot be looked at.
    pub async fn begin_save(
        &self,
        location: LocationId,
        path: &str,
        opened: Option<&FileStamp>,
        mode: SaveMode,
        size: Option<u64>,
    ) -> OpsResult<SaveStream> {
        let rel_path = rel(path)?;
        let begun = self
            .begin_save_at(location, &rel_path, opened, mode, size)
            .await
            .map_err(|error| OpsError::from(error).in_location(location))?;
        Ok(begun)
    }

    async fn begin_save_at(
        &self,
        location: LocationId,
        path: &RelPath,
        opened: Option<&FileStamp>,
        mode: SaveMode,
        size: Option<u64>,
    ) -> Result<SaveStream> {
        let store = self.store(location).await?;
        let place = self.place_of(location)?;
        let current = store.try_stat(path).await?;
        if current.as_ref().is_some_and(|entry| !entry.is_file()) {
            return Err(Error::conflict("a folder now has this name").with_path(path));
        }
        let unchanged = match (&current, opened) {
            (Some(now), Some(then)) => then.matches_at(now, place),
            (_, None) => true,
            (None, Some(_)) => false,
        };
        let token = CancelToken::new();
        let stream = |pieces, work, refused| SaveStream {
            location,
            path: path.as_str().to_owned(),
            pieces,
            work,
            refused,
            token: token.clone(),
            written: 0,
        };
        // Where the bytes go, what they replace, and what to call it.
        let (target, replacing, as_copy): (RelPath, Option<Entry>, bool) = match mode {
            SaveMode::IfUnchanged if !unchanged => {
                let current = current.map(|entry| Item::from_entry(location, &entry));
                return Ok(stream(None, None, Some(SaveOutcome::Changed { current })));
            }
            SaveMode::IfUnchanged => (path.clone(), current, false),
            // Whatever is there goes. The version seen is not made a
            // condition of the write: this body cannot be sent twice, so
            // "it changed again, look and repeat" is not available.
            SaveMode::Overwrite => (
                path.clone(),
                current.map(|entry| entry.with_version(None)),
                false,
            ),
            SaveMode::ConflictCopy if unchanged || current.is_none() => {
                // Nothing to conflict with after all, or it was deleted
                // at the source and the edit takes the name back.
                (path.clone(), current, false)
            }
            SaveMode::ConflictCopy => (self.conflict_path(&*store, path).await?, None, true),
        };

        let (sender, receiver) = mpsc::channel(PIECES_WAITING);
        let mut body = Body::from_stream(body_of(receiver, &token));
        let mut options = WriteOptions::new();
        if let Some(size) = size {
            body = body.with_size(size);
            options = options.expect_size(size);
        }
        let (ops, store, path, work_token) = (
            self.clone(),
            Arc::clone(&store),
            path.clone(),
            token.clone(),
        );
        let work = tokio::spawn(async move {
            let _placing = ops.placing();
            let written = write_safely(
                &store,
                &target,
                body,
                options,
                replacing.as_ref(),
                &work_token,
                &ops.scratch_id(),
            )
            .await;
            let outcome = match written {
                Ok(entry) => {
                    let item = Item::from_entry(location, &entry);
                    if as_copy {
                        SaveOutcome::SavedAsCopy(item)
                    } else {
                        SaveOutcome::Saved(item)
                    }
                }
                // It changed between the look and the write, and the
                // store's own precondition caught it.
                Err(error) if is_late_clash(&error) && mode == SaveMode::IfUnchanged => {
                    let now = store.try_stat(&path).await?;
                    return Ok(SaveOutcome::Changed {
                        current: now.map(|entry| Item::from_entry(location, &entry)),
                    });
                }
                Err(error) => return Err(error),
            };
            ops.forget_thumbnails(location, path.as_str());
            ops.folder_changed(location, path.parent().unwrap_or_default().as_str());
            Ok(outcome)
        });
        Ok(stream(Some(sender), Some(work), None))
    }
}
