//! Not one of the four: tells a watcher how each request ended
//! (ARCHITECTURE §6.4).

use std::fmt;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};

use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

/// Who is told how a store's requests ended. See [`Watch`].
///
/// Both methods are called on the task that made the request, after the
/// answer is in hand and before the caller sees it: keep them short, and
/// never fail or wait in them.
pub trait Watcher: fmt::Debug + Send + Sync + 'static {
    /// The store answered a request: the far end was reached and did what
    /// was asked.
    fn reached(&self);
    /// A request failed. Every failure is passed on, whatever its kind;
    /// which ones say something about the far end is the watcher's
    /// business.
    fn failed(&self, error: &Error);
}

/// Passes every call through unchanged, and tells a [`Watcher`] how it
/// ended.
///
/// It is how a connection's state follows real use (SPEC §8.10): it goes
/// outside the four layers, so what the watcher hears is the answer the
/// caller got, after the retries.
///
/// *Reached* means something that can only be had from the far end came
/// back:
///
/// * a plain call that succeeded;
/// * a listing, a walk or a read that delivered its first entry or chunk,
///   or ended cleanly with none. Opening one is not counted, because a
///   backend may open lazily and ask nothing until the first item is
///   wanted;
/// * a thumbnail that was a picture, and a usage with a number in it. No
///   picture and no numbers are what a backend answers without asking.
///
/// Making a direct request is never counted: signing an address asks the
/// server nothing. Declared abilities are not a request at all.
///
/// Every error is passed to [`Watcher::failed`], from a call or from the
/// middle of a stream.
#[derive(Debug)]
pub struct Watch {
    inner: Arc<dyn Store>,
    watcher: Arc<dyn Watcher>,
}

type Items<T> = Pin<Box<dyn futures_core::Stream<Item = Result<T>> + Send>>;

impl Watch {
    /// Wraps `inner`, telling `watcher` how each request ends.
    #[must_use]
    pub fn new(inner: Arc<dyn Store>, watcher: Arc<dyn Watcher>) -> Self {
        Self { inner, watcher }
    }

    fn note<T>(&self, result: Result<T>) -> Result<T> {
        match &result {
            Ok(_) => self.watcher.reached(),
            Err(error) => self.watcher.failed(error),
        }
        result
    }

    /// Errors only: an `Ok` here proves nothing.
    fn note_failure<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(error) = &result {
            self.watcher.failed(error);
        }
        result
    }

    /// Tells the watcher about a stream as it is read: reached at its
    /// first item or its clean end, failed at each error.
    fn following<T: Send + 'static>(&self, opened: Result<Items<T>>) -> Result<Items<T>> {
        let inner = self.note_failure(opened)?;
        let watcher = Arc::clone(&self.watcher);
        Ok(Box::pin(stream::unfold(
            (inner, false),
            move |(mut inner, told)| {
                let watcher = Arc::clone(&watcher);
                async move {
                    let item = inner.next().await;
                    match &item {
                        Some(Err(error)) => watcher.failed(error),
                        Some(Ok(_)) | None if !told => watcher.reached(),
                        _ => {}
                    }
                    item.map(|item| (item, (inner, true)))
                }
            },
        )))
    }
}

#[async_trait]
impl Store for Watch {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.following(self.inner.list(dir).await)
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.following(self.inner.walk(dir).await)
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.note(self.inner.stat(path).await)
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.following(self.inner.read(path, range).await)
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.note(self.inner.write(path, body, options).await)
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.note(self.inner.create_dir(path).await)
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.note(self.inner.delete(path).await)
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.note(self.inner.rename(from, to).await)
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.note(self.inner.copy(from, to).await)
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.note(self.inner.set_modified(path, time).await)
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.note(self.inner.changes(cursor).await)
    }
    async fn usage(&self) -> Result<Usage> {
        let usage = self.note_failure(self.inner.usage().await)?;
        if usage.used.is_some() || usage.available.is_some() || usage.total.is_some() {
            self.watcher.reached();
        }
        Ok(usage)
    }
    async fn probe(&self) -> Result<ProbeReport> {
        self.note(self.inner.probe().await)
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        let picture = self.note_failure(self.inner.thumbnail(path, pixels).await)?;
        if picture.is_some() {
            self.watcher.reached();
        }
        Ok(picture)
    }
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.note_failure(self.inner.direct_request(path, what).await)
    }
}
