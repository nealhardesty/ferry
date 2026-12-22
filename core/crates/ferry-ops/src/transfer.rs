//! Moving one file's bytes, safely (SPEC §6.6, §9.1).
//!
//! Everything that writes a file for the user goes through
//! [`write_safely`]: a copy, an extracted zip entry, a new archive, an
//! edited file saved back. Its promise is the one that matters most:
//! **a file under its real name is always whole, and an existing file is
//! never gone before its replacement is in place.**

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bytes::Bytes;
use ferry_store::{
    Ability, Body, ByteStream, CancelToken, ContentHash, Entry, Error, HashAlgorithm, Reason,
    RelPath, Result, Store, StoreExt, WriteOptions,
};
use futures_util::{StreamExt, TryStreamExt, stream};
use md5::Md5;
use sha2::{Digest, Sha256};

use crate::names::{backup_name, temp_name};
use crate::ops::CHUNK;

/// Told as bytes move, and told to take them back when a transfer starts
/// again from the beginning.
pub(crate) trait ProgressSink: Send + Sync {
    fn moved(&self, delta: i64);
}

/// Counts and, when asked, hashes the bytes of one file as they stream
/// past. A restarted transfer (ARCHITECTURE §6.4: the retry layer repeats a
/// write whose body can be produced again) starts the count and the hashes
/// afresh.
pub(crate) struct Meter {
    sent: AtomicU64,
    sink: Option<Arc<dyn ProgressSink>>,
    hashing: bool,
    digests: Mutex<Option<(Md5, Sha256)>>,
}

/// The hashes of what was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Digests {
    pub(crate) md5: Vec<u8>,
    pub(crate) sha256: Vec<u8>,
}

impl Meter {
    pub(crate) fn new(sink: Option<Arc<dyn ProgressSink>>, hashing: bool) -> Arc<Self> {
        Arc::new(Self {
            sent: AtomicU64::new(0),
            sink,
            hashing,
            digests: Mutex::new(None),
        })
    }

    fn restart(&self) {
        let before = self.sent.swap(0, Ordering::Relaxed);
        if let Some(sink) = &self.sink {
            sink.moved(-i64::try_from(before).unwrap_or(i64::MAX));
        }
        if self.hashing {
            *self.digests.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((Md5::new(), Sha256::new()));
        }
    }

    fn add(&self, bytes: &[u8]) {
        self.sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        if self.hashing
            && let Some((md5, sha256)) = self
                .digests
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_mut()
        {
            md5.update(bytes);
            sha256.update(bytes);
        }
        if let Some(sink) = &self.sink {
            sink.moved(i64::try_from(bytes.len()).unwrap_or(i64::MAX));
        }
    }

    /// Bytes sent in the attempt that is current or last.
    pub(crate) fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    /// Takes the count back out of the sink: the file is finished and is
    /// accounted for elsewhere, or it failed.
    pub(crate) fn settle(&self) {
        let before = self.sent.swap(0, Ordering::Relaxed);
        if let Some(sink) = &self.sink {
            sink.moved(-i64::try_from(before).unwrap_or(i64::MAX));
        }
    }

    /// The hashes of the last attempt, when hashing was asked for.
    pub(crate) fn digests(&self) -> Option<Digests> {
        self.digests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(md5, sha256)| Digests {
                md5: md5.clone().finalize().to_vec(),
                sha256: sha256.clone().finalize().to_vec(),
            })
    }
}

/// Cuts a stream into pieces of at most 1 MB (SPEC §9.1), so that no store
/// is ever handed more than that at once, whatever the source produced.
pub(crate) fn in_pieces(stream: ByteStream) -> ByteStream {
    Box::pin(
        stream
            .map(|chunk| match chunk {
                Ok(mut bytes) if bytes.len() > CHUNK => {
                    let mut pieces = Vec::with_capacity(bytes.len() / CHUNK + 1);
                    while bytes.len() > CHUNK {
                        pieces.push(Ok(bytes.split_to(CHUNK)));
                    }
                    pieces.push(Ok(bytes));
                    stream::iter(pieces)
                }
                other => stream::iter(vec![other]),
            })
            .flatten(),
    )
}

/// A metered, cancellable stream.
pub(crate) fn metered(stream: ByteStream, meter: &Arc<Meter>, token: &CancelToken) -> ByteStream {
    let meter = Arc::clone(meter);
    token.guard_bytes(Box::pin(in_pieces(stream).inspect_ok(move |bytes| {
        meter.add(bytes);
    })))
}

/// The content of a file in another store, as the body of a write. It can
/// be opened again from the start, so the retry layer may repeat the write.
pub(crate) fn source_body(
    src: &Arc<dyn Store>,
    path: &RelPath,
    size: Option<u64>,
    meter: &Arc<Meter>,
    token: &CancelToken,
) -> Body {
    let (src, path, meter, token) = (
        Arc::clone(src),
        path.clone(),
        Arc::clone(meter),
        token.clone(),
    );
    let body = Body::restartable(move || {
        meter.restart();
        let (src, path) = (Arc::clone(&src), path.clone());
        let opened = stream::once(async move { src.read(&path, None).await }).try_flatten();
        metered(Box::pin(opened), &meter, &token)
    });
    match size {
        Some(size) => body.with_size(size),
        None => body,
    }
}

/// A path beside `target`, under another name.
pub(crate) fn sibling(target: &RelPath, name: &str) -> Result<RelPath> {
    target.parent().unwrap_or_default().join(name)
}

/// Whether an error says "something is there now that was not when we
/// looked", which sends the caller back to the name-clash rule.
pub(crate) fn is_late_clash(error: &Error) -> bool {
    matches!(
        error.reason(),
        Some(Reason::AlreadyExists | Reason::VersionMismatch)
    )
}

/// Deletes a path, treating "not there" as done.
pub(crate) async fn delete_quietly(store: &dyn Store, path: &RelPath) -> Result<()> {
    match store.delete(path).await {
        Err(error) if !error.is_not_found() => Err(error),
        _ => Ok(()),
    }
}

/// Writes a whole file so that it appears under its name only when it is
/// complete (SPEC §6.6).
///
/// * On a store whose writes are atomic the file is written in place, with
///   a precondition where the store can check one: nothing there when
///   `replacing` is `None`, the version that was seen when it is `Some`.
/// * Elsewhere it is written beside the target as `.<name>.ferry-tmp-<id>`
///   and renamed into place. When it replaces a file, the old file is first
///   moved aside, and moved back if the rename fails, so at no moment is
///   there neither.
///
/// A failed or cancelled write removes its temporary file.
///
/// # Errors
///
/// `Conflict` with `AlreadyExists` or `VersionMismatch` when the target
/// changed since the caller looked; otherwise the store's error.
pub(crate) async fn write_safely(
    dst: &Arc<dyn Store>,
    target: &RelPath,
    body: Body,
    mut options: WriteOptions,
    replacing: Option<&Entry>,
    token: &CancelToken,
    id: &str,
) -> Result<Entry> {
    let abilities = dst.abilities();
    if !abilities.has(Ability::SetModified) {
        options.modified = None;
    }
    if abilities.has(Ability::AtomicWrites) || !abilities.has(Ability::Rename) {
        options = match replacing {
            None if abilities.has(Ability::WriteIfAbsent) => options.if_absent(),
            Some(Entry {
                version: Some(version),
                ..
            }) if abilities.has(Ability::WriteIfVersion) => options.if_version(version.clone()),
            _ => options,
        };
        let written = token.run(dst.write(target, body, options)).await;
        if written.is_err()
            && replacing.is_none()
            && !abilities.has(Ability::AtomicWrites)
            && written.as_ref().is_err_and(|e| !is_late_clash(e))
        {
            // Nothing was there before, so the partial file is ours.
            let _ = delete_quietly(&**dst, target).await;
        }
        return written;
    }

    let tmp = sibling(target, &temp_name(target.name(), id))?;
    if let Err(error) = token.run(dst.write(&tmp, body, options)).await {
        let _ = delete_quietly(&**dst, &tmp).await;
        return Err(error);
    }
    move_into_place(dst, &tmp, target, replacing.is_some(), true, id).await
}

/// Gives a finished file its real name. With `replace`, the file already
/// there is moved aside first and deleted only once the new one has its
/// name; if the rename fails it is moved back.
///
/// `id` names the backup. A job passes the same `id` every time it runs,
/// which is how a resumed job finds a backup it left behind
/// ([`restore_backup`]).
///
/// `discard` says what `finished` is: a temporary file, to be removed when
/// it cannot be placed, or a file of the user's (the source of a move
/// inside one location), which is never removed here.
pub(crate) async fn move_into_place(
    dst: &Arc<dyn Store>,
    finished: &RelPath,
    target: &RelPath,
    replace: bool,
    discard: bool,
    id: &str,
) -> Result<Entry> {
    let give_up = |error: Error| async move {
        if discard {
            let _ = delete_quietly(&**dst, finished).await;
        }
        Err(error)
    };
    if !replace {
        return match dst.rename(finished, target).await {
            Ok(entry) => Ok(entry),
            Err(error) => give_up(error).await,
        };
    }
    // A call that fails may still have done its work (a reply lost on the
    // way back), so after a failure the store is asked what is there
    // before anything is undone.
    let backup = sibling(target, &backup_name(target.name(), id))?;
    match dst.rename(target, &backup).await {
        Ok(_) => {}
        // Gone since we looked: nothing to keep.
        Err(error) if error.is_not_found() => {
            return match dst.rename(finished, target).await {
                Ok(entry) => Ok(entry),
                Err(error) => give_up(error).await,
            };
        }
        Err(error) => {
            let aside = matches!(dst.try_stat(&backup).await, Ok(Some(_)))
                && matches!(dst.try_stat(target).await, Ok(None));
            if !aside {
                return give_up(error).await;
            }
        }
    }
    let placed = match dst.rename(finished, target).await {
        Ok(entry) => Ok(entry),
        Err(error) => match (dst.try_stat(finished).await, dst.try_stat(target).await) {
            // It moved after all.
            (Ok(None), Ok(Some(entry))) => Ok(entry),
            // It did not: put the old file back.
            (_, Ok(None)) => {
                let _ = dst.rename(&backup, target).await;
                Err(error)
            }
            // The store will not say. The old file stays under its hidden
            // name, whole; a resume or the next listing gives it its name
            // back. Moving it now could land it on top of the new one.
            _ => Err(error),
        },
    };
    match placed {
        Ok(entry) => {
            // The old file is now only a copy of what was replaced.
            let _ = delete_quietly(&**dst, &backup).await;
            Ok(entry)
        }
        Err(error) => give_up(error).await,
    }
}

/// Undoes what a cut-off replace left: when `target` is free and the
/// backup made under `id` is there, the backup gets its name back. Returns
/// whether it did.
pub(crate) async fn restore_backup(dst: &dyn Store, target: &RelPath, id: &str) -> Result<bool> {
    let backup = sibling(target, &backup_name(target.name(), id))?;
    if dst.try_stat(&backup).await?.is_none() {
        return Ok(false);
    }
    match dst.rename(&backup, target).await {
        Ok(_) => Ok(true),
        Err(error) if error.is_not_found() => Ok(false),
        Err(error) => Err(error),
    }
}

/// Checks a written file against what was sent: the size always, the hash
/// wherever the destination supplies one (SPEC §6.6 step 3).
///
/// # Errors
///
/// `Corrupt` when they differ.
pub(crate) fn check_written(source: &Entry, written: &Entry, sent: Option<&Digests>) -> Result<()> {
    if let (Some(expected), Some(actual)) = (source.size, written.size)
        && expected != actual
    {
        return Err(
            Error::corrupt(format!("{actual} bytes arrived where {expected} were sent"))
                .with_reason(Reason::SizeMismatch)
                .with_path(&written.path),
        );
    }
    let Some(theirs) = &written.hash else {
        return Ok(());
    };
    let ours: Option<Vec<u8>> = match (&source.hash, sent) {
        (Some(hash), _) if hash.algorithm == theirs.algorithm => Some(hash.digest.to_vec()),
        (_, Some(digests)) => match theirs.algorithm {
            HashAlgorithm::Md5 => Some(digests.md5.clone()),
            HashAlgorithm::Sha256 => Some(digests.sha256.clone()),
            _ => None,
        },
        _ => None,
    };
    match ours {
        Some(ours) if ours.as_slice() != &*theirs.digest => Err(Error::corrupt(format!(
            "the destination's {:?} hash differs from what was sent",
            theirs.algorithm
        ))
        .with_path(&written.path)),
        _ => Ok(()),
    }
}

/// Reads a file back and returns its SHA-256.
pub(crate) async fn sha256_of(
    store: &dyn Store,
    path: &RelPath,
    token: &CancelToken,
    sink: Option<&dyn ProgressSink>,
) -> Result<Vec<u8>> {
    let mut stream = token.guard_bytes(token.run(store.read(path, None)).await?);
    let mut hasher = Sha256::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        hasher.update(&chunk);
        if let Some(sink) = sink {
            sink.moved(i64::try_from(chunk.len()).unwrap_or(i64::MAX));
        }
    }
    Ok(hasher.finalize().to_vec())
}

/// Whether two content hashes, when both stores supplied one of the same
/// kind, settle that two files are the same or different.
pub(crate) fn hashes_agree(a: Option<&ContentHash>, b: Option<&ContentHash>) -> Option<bool> {
    match (a, b) {
        (Some(a), Some(b)) if a.algorithm == b.algorithm => Some(a.digest == b.digest),
        _ => None,
    }
}

/// Compares two streams byte for byte without holding more than a piece of
/// each.
pub(crate) async fn same_bytes(
    mut a: ByteStream,
    mut b: ByteStream,
    sink: Option<&dyn ProgressSink>,
) -> Result<bool> {
    let (mut left, mut right) = (Bytes::new(), Bytes::new());
    loop {
        if left.is_empty() {
            left = next_piece(&mut a).await?;
        }
        if right.is_empty() {
            right = next_piece(&mut b).await?;
        }
        match (left.is_empty(), right.is_empty()) {
            (true, true) => return Ok(true),
            (true, false) | (false, true) => return Ok(false),
            (false, false) => {
                let n = left.len().min(right.len());
                if left[..n] != right[..n] {
                    return Ok(false);
                }
                left = left.slice(n..);
                right = right.slice(n..);
                if let Some(sink) = sink {
                    sink.moved(i64::try_from(n).unwrap_or(i64::MAX));
                }
            }
        }
    }
}

/// The next piece that has bytes in it; empty at the end of the stream.
async fn next_piece(stream: &mut ByteStream) -> Result<Bytes> {
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if !chunk.is_empty() {
            return Ok(chunk);
        }
    }
    Ok(Bytes::new())
}
