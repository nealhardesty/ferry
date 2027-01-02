//! Layer 4: the timeout (ARCHITECTURE §6.4).

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use tokio::time::Instant;

use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

tokio::task_local! {
    /// The last moment the call under way is known to have moved on.
    static AT_WORK: Arc<Mutex<Instant>>;
}

/// Said by a store in the middle of one call that is as long as a file is
/// large, such as a copy the server makes by itself, whenever it has got
/// further. The allowance begins anew.
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) fn still_moving() {
    let _ = AT_WORK.try_with(|last| {
        *last.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    });
}

/// Fails a request that makes no progress for too long.
///
/// *No progress*, not *too slow*: a large transfer may take an hour, and
/// that is fine as long as bytes keep moving.
///
/// * A plain call must answer within the allowance, or get further within
///   it where the store can say so ([`still_moving`]).
/// * A listing or a read must open within it, and then each next entry or
///   chunk must arrive within it.
/// * A write must keep taking bytes from its body: the allowance restarts
///   whenever the store asks for the next chunk, and applies once more
///   between the last chunk and the answer.
///
/// A timeout is `Unreachable` with [`Reason::Timeout`](crate::Reason::Timeout):
/// retryable, and shown as *waiting*, not
/// *failed* (ARCHITECTURE §5.1). The request that timed out is dropped,
/// which cancels it.
#[derive(Debug)]
pub struct Timeout {
    inner: Arc<dyn Store>,
    allowance: Duration,
}

/// A probe is a few dozen requests; it gets this many allowances in all.
const PROBE_ALLOWANCES: u32 = 20;

impl Timeout {
    /// Wraps `inner`, allowing `allowance` without progress.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, allowance: Duration) -> Self {
        Self { inner, allowance }
    }

    pub(super) async fn within<T>(
        &self,
        path: &RelPath,
        call: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let last = Arc::new(Mutex::new(Instant::now()));
        let call = AT_WORK.scope(Arc::clone(&last), call);
        self.while_it_moves(path, &last, call).await
    }

    /// Waits for `call` until the allowance has passed since `last`, which
    /// whoever makes progress moves on.
    async fn while_it_moves<T>(
        &self,
        path: &RelPath,
        last: &Mutex<Instant>,
        call: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::pin!(call);
        loop {
            let deadline = *last.lock().unwrap_or_else(PoisonError::into_inner) + self.allowance;
            tokio::select! {
                biased;
                result = &mut call => return result,
                () = tokio::time::sleep_until(deadline) => {
                    let moved = *last.lock().unwrap_or_else(PoisonError::into_inner) + self.allowance;
                    if moved <= deadline {
                        return Err(Error::timeout(self.allowance).with_path(path));
                    }
                }
            }
        }
    }

    /// Applies the allowance to each item of a stream. After a timeout the
    /// stream yields the error and ends.
    fn pacing<T: Send + 'static>(
        &self,
        path: &RelPath,
        inner: std::pin::Pin<Box<dyn futures_core::Stream<Item = Result<T>> + Send>>,
    ) -> std::pin::Pin<Box<dyn futures_core::Stream<Item = Result<T>> + Send>> {
        let allowance = self.allowance;
        let path = path.clone();
        Box::pin(stream::unfold(Some(inner), move |state| {
            let path = path.clone();
            async move {
                let mut inner = state?;
                match tokio::time::timeout(allowance, inner.next()).await {
                    Ok(Some(item)) => Some((item, Some(inner))),
                    Ok(None) => None,
                    Err(_) => Some((Err(Error::timeout(allowance).with_path(&path)), None)),
                }
            }
        }))
    }
}

#[async_trait]
impl Store for Timeout {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let listing = self.within(dir, self.inner.list(dir)).await?;
        Ok(self.pacing(dir, listing))
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let walking = self.within(dir, self.inner.walk(dir)).await?;
        Ok(self.pacing(dir, walking))
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.within(path, self.inner.stat(path)).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let reading = self.within(path, self.inner.read(path, range)).await?;
        Ok(self.pacing(path, reading))
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        // Progress is the store asking its body for more. Note the moment
        // of each chunk, and fail only when the allowance passes with no
        // new moment.
        let last = Arc::new(Mutex::new(Instant::now()));
        let noted = Arc::clone(&last);
        let body = body.map_stream(move |chunks| {
            let noted = Arc::clone(&noted);
            Box::pin(chunks.inspect(move |_| {
                *noted.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
            }))
        });
        // After the last chunk the store may still have much to do: put it
        // on the disk, add it up. It says so ([`still_moving`]).
        let write = AT_WORK.scope(Arc::clone(&last), self.inner.write(path, body, options));
        self.while_it_moves(path, &last, write).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.within(path, self.inner.create_dir(path)).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.within(path, self.inner.delete(path)).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.within(from, self.inner.rename(from, to)).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.within(from, self.inner.copy(from, to)).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.within(path, self.inner.set_modified(path, time)).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.within(&RelPath::root(), self.inner.changes(cursor))
            .await
    }
    async fn usage(&self) -> Result<Usage> {
        self.within(&RelPath::root(), self.inner.usage()).await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        let allowance = self.allowance.saturating_mul(PROBE_ALLOWANCES);
        match tokio::time::timeout(allowance, self.inner.probe()).await {
            Ok(result) => result,
            Err(_) => Err(Error::timeout(allowance)),
        }
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        // One answer, fetched whole and bounded in size: the allowance is
        // for all of it.
        self.within(path, self.inner.thumbnail(path, pixels)).await
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.within(path, self.inner.direct_request(path, what))
            .await
    }
}
