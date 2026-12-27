//! Layer 2: the concurrency limit (ARCHITECTURE §6.4).

use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, Timestamp};
use crate::error::{Error, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

/// How long a request waits for a slot while nothing on its connection
/// moves before it is let through over the limit (see [`Limit`]).
pub const STALL: Duration = Duration::from_secs(2);

thread_local! {
    /// The limits whose slot-holding calls are being polled on this thread
    /// right now, innermost last.
    static INSIDE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// Marks this thread as inside a call that holds a slot of one limit, for
/// as long as it lives.
struct Inside;

impl Inside {
    fn enter(limit: usize) -> Self {
        INSIDE.with(|inside| inside.borrow_mut().push(limit));
        Self
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.with(|inside| {
            inside.borrow_mut().pop();
        });
    }
}

#[derive(Debug)]
struct State {
    slots: Arc<Semaphore>,
    /// Goes up whenever anything holding a slot moves: a call ends, a
    /// stream yields, a write takes a piece of its body, a slot is given
    /// back, a request is let through over the limit.
    moved: AtomicU64,
    /// Calls in flight that need nothing more from this limit to finish.
    calls: AtomicUsize,
    /// How many requests were ever let through over the limit.
    let_through: AtomicU64,
}

impl State {
    fn moved(&self) {
        self.moved.fetch_add(1, Ordering::AcqRel);
    }
}

/// A number of slots shared by everything that talks to one connection.
///
/// Clones share the slots. Give every location on the same server or
/// account a clone of the same limit.
#[derive(Clone, Debug)]
pub struct ConcurrencyLimit {
    state: Arc<State>,
    permits: usize,
}

/// What a request holds while it is in flight.
enum Slot {
    /// One of the limit's slots.
    Held {
        _permit: OwnedSemaphorePermit,
        state: Arc<State>,
    },
    /// Nothing: the request was let through over the limit because nothing
    /// was moving.
    Extra { state: Arc<State> },
    /// Nothing: the request is part of a call that already holds a slot.
    Riding,
}

impl Drop for Slot {
    fn drop(&mut self) {
        match self {
            Self::Held { state, .. } | Self::Extra { state } => state.moved(),
            Self::Riding => {}
        }
    }
}

/// Counts a call that will finish by itself, while it is in flight.
struct Call<'a>(&'a State);

impl<'a> Call<'a> {
    fn begin(state: &'a State) -> Self {
        state.calls.fetch_add(1, Ordering::AcqRel);
        Self(state)
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.0.calls.fetch_sub(1, Ordering::AcqRel);
        self.0.moved();
    }
}

impl ConcurrencyLimit {
    /// A limit of `permits` parallel requests (at least one).
    #[must_use]
    pub fn new(permits: usize) -> Self {
        let permits = permits.clamp(1, Semaphore::MAX_PERMITS);
        Self {
            state: Arc::new(State {
                slots: Arc::new(Semaphore::new(permits)),
                moved: AtomicU64::new(0),
                calls: AtomicUsize::new(0),
                let_through: AtomicU64::new(0),
            }),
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
        self.state.slots.available_permits()
    }

    /// How many requests have ever been let through over the limit
    /// because nothing was moving (see [`Limit`]). Each one is a caller
    /// that held a stream open and asked for more: worth finding.
    #[must_use]
    pub fn let_through(&self) -> u64 {
        self.state.let_through.load(Ordering::Acquire)
    }

    fn id(&self) -> usize {
        Arc::as_ptr(&self.state) as usize
    }

    /// Whether the code running now is inside a call that holds one of
    /// these slots.
    fn is_inside(&self) -> bool {
        let id = self.id();
        INSIDE.with(|inside| inside.borrow().contains(&id))
    }

    async fn acquire(&self) -> Result<Slot> {
        if self.is_inside() {
            return Ok(Slot::Riding);
        }
        let state = &self.state;
        let wait = Arc::clone(&state.slots).acquire_owned();
        tokio::pin!(wait);
        let mut seen = state.moved.load(Ordering::Acquire);
        loop {
            tokio::select! {
                biased;
                permit = &mut wait => {
                    // The semaphore is never closed; if it somehow were,
                    // that is a bug here and not a reason to panic in the
                    // app.
                    let permit = permit
                        .map_err(|_| Error::internal("the concurrency limit was closed"))?;
                    return Ok(Slot::Held { _permit: permit, state: Arc::clone(state) });
                }
                () = tokio::time::sleep(STALL) => {
                    // Every slot is taken, and for a whole `STALL` no call
                    // was in flight and nothing holding a slot moved: the
                    // holders are streams nobody is reading, and whoever
                    // should read them may well be waiting here. One
                    // request goes through; that counts as movement, so
                    // the next waits to see what it changed.
                    let stuck = state.calls.load(Ordering::Acquire) == 0
                        && state
                            .moved
                            .compare_exchange(seen, seen + 1, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok();
                    if stuck {
                        state.let_through.fetch_add(1, Ordering::AcqRel);
                        return Ok(Slot::Extra { state: Arc::clone(state) });
                    }
                    seen = state.moved.load(Ordering::Acquire);
                }
            }
        }
    }

    /// Runs a call that holds a slot. What the call itself asks of this
    /// limit while it is being polled rides on its slot.
    async fn inside<T>(&self, call: impl Future<Output = T>) -> T {
        let id = self.id();
        let mut call = std::pin::pin!(call);
        std::future::poll_fn(|context| {
            let _inside = Inside::enter(id);
            call.as_mut().poll(context)
        })
        .await
    }

    /// A call that needs nothing more from this limit to finish.
    async fn call<T>(&self, call: impl Future<Output = Result<T>>) -> Result<T> {
        let _slot = self.acquire().await?;
        let _counted = Call::begin(&self.state);
        self.inside(call).await
    }

    /// A call that answers with a stream, which keeps the slot.
    async fn stream<T: Send + 'static>(
        &self,
        open: impl Future<Output = Result<Streamed<T>>>,
    ) -> Result<Streamed<T>> {
        let slot = self.acquire().await?;
        let opened = {
            let _counted = Call::begin(&self.state);
            self.inside(open).await?
        };
        let state = Arc::clone(&self.state);
        Ok(Box::pin(opened.map(move |item| {
            let _held = &slot;
            state.moved();
            item
        })))
    }
}

type Streamed<T> = std::pin::Pin<Box<dyn futures_core::Stream<Item = T> + Send>>;

/// Caps the number of requests in flight to one connection.
///
/// A slot is held for the whole of a call, and by a listing or a read for
/// as long as its stream is alive: an open download is a request in
/// flight. Waiting for a slot is cancelled by dropping the call, like
/// everything else.
///
/// # Nobody waits for themselves
///
/// A stream holds its slot until it is dropped, so a caller that keeps a
/// stream open and asks for more can be waiting for a slot that only it
/// can give back. Several listings of one vault did exactly that: each
/// held the listing of the encrypted folder open while it asked about
/// every entry in it, four of them took the four slots, and nothing on
/// that connection was ever answered again (SPEC §27, 2026-12-23). Two
/// rules make that impossible, whatever the caller does:
///
/// * **A request made from inside a call that holds a slot rides on that
///   slot.** A write whose body is read from the same connection (a copy
///   between two folders of one server) is one slot, not two. "Inside"
///   means while the call is being polled, on the same thread: a body
///   that is opened lazily by the write that consumes it.
/// * **When nothing moves, the limit gives way.** A request that has
///   waited [`STALL`] for a slot, during which no call on the connection
///   was in flight, no open stream yielded anything, no write took a piece
///   of its body and no slot came back, is let through over the limit.
///   One at a time: letting one through counts as movement. A connection
///   that is merely busy (downloads that are being read) moves all the
///   time, and its waiters wait as before.
///
/// The limit is a courtesy to the server; an answer is owed to the person.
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

#[async_trait]
impl Store for Limit {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.limit.stream(self.inner.list(dir)).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.limit.stream(self.inner.walk(dir)).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.limit.call(self.inner.stat(path)).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.limit.stream(self.inner.read(path, range)).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        // Not counted as a call that finishes by itself: a write goes only
        // as fast as its body, and its body may be waiting for a slot. It
        // moves when it takes a piece.
        let _slot = self.limit.acquire().await?;
        let state = Arc::clone(&self.limit.state);
        let body = body.map_stream(move |chunks| {
            let state = Arc::clone(&state);
            Box::pin(chunks.inspect(move |_| state.moved()))
        });
        self.limit
            .inside(self.inner.write(path, body, options))
            .await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.limit.call(self.inner.create_dir(path)).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.limit.call(self.inner.delete(path)).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.limit.call(self.inner.rename(from, to)).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.limit.call(self.inner.copy(from, to)).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.limit.call(self.inner.set_modified(path, time)).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.limit.call(self.inner.changes(cursor)).await
    }
    async fn usage(&self) -> Result<Usage> {
        self.limit.call(self.inner.usage()).await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        // A probe is many small requests, one or two at a time. It takes
        // one slot for its whole length.
        self.limit.call(self.inner.probe()).await
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        self.limit.call(self.inner.thumbnail(path, pixels)).await
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.limit.call(self.inner.direct_request(path, what)).await
    }
}
