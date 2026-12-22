//! Layer 2: the concurrency limit (ARCHITECTURE §6.4).

use std::sync::Arc;

use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Result};
use crate::path::RelPath;
use crate::store::{ChangeCursor, ChangePage, ProbeReport, Store, Usage, WriteOptions};

/// A number of slots shared by everything that talks to one connection.
///
/// Clones share the slots. Give every location on the same server or
/// account a clone of the same limit.
#[derive(Clone, Debug)]
pub struct ConcurrencyLimit {
    slots: Arc<Semaphore>,
    permits: usize,
}

impl ConcurrencyLimit {
    /// A limit of `permits` parallel requests (at least one).
    #[must_use]
    pub fn new(permits: usize) -> Self {
        let permits = permits.clamp(1, Semaphore::MAX_PERMITS);
        Self {
            slots: Arc::new(Semaphore::new(permits)),
            permits,
        }
    }

    /// How many requests may run at once.
    #[must_use]
    pub fn permits(&self) -> usize {
        self.permits
    }

    /// How many slots are free right now.
    #[must_use]
    pub fn available(&self) -> usize {
        self.slots.available_permits()
    }

    async fn acquire(&self) -> Result<OwnedSemaphorePermit> {
        // The semaphore is never closed; if it somehow were, that is a bug
        // here and not a reason to panic in the app.
        Arc::clone(&self.slots)
            .acquire_owned()
            .await
            .map_err(|_| Error::internal("the concurrency limit was closed"))
    }
}

/// Caps the number of requests in flight to one connection.
///
/// A slot is held for the whole of a call, and by a listing or a read for
/// as long as its stream is alive: an open download is a request in
/// flight. Waiting for a slot is cancelled by dropping the call, like
/// everything else.
///
/// Because a stream holds its slot until it is dropped, a caller that keeps
/// more streams open than there are slots, and then asks for one more,
/// waits for itself. Finish or drop a stream before starting more work
/// than the limit allows.
#[derive(Debug)]
pub struct Limit {
    inner: Arc<dyn Store>,
    limit: ConcurrencyLimit,
}

impl Limit {
    /// Wraps `inner`, drawing slots from `limit`.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, limit: ConcurrencyLimit) -> Self {
        Self { inner, limit }
    }
}

/// Keeps `permit` alive exactly as long as the stream.
fn holding<T: Send + 'static>(
    stream: std::pin::Pin<Box<dyn futures_core::Stream<Item = T> + Send>>,
    permit: OwnedSemaphorePermit,
) -> std::pin::Pin<Box<dyn futures_core::Stream<Item = T> + Send>> {
    Box::pin(stream.map(move |item| {
        let _held = &permit;
        item
    }))
}

#[async_trait]
impl Store for Limit {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let permit = self.limit.acquire().await?;
        Ok(holding(self.inner.list(dir).await?, permit))
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let permit = self.limit.acquire().await?;
        Ok(holding(self.inner.walk(dir).await?, permit))
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let _permit = self.limit.acquire().await?;
        self.inner.stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let permit = self.limit.acquire().await?;
        Ok(holding(self.inner.read(path, range).await?, permit))
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        let _permit = self.limit.acquire().await?;
        self.inner.write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        let _permit = self.limit.acquire().await?;
        self.inner.create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        let _permit = self.limit.acquire().await?;
        self.inner.delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let _permit = self.limit.acquire().await?;
        self.inner.rename(from, to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let _permit = self.limit.acquire().await?;
        self.inner.copy(from, to).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let _permit = self.limit.acquire().await?;
        self.inner.set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        let _permit = self.limit.acquire().await?;
        self.inner.changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        let _permit = self.limit.acquire().await?;
        self.inner.usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        // A probe is many small requests, one or two at a time. It takes
        // one slot for its whole length.
        let _permit = self.limit.acquire().await?;
        self.inner.probe().await
    }
}
