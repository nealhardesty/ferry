//! Reading part of a file from a store as a stream of chunks, through the
//! block cache (SPEC §9.5).
//!
//! The reader is pulled, never pushed: it asks the store for the next
//! chunk only when the connection has taken the last one, so a slow player
//! slows the store read and nothing piles up in memory. Dropping the
//! reader drops the store's stream, which is how a store read is cancelled
//! (ARCHITECTURE §6.1) when a player disconnects or seeks away.
//!
//! There are two ways to read, chosen by how much is left to send:
//!
//! * **A block or less** (a probe, an index, a piece of the head): the
//!   whole block around it is fetched and kept, by a task of its own, and
//!   every request that wants that block meanwhile waits for the one
//!   fetch. The player's next small request nearby then costs nothing.
//! * **More than a block** (playing): one stream from exactly the byte
//!   asked for, passed straight through, so a seek never waits for bytes
//!   nobody wants. Whole blocks that pass are kept on the way.

use std::sync::Arc;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use ferry_store::{Ability, ByteRange, ByteStream, Error, RelPath, Result, Store};
use futures_util::StreamExt;

use crate::cache::{Begin, BlockCache, Delivery, FileKey};
use crate::lease::Lease;

/// How long one block may take to arrive before the requests waiting for
/// it are told the store is unreachable. A store behind the timeout layer
/// (ARCHITECTURE §6.4) gives up sooner by itself.
const BLOCK_TIMEOUT: Duration = Duration::from_secs(60);

/// One file as the server reads it.
#[derive(Clone)]
pub(crate) struct FileSource {
    /// Where the file is.
    pub(crate) store: Arc<dyn Store>,
    /// Its path there.
    pub(crate) path: RelPath,
    /// The cache, and this file's key in it.
    pub(crate) cache: Arc<BlockCache>,
    /// See [`FileKey`].
    pub(crate) key: FileKey,
    /// Marked used at every chunk; ends the read when revoked.
    pub(crate) lease: Option<Arc<Lease>>,
    /// How often a read that fails part-way is picked up again.
    pub(crate) resume_attempts: u32,
    /// The wait before each such attempt.
    pub(crate) resume_backoff: Duration,
}

impl FileSource {
    fn revoked(&self) -> bool {
        self.lease.as_ref().is_some_and(|lease| lease.is_revoked())
    }

    fn ranged(&self) -> bool {
        self.store.abilities().has(Ability::RangeReads)
    }
}

/// The store's stream while one is open.
struct Open {
    stream: ByteStream,
    /// The file offset of the next byte the stream will yield.
    pos: u64,
    /// The file offset the stream was asked to stop at.
    limit: u64,
    /// The block being put together for the cache: its index and what has
    /// arrived of it. Only ever begun at a block's first byte.
    filling: Option<(u64, BytesMut)>,
}

/// Reads `start..end` of a file of `size` bytes.
pub(crate) struct FileReader {
    file: FileSource,
    size: u64,
    pos: u64,
    end: u64,
    open: Option<Open>,
    resumes_left: u32,
}

impl FileReader {
    /// A reader for `start..end`, which must lie inside `0..size`.
    pub(crate) fn new(file: FileSource, size: u64, start: u64, end: u64) -> Self {
        let resumes_left = file.resume_attempts;
        Self {
            file,
            size,
            pos: start.min(size),
            end: end.min(size),
            open: None,
            resumes_left,
        }
    }

    /// The next chunk; `None` when the range is complete.
    ///
    /// # Errors
    ///
    /// The store's error, once resumption has been tried; `Cancelled` when
    /// the registration was revoked; `Corrupt` when the file turned out
    /// shorter than its listed size.
    pub(crate) async fn next(&mut self) -> Option<Result<Bytes>> {
        loop {
            if self.pos >= self.end {
                self.open = None;
                return None;
            }
            if let Some(lease) = &self.file.lease {
                if lease.is_revoked() {
                    self.open = None;
                    return Some(Err(Error::cancelled()));
                }
                lease.touch();
            }

            if self.open.is_none() {
                match self.next_from_blocks().await {
                    Ok(Some(piece)) => return Some(Ok(piece)),
                    Ok(None) => {}
                    Err(error) => return Some(Err(error)),
                }
                if let Err(error) = self.open_store().await {
                    return Some(Err(error));
                }
            }
            let Some(open) = self.open.as_mut() else {
                continue;
            };

            match open.stream.next().await {
                Some(Ok(chunk)) if chunk.is_empty() => {}
                Some(Ok(chunk)) => {
                    let chunk_start = open.pos;
                    // Never trust a store to stop where it was asked to.
                    let room = open.limit.saturating_sub(chunk_start);
                    let chunk = if chunk.len() as u64 > room {
                        chunk.slice(..room as usize)
                    } else {
                        chunk
                    };
                    if chunk.is_empty() {
                        self.open = None;
                        continue;
                    }
                    let chunk_end = chunk_start + chunk.len() as u64;
                    open.pos = chunk_end;
                    absorb(&self.file, self.size, open, chunk_start, &chunk);

                    let from = self.pos.max(chunk_start);
                    let to = self.end.min(chunk_end);
                    if from < to {
                        self.pos = to;
                        let slice =
                            chunk.slice((from - chunk_start) as usize..(to - chunk_start) as usize);
                        return Some(Ok(slice));
                    }
                }
                Some(Err(error)) => {
                    self.open = None;
                    if error.is_retryable() && self.resumes_left > 0 {
                        self.resumes_left -= 1;
                        tokio::time::sleep(self.file.resume_backoff).await;
                        continue;
                    }
                    return Some(Err(error));
                }
                None => {
                    let reached = open.pos;
                    self.open = None;
                    if reached < self.end {
                        return Some(Err(shorter(&self.file.path)));
                    }
                }
            }
        }
    }

    /// The next piece, when it can come from a block: one that is held,
    /// or, for the last block's worth of a request, one that is fetched
    /// whole for the purpose. `None` means read the store directly.
    async fn next_from_blocks(&mut self) -> Result<Option<Bytes>> {
        let cache = &self.file.cache;
        if !cache.enabled() {
            return Ok(None);
        }
        let block_size = cache.block_size();
        let index = self.pos / block_size;
        let small = self.end - self.pos <= block_size && self.file.ranged();
        let block = if small {
            // What is left reaches into at most one more block. Ask for
            // that one now, so the two fetches overlap.
            let last = (self.end - 1) / block_size;
            if last != index {
                drop(fetch_block(&self.file, self.size, last));
            }
            match fetch_block(&self.file, self.size, index).await {
                Ok(block) => block,
                Err(error) => return Err(error),
            }
        } else {
            match cache.get(self.file.key, index) {
                Some(block) => block,
                None => return Ok(None),
            }
        };
        let offset = self.pos - index * block_size;
        let available = (block.len() as u64).saturating_sub(offset);
        let take = available.min(self.end - self.pos);
        if take == 0 {
            if small {
                return Err(shorter(&self.file.path));
            }
            return Ok(None);
        }
        self.pos += take;
        // Both are within one block, which is in memory.
        let from = offset as usize;
        Ok(Some(block.slice(from..from + take as usize)))
    }

    /// Opens the store's stream at exactly the byte wanted, to the end of
    /// what was asked for.
    async fn open_store(&mut self) -> Result<()> {
        // A store that cannot read a range is read from the beginning, and
        // what comes before the byte wanted is thrown away (or kept as
        // blocks, as it passes). Slow for a seek far into a large file; it
        // is all such a store can do.
        let (start, limit, range) = if self.file.ranged() {
            let range = ByteRange::new(self.pos, self.end - self.pos);
            (self.pos, self.end, Some(range))
        } else {
            (0, self.end, None)
        };
        let stream = self.file.store.read(&self.file.path, range).await?;
        self.open = Some(Open {
            stream,
            pos: start,
            limit,
            filling: None,
        });
        Ok(())
    }
}

fn shorter(path: &RelPath) -> Error {
    Error::corrupt("the file is shorter than the store said it was").with_path(path)
}

/// One whole block of the file, from memory or from the store.
///
/// The future returned only *waits*. The fetch itself is begun here,
/// before the future is first polled, and runs in a task of its own that
/// every request wanting the block shares: it finishes, and the block is
/// kept, even if the request that started it goes away, and a request
/// that starts while it is under way does not go to the store again.
fn fetch_block(
    file: &FileSource,
    size: u64,
    index: u64,
) -> impl Future<Output = Result<Bytes>> + Send + 'static {
    let begun = file.cache.begin(file.key, index);
    let arrival = match begun {
        Begin::Hit(block) => Err(block),
        Begin::Join(arrival) => Ok(arrival),
        Begin::Lead(delivery, arrival) => {
            tokio::spawn(deliver_block(file.clone(), size, index, delivery));
            Ok(arrival)
        }
    };
    async move {
        let mut arrival = match arrival {
            Ok(arrival) => arrival,
            Err(block) => return Ok(block),
        };
        let arrived = arrival
            .wait_for(Option::is_some)
            .await
            .map(|result| result.clone());
        match arrived {
            Ok(Some(result)) => result,
            // The fetching task was torn down with the runtime.
            _ => Err(Error::cancelled()),
        }
    }
}

/// Fetches one block and hands it to the cache and to everyone waiting.
async fn deliver_block(file: FileSource, size: u64, index: u64, delivery: Delivery) {
    let block_size = file.cache.block_size();
    let start = index.saturating_mul(block_size);
    let length = block_size.min(size.saturating_sub(start));
    let fetch = async {
        let mut resumes_left = file.resume_attempts;
        loop {
            match read_block(&file, start, length).await {
                // Only a read that began and then broke is tried again
                // here; one that never began is the retry layer's to
                // repeat (ARCHITECTURE §6.4).
                Err((error, true)) if error.is_retryable() && resumes_left > 0 => {
                    resumes_left -= 1;
                    tokio::time::sleep(file.resume_backoff).await;
                }
                Err((error, _)) => return Err(error),
                Ok(block) => return Ok(block),
            }
        }
    };
    let result = match tokio::time::timeout(BLOCK_TIMEOUT, fetch).await {
        Ok(result) => result,
        Err(_) => Err(Error::timeout(BLOCK_TIMEOUT)),
    };
    file.cache.finish(file.key, index, &delivery, result);
}

/// Reads `length` bytes at `start` into memory. The flag in the error
/// says whether the read had begun.
async fn read_block(
    file: &FileSource,
    start: u64,
    length: u64,
) -> std::result::Result<Bytes, (Error, bool)> {
    let range = ByteRange::new(start, length);
    let mut stream = file
        .store
        .read(&file.path, Some(range))
        .await
        .map_err(|error| (error, false))?;
    // A block is at most a few hundred kilobytes.
    let mut block = BytesMut::with_capacity(length as usize);
    while (block.len() as u64) < length {
        if file.revoked() {
            return Err((Error::cancelled(), true));
        }
        match stream.next().await {
            Some(Ok(chunk)) => {
                let room = (length - block.len() as u64) as usize;
                block.extend_from_slice(&chunk[..chunk.len().min(room)]);
            }
            Some(Err(error)) => return Err((error, true)),
            None => return Err((shorter(&file.path), true)),
        }
    }
    Ok(block.freeze())
}

/// Adds a chunk that begins at `chunk_start` to the block being put
/// together, and hands each block that completes to the cache.
fn absorb(file: &FileSource, size: u64, open: &mut Open, chunk_start: u64, chunk: &Bytes) {
    if !file.cache.enabled() {
        return;
    }
    let block_size = file.cache.block_size();
    let mut offset = 0_u64;
    let len = chunk.len() as u64;
    while offset < len {
        let at = chunk_start + offset;
        let index = at / block_size;
        let within = at % block_size;
        let block_len = block_size.min(size.saturating_sub(index * block_size));
        let take = (block_size - within).min(len - offset);
        // Everything here is at most one block long, which is in memory.
        let piece = chunk.slice(offset as usize..(offset + take) as usize);
        offset += take;

        if within == 0 {
            if take == block_len {
                // The store's chunk is exactly the block: keep it as it is.
                file.cache.insert(file.key, index, piece);
                open.filling = None;
                continue;
            }
            open.filling = Some((index, BytesMut::with_capacity(block_len as usize)));
        }
        let complete = match &mut open.filling {
            Some((filling, buffer)) if *filling == index => {
                buffer.extend_from_slice(&piece);
                buffer.len() as u64 >= block_len
            }
            _ => false,
        };
        if complete && let Some((_, buffer)) = open.filling.take() {
            file.cache.insert(file.key, index, buffer.freeze());
        }
    }
}

/// Reads a whole file whose size the store does not report, as it comes.
/// No cache and no resumption: without a size there is no telling where a
/// second attempt should begin.
pub(crate) async fn read_unsized(file: &FileSource) -> Result<ByteStream> {
    let stream = file.store.read(&file.path, None).await?;
    let lease = file.lease.clone();
    Ok(Box::pin(stream.map(move |item| {
        if let Some(lease) = &lease {
            if lease.is_revoked() {
                return Err(Error::cancelled());
            }
            lease.touch();
        }
        item
    })))
}
