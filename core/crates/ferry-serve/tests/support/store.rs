//! A store that watches how it is read: how many streams are open, how
//! many bytes have been pulled out of them, and which ranges were asked
//! for. Everything else goes straight to a simulated store.
//!
//! Shared by the tests inside the crate and the ones in `tests/`, neither
//! of which uses all of it.

#![allow(dead_code, unreachable_pub)]

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use ferry_store::backend::sim::SimStore;
use ferry_store::{
    Abilities, Body, ByteRange, ByteStream, ChangeCursor, ChangePage, Entry, EntryStream,
    ProbeReport, RelPath, Result, Store, Timestamp, Usage, WriteOptions, async_trait,
};
use futures_core::Stream;

/// What the watcher has seen.
#[derive(Debug, Default)]
pub struct Seen {
    /// Bytes handed out by read streams.
    pub pulled: AtomicU64,
    /// Read streams alive now.
    pub open_streams: AtomicUsize,
    /// Read streams ever opened.
    pub opened: AtomicUsize,
    /// When set, `stat` reports files without a size.
    pub hide_size: AtomicBool,
    /// The range of each read, in order.
    pub ranges: Mutex<Vec<Option<ByteRange>>>,
}

/// See the module documentation.
#[derive(Clone, Debug)]
pub struct Watched {
    /// The store underneath; put files and inject faults here.
    pub sim: SimStore,
    /// What has been seen.
    pub seen: Arc<Seen>,
}

impl Watched {
    /// A watcher over a new simulated store.
    pub fn new() -> Self {
        Self {
            sim: SimStore::new(),
            seen: Arc::new(Seen::default()),
        }
    }

    /// Bytes pulled from read streams so far.
    pub fn pulled(&self) -> u64 {
        self.seen.pulled.load(Ordering::SeqCst)
    }

    /// Read streams alive now.
    pub fn open_streams(&self) -> usize {
        self.seen.open_streams.load(Ordering::SeqCst)
    }

    /// Read streams ever opened.
    pub fn opened(&self) -> usize {
        self.seen.opened.load(Ordering::SeqCst)
    }

    /// As a shared store.
    pub fn shared(&self) -> Arc<dyn Store> {
        Arc::new(self.clone())
    }
}

struct WatchedStream {
    inner: ByteStream,
    seen: Arc<Seen>,
}

impl Stream for WatchedStream {
    type Item = Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let item = self.inner.as_mut().poll_next(cx);
        if let Poll::Ready(Some(Ok(chunk))) = &item {
            self.seen
                .pulled
                .fetch_add(chunk.len() as u64, Ordering::SeqCst);
        }
        item
    }
}

impl Drop for WatchedStream {
    fn drop(&mut self) {
        self.seen.open_streams.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Store for Watched {
    fn abilities(&self) -> Abilities {
        self.sim.abilities()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.sim.list(dir).await
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.sim.walk(dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let entry = self.sim.stat(path).await?;
        if self.seen.hide_size.load(Ordering::SeqCst) {
            return Ok(entry.with_size(None));
        }
        Ok(entry)
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let inner = self.sim.read(path, range).await?;
        if let Ok(mut ranges) = self.seen.ranges.lock() {
            ranges.push(range);
        }
        self.seen.open_streams.fetch_add(1, Ordering::SeqCst);
        self.seen.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::pin(WatchedStream {
            inner,
            seen: Arc::clone(&self.seen),
        }))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.sim.write(path, body, options).await
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.sim.create_dir(path).await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.sim.delete(path).await
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.sim.rename(from, to).await
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.sim.copy(from, to).await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.sim.set_modified(path, time).await
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.sim.changes(cursor).await
    }

    async fn usage(&self) -> Result<Usage> {
        self.sim.usage().await
    }

    async fn probe(&self) -> Result<ProbeReport> {
        self.sim.probe().await
    }
}

/// Bytes that are different at every offset in a way that is easy to
/// check: a slice read from the wrong place does not match.
pub fn pattern(len: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(&state.to_le_bytes());
    }
    out.truncate(len);
    out
}
