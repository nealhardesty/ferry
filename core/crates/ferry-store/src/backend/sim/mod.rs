//! The simulated store (ARCHITECTURE §7.7): an in-memory backend that
//! exists for tests.
//!
//! * **Every ability switches on its own** ([`SimStore::set_ability`]): no
//!   modified times, no rename, case-blind names, no empty folders, no
//!   stable IDs, no version tags, writes that are not atomic, and so on.
//!   The store then *behaves* that way, so the engine can be tested against
//!   an S3-shaped or a FAT-shaped store without either.
//! * **It fails on command** ([`Fault`]): before, in the middle of, or after
//!   any operation, on chosen paths, after any number of calls, once or for
//!   ever, with any error or with a delay.
//! * **It is deterministic.** Time is a counter that moves at each change,
//!   identities and versions are counters, listings are sorted. The same
//!   calls give the same store, byte for byte.
//! * **It keeps a log** of every call ([`SimStore::log`]) that tests assert
//!   on, and counts how many calls were in flight at once.
//! * **It is cheap.** The tree is persistent: [`SimStore::fork`] and
//!   [`SimStore::snapshot`] copy one pointer, and a change copies only the
//!   folders on the way to it. File contents are reference-counted.
//!
//! It defines, together with the conformance suite, what a store is: a real
//! backend is correct when it passes the same suite this one does.
//!
//! ```
//! # async fn demo() -> ferry_store::Result<()> {
//! use ferry_store::backend::sim::{Fault, Op, SimStore, When};
//! use ferry_store::{Ability, ErrorKind, RelPath, Store, StoreExt};
//!
//! let store = SimStore::new();
//! store.set_ability(Ability::AtomicWrites, false);
//! store.inject(Fault::transient().on(Op::Write).once().when(When::Mid(2)));
//!
//! let path = RelPath::new("a.txt")?;
//! let failed = store.write_bytes(&path, "hello".into()).await.unwrap_err();
//! assert_eq!(failed.kind(), ErrorKind::Unreachable);
//! // Without atomic writes, the two bytes that arrived are there to see.
//! assert_eq!(store.get(&path).as_deref(), Some(&b"he"[..]));
//! # Ok(())
//! # }
//! # tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(demo()).unwrap();
//! ```

mod fault;
mod tree;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures_util::{StreamExt, stream};

use crate::ability::{Abilities, Ability};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, StoreId, Timestamp};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    Change, ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, Thumbnail, Usage,
    WriteOptions,
};

pub use fault::{Fault, Op, OpRecord, OpSet, When, injected};
pub use tree::{SimItem, SimSnapshot};

use fault::Verdict;
use tree::{FeedItem, NodeKind, Tree};

/// The simulated store. See the [module documentation](self).
///
/// A `SimStore` is a handle: clones share one store, as two references to
/// the same server would. For an independent copy use [`fork`](Self::fork).
#[derive(Clone)]
pub struct SimStore {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<State>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

#[derive(Clone)]
struct State {
    tree: Tree,
    faults: Vec<Fault>,
    latency: Duration,
    seq: u64,
    log: Vec<OpRecord>,
    logging: bool,
    chunk_size: usize,
    feed_page: usize,
    /// The pictures this store "drew" of its files, by path
    /// ([`SimStore::set_thumbnail`]).
    thumbnails: BTreeMap<String, Bytes>,
    /// Whether [`Store::direct_request`] answers
    /// ([`SimStore::set_direct`]).
    direct: bool,
    /// A folder that is another disk ([`SimStore::set_other_disk`]).
    other_disk: Option<RelPath>,
}

/// Counts a call (or a stream it returned) as in flight until dropped.
struct InFlight(Arc<Shared>);

impl InFlight {
    fn new(shared: &Arc<Shared>) -> Self {
        let now = shared.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        shared.max_in_flight.fetch_max(now, Ordering::SeqCst);
        Self(Arc::clone(shared))
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One call in progress: its number, what the faults decided, and the
/// marker that counts it as in flight.
struct Call {
    seq: u64,
    op: Op,
    path: RelPath,
    to: Option<RelPath>,
    verdict: Verdict,
    in_flight: InFlight,
}

impl Default for SimStore {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for SimStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with(|state| {
            f.debug_struct("SimStore")
                .field("abilities", &state.tree.abilities)
                .field("used", &state.tree.used)
                .field("calls", &state.seq)
                .field("faults", &state.faults.len())
                .finish()
        })
    }
}

impl SimStore {
    /// An empty store that can do everything ([`Abilities::all`]).
    #[must_use]
    pub fn new() -> Self {
        Self::with_abilities(Abilities::all())
    }

    /// An empty store with the given abilities.
    #[must_use]
    pub fn with_abilities(abilities: Abilities) -> Self {
        Self::from_state(State {
            tree: Tree::new(abilities.coherent()),
            faults: Vec::new(),
            latency: Duration::ZERO,
            seq: 0,
            log: Vec::new(),
            logging: true,
            chunk_size: 64 * 1024,
            feed_page: 1_000,
            thumbnails: BTreeMap::new(),
            direct: false,
            other_disk: None,
        })
    }

    fn from_state(state: State) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(state),
                in_flight: AtomicUsize::new(0),
                max_in_flight: AtomicUsize::new(0),
            }),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        // A panic while the lock was held can only have come from a test's
        // own assertion; the data is still whole.
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        f(&mut state)
    }

    // ---- copies ----------------------------------------------------------

    /// An independent store with the same files, abilities, clock and
    /// settings: what this store would be if history forked here. The copy
    /// starts with an empty log, no faults and no change history. Costs
    /// one pointer however large the tree is.
    #[must_use]
    pub fn fork(&self) -> Self {
        let mut state = self.with(|state| State {
            tree: state.tree.clone(),
            faults: Vec::new(),
            latency: state.latency,
            seq: 0,
            log: Vec::new(),
            logging: state.logging,
            chunk_size: state.chunk_size,
            feed_page: state.feed_page,
            thumbnails: state.thumbnails.clone(),
            direct: state.direct,
            other_disk: state.other_disk.clone(),
        });
        state.tree.feed.clear();
        state.tree.feed_base = 0;
        Self::from_state(state)
    }

    /// The files as they are now. Costs one pointer.
    #[must_use]
    pub fn snapshot(&self) -> SimSnapshot {
        self.with(|state| SimSnapshot {
            root: Arc::clone(&state.tree.root),
            used: state.tree.used,
        })
    }

    /// Puts the files back as they were at `snapshot`. Abilities, faults,
    /// the clock and the log are untouched. The change feed is reset, as a
    /// server restored from a backup would reset it.
    pub fn restore(&self, snapshot: &SimSnapshot) {
        self.with(|state| {
            state.tree.root = Arc::clone(&snapshot.root);
            state.tree.used = snapshot.used;
            state.tree.rekey();
            state.tree.prune_all();
            state.tree.recount();
            state.tree.feed_base += state.tree.feed.len() as u64 + 1;
            state.tree.feed.clear();
        });
    }

    // ---- abilities and settings ------------------------------------------

    /// Replaces the abilities, made coherent first
    /// ([`Abilities::coherent`]): switching modified times off switches
    /// setting them off too. The store behaves accordingly from the next
    /// call. Existing content is re-matched under the new name rules: where
    /// two names now collide, the first in sort order stays; where empty
    /// folders are no longer possible, they go.
    pub fn set_abilities(&self, abilities: Abilities) {
        self.with(|state| {
            state.tree.abilities = abilities.coherent();
            state.tree.rekey();
            state.tree.prune_all();
            state.tree.recount();
        });
    }

    /// Switches one ability on or off.
    pub fn set_ability(&self, ability: Ability, on: bool) {
        let mut abilities = self.abilities();
        abilities.set(ability, on);
        self.set_abilities(abilities);
    }

    /// Limits the store to `bytes` of content, or lifts the limit. A write
    /// that would exceed it fails as `Quota`.
    pub fn set_capacity(&self, bytes: Option<u64>) {
        self.with(|state| state.tree.capacity = bytes);
    }

    /// Sets the size of the chunks `read` yields. Default 64 KiB.
    pub fn set_chunk_size(&self, bytes: usize) {
        self.with(|state| state.chunk_size = bytes.max(1));
    }

    /// Makes [`Store::direct_request`] answer, as a store that can hand
    /// transfers to the system does. Off by default.
    pub fn set_direct(&self, on: bool) {
        self.with(|state| state.direct = on);
    }

    /// Makes a folder another disk, as a mounted one is: a rename into it
    /// or out of it fails with [`Reason::AnotherDisk`], and inside it works.
    pub fn set_other_disk(&self, folder: Option<&RelPath>) {
        self.with(|state| state.other_disk = folder.cloned());
    }

    /// Sets how many changes one page of the change feed holds. Default
    /// 1000.
    pub fn set_feed_page(&self, changes: usize) {
        self.with(|state| state.feed_page = changes.max(1));
    }

    /// Forgets the change history, so that every cursor handed out so far
    /// is too old and the next `changes` call reports a reset.
    pub fn expire_feed(&self) {
        self.with(|state| {
            state.tree.feed_base += state.tree.feed.len() as u64 + 1;
            state.tree.feed.clear();
        });
    }

    // ---- the clock -------------------------------------------------------

    /// The simulated time. It starts at a fixed moment and moves only when
    /// the store changes or a test moves it.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.with(|state| Timestamp::from_millis(state.tree.clock))
    }

    /// Moves the clock forward (or back).
    pub fn advance_clock(&self, millis: i64) {
        self.with(|state| state.tree.clock += millis);
    }

    /// Sets how far the clock moves at each change. The default, 5
    /// seconds, is beyond the 2-second tolerance of SPEC §3, so successive
    /// changes always differ in time; set it lower to test what happens
    /// when they do not.
    pub fn set_tick_ms(&self, millis: i64) {
        self.with(|state| state.tree.tick_ms = millis);
    }

    // ---- faults ----------------------------------------------------------

    /// Adds a fault. Faults are consulted in the order they were added.
    pub fn inject(&self, fault: Fault) {
        self.with(|state| state.faults.push(fault));
    }

    /// Removes every fault.
    pub fn clear_faults(&self) {
        self.with(|state| state.faults.clear());
    }

    /// Lets `calls` more calls through and fails every call after that
    /// with `error`, until [`clear_faults`](Self::clear_faults): the store
    /// goes away mid-run. This is how "interruption is safe" (SPEC §7, P4)
    /// is tested: for every possible `calls`, run, clear, run again.
    pub fn fail_after(&self, calls: u64, error: Error) {
        self.inject(Fault::fail(error).skip(calls));
    }

    /// Delays every call by `latency` of Tokio time.
    pub fn set_latency(&self, latency: Duration) {
        self.with(|state| state.latency = latency);
    }

    // ---- the log ---------------------------------------------------------

    /// Every call so far, in the order they finished.
    #[must_use]
    pub fn log(&self) -> Vec<OpRecord> {
        self.with(|state| state.log.clone())
    }

    /// Returns the log and empties it.
    pub fn take_log(&self) -> Vec<OpRecord> {
        self.with(|state| std::mem::take(&mut state.log))
    }

    /// Turns the log off (for long benchmarks) or back on.
    pub fn set_logging(&self, on: bool) {
        self.with(|state| state.logging = on);
    }

    /// How many calls have begun since the store was made.
    #[must_use]
    pub fn calls(&self) -> u64 {
        self.with(|state| state.seq)
    }

    /// How many logged calls were of `op`.
    #[must_use]
    pub fn count(&self, op: Op) -> usize {
        self.with(|state| state.log.iter().filter(|record| record.op == op).count())
    }

    /// The largest number of calls (and streams they returned) that were
    /// ever in flight at once.
    #[must_use]
    pub fn max_in_flight(&self) -> usize {
        self.shared.max_in_flight.load(Ordering::SeqCst)
    }

    /// How many calls and streams are in flight now.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.shared.in_flight.load(Ordering::SeqCst)
    }

    // ---- edits from outside ----------------------------------------------
    //
    // These stand for another device or another program changing the
    // store. They bypass faults, latency, the log and the read-only checks,
    // and they do appear in the change feed.

    /// Puts a file in place, creating parent folders and replacing any
    /// file there.
    ///
    /// # Errors
    ///
    /// When a folder is in the way, a parent is a file, or the store is
    /// full.
    pub fn put(&self, path: &RelPath, content: impl Into<Bytes>) -> Result<Entry> {
        let content = content.into();
        self.with(|state| state.tree.put(path, content, None))
    }

    /// Gives the file at `path` a picture of the store's own, as Drive has
    /// of its files, and has the store declare that it keeps them
    /// ([`Abilities::thumbnails`]). The picture stays with the path, not
    /// the file: a test sets it for the file it means.
    pub fn set_thumbnail(&self, path: &RelPath, picture: impl Into<Bytes>) {
        let picture = picture.into();
        self.with(|state| {
            state.tree.abilities.thumbnails = true;
            state.thumbnails.insert(path.as_str().to_owned(), picture);
        });
    }

    /// As [`put`](Self::put), with a chosen modified time.
    ///
    /// # Errors
    ///
    /// As [`put`](Self::put).
    pub fn put_at(
        &self,
        path: &RelPath,
        content: impl Into<Bytes>,
        modified: Timestamp,
    ) -> Result<Entry> {
        let content = content.into();
        self.with(|state| state.tree.put(path, content, Some(modified)))
    }

    /// Creates a folder and its parents, even on a store without empty
    /// folders (where it lasts until the next change prunes it).
    ///
    /// # Errors
    ///
    /// When something that is not a folder is in the way.
    pub fn mkdir(&self, path: &RelPath) -> Result<()> {
        self.with(|state| {
            let had = state.tree.abilities;
            state.tree.abilities.set(Ability::EmptyFolders, true);
            state.tree.abilities.set(Ability::Write, true);
            let made = state.tree.create_dir(path);
            state.tree.abilities = had;
            made
        })
    }

    /// The stable ID of the top folder, as a listing would report it, or
    /// `None` when the store keeps no IDs. No call is counted or logged.
    #[must_use]
    pub fn top_id(&self) -> Option<String> {
        self.with(|state| {
            state
                .tree
                .abilities
                .has(Ability::StableIds)
                .then(|| state.tree.root_id.to_string())
        })
    }

    /// Makes the top folder another folder: it answers at the same
    /// address with a stable ID never seen before, as a share re-created
    /// on the server or moved to new disks does (SPEC §6.19). The files
    /// are untouched; remove them as well for a folder swapped for an
    /// empty one.
    pub fn replace_root(&self) {
        self.with(|state| {
            state.tree.root_id = state.tree.next_id;
            state.tree.next_id += 1;
        });
    }

    /// Removes whatever is at a path, with everything below it. Returns
    /// whether anything was there.
    pub fn remove(&self, path: &RelPath) -> bool {
        self.with(|state| state.tree.remove(path))
    }

    /// Plants a symbolic link.
    ///
    /// # Errors
    ///
    /// When a parent is a file.
    pub fn add_link(&self, path: &RelPath) -> Result<()> {
        self.with(|state| state.tree.plant(path, NodeKind::Link))
    }

    /// Plants a special file (a socket, a device).
    ///
    /// # Errors
    ///
    /// When a parent is a file.
    pub fn add_special(&self, path: &RelPath) -> Result<()> {
        self.with(|state| state.tree.plant(path, NodeKind::Other))
    }

    /// Marks an entry read-only or not. Returns whether it exists.
    pub fn set_read_only(&self, path: &RelPath, read_only: bool) -> bool {
        self.with(|state| state.tree.edit(path, |node| node.read_only = read_only))
    }

    /// Marks an entry hidden or not. Returns whether it exists.
    pub fn set_hidden(&self, path: &RelPath, hidden: bool) -> bool {
        self.with(|state| state.tree.edit(path, |node| node.hidden = hidden))
    }

    /// Sets an entry's modified time, whatever the abilities say. Returns
    /// whether it exists.
    pub fn touch(&self, path: &RelPath, modified: Timestamp) -> bool {
        self.with(|state| state.tree.edit(path, |node| node.modified = modified))
    }

    /// A file's content, or `None` when no file is there.
    #[must_use]
    pub fn get(&self, path: &RelPath) -> Option<Bytes> {
        self.with(|state| state.tree.content(path).ok())
    }

    /// Every file's content by path: the view two synced sides are
    /// compared by.
    #[must_use]
    pub fn files(&self) -> BTreeMap<String, Bytes> {
        self.snapshot().files()
    }

    /// Everything in the store by path.
    #[must_use]
    pub fn tree(&self) -> BTreeMap<RelPath, SimItem> {
        self.snapshot().tree()
    }

    // ---- the machinery behind every call ---------------------------------

    async fn begin(&self, op: Op, path: &RelPath, to: Option<&RelPath>) -> Result<Call> {
        let in_flight = InFlight::new(&self.shared);
        let (seq, verdict, latency) = self.with(|state| {
            state.seq += 1;
            (
                state.seq,
                fault::judge(&mut state.faults, op, path, to),
                state.latency,
            )
        });
        let mut call = Call {
            seq,
            op,
            path: path.clone(),
            to: to.cloned(),
            verdict,
            in_flight,
        };
        let wait = latency + call.verdict.before_delay;
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        if let Some(error) = call.verdict.before_error.take() {
            self.record(&call, 0, Some(error.kind()));
            return Err(error.or_path(path));
        }
        Ok(call)
    }

    fn record(&self, call: &Call, bytes: u64, error: Option<ErrorKind>) {
        self.with(|state| {
            if state.logging {
                state.log.push(OpRecord {
                    seq: call.seq,
                    op: call.op,
                    path: call.path.clone(),
                    to: call.to.clone(),
                    error,
                    bytes,
                });
            }
        });
    }

    /// Ends a call: the fault that strikes after the work is done, the log
    /// line, and the path on the error. Hands back the in-flight marker so
    /// that a stream can carry it on.
    async fn finish<T>(
        &self,
        mut call: Call,
        bytes: u64,
        result: Result<T>,
    ) -> Result<(T, InFlight)> {
        if !call.verdict.after_delay.is_zero() {
            tokio::time::sleep(call.verdict.after_delay).await;
        }
        let result = match (result, call.verdict.after_error.take()) {
            (Ok(_), Some(error)) => Err(error),
            (result, _) => result,
        };
        self.record(&call, bytes, result.as_ref().err().map(Error::kind));
        match result {
            Ok(value) => Ok((value, call.in_flight)),
            Err(error) => Err(error.or_path(&call.path)),
        }
    }

    /// A stream over `items` that acts on a mid-call fault at index `cut`
    /// and stays in flight until dropped.
    fn paced<T: Send + 'static>(
        items: Vec<T>,
        cut: Option<usize>,
        delay: Duration,
        error: Option<Error>,
        in_flight: InFlight,
    ) -> std::pin::Pin<Box<dyn futures_core::Stream<Item = Result<T>> + Send>> {
        let Some(cut) = cut else {
            // The common case: nothing to do but hand the items over.
            let mut in_flight = Some(in_flight);
            let last = items.len();
            return Box::pin(stream::iter(items.into_iter().enumerate().map(
                move |(i, item)| {
                    if i + 1 == last {
                        in_flight.take();
                    }
                    Ok(item)
                },
            )));
        };
        let cut = cut.min(items.len());
        let state = (
            items.into_iter().enumerate(),
            Some((delay, error)),
            in_flight,
        );
        Box::pin(stream::unfold(Some(state), move |state| async move {
            let (mut items, mut fault, in_flight) = state?;
            let next = items.next();
            let at = next.as_ref().map_or(cut, |(i, _)| *i);
            if at >= cut
                && let Some((delay, error)) = fault.take()
            {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                if let Some(error) = error {
                    return Some((Err(error), None));
                }
            }
            next.map(|(_, item)| (Ok(item), Some((items, fault, in_flight))))
        }))
    }

    async fn write_body(
        &self,
        path: &RelPath,
        body: Body,
        options: &WriteOptions,
        verdict: &mut Verdict,
        taken: &mut u64,
    ) -> Result<Entry> {
        let atomic = self.with(|state| {
            state.tree.check_write(path, options)?;
            Ok::<_, Error>(state.tree.abilities.has(Ability::AtomicWrites))
        })?;
        if !atomic {
            // The file appears, empty, before the first byte: this is what
            // a reader can see on such a store.
            self.with(|state| state.tree.put(path, Bytes::new(), None))?;
        }
        let place_partial = |content: Bytes| {
            if atomic {
                Ok(())
            } else {
                self.with(|state| state.tree.put(path, content, None))
                    .map(drop)
            }
        };

        let mut content = Gathered::default();
        let mut stream = body.into_stream();
        let mut mid = verdict.mid_at;
        let mut ended = false;
        loop {
            let chunk = match mid {
                Some(at) if *taken >= at => None,
                _ if ended => None,
                _ => {
                    let next = stream.next().await;
                    ended = next.is_none();
                    next
                }
            };
            match chunk {
                Some(Ok(chunk)) => {
                    *taken += chunk.len() as u64;
                    content.push(chunk);
                    if mid.is_none_or(|at| *taken < at) {
                        place_partial(content.bytes())?;
                    }
                }
                Some(Err(error)) => return Err(error),
                None => {
                    let Some(at) = mid.take() else {
                        if ended {
                            break;
                        }
                        continue;
                    };
                    // The fault's moment: `at` bytes in, or the end of the
                    // body if that came first.
                    let kept = content.bytes();
                    let kept =
                        kept.slice(..kept.len().min(usize::try_from(at).unwrap_or(usize::MAX)));
                    if !verdict.mid_delay.is_zero() {
                        tokio::time::sleep(verdict.mid_delay).await;
                    }
                    if let Some(error) = verdict.mid_error.take() {
                        place_partial(kept)?;
                        return Err(error);
                    }
                    place_partial(content.bytes())?;
                }
            }
        }

        if options
            .expected_size
            .is_some_and(|expected| expected != *taken)
        {
            return Err(Error::corrupt(format!(
                "the body was {} bytes, not the {} expected",
                *taken,
                options.expected_size.unwrap_or_default()
            ))
            .with_reason(Reason::SizeMismatch));
        }
        let content = content.bytes();
        self.with(|state| {
            if atomic {
                // Checked again at the moment of replacing: the file may
                // have changed while the bytes were arriving.
                state.tree.check_write(path, options)?;
            }
            state.tree.put(path, content, options.modified)
        })
    }
}

/// The chunks of a write so far. One chunk is kept as it came; more are
/// joined.
#[derive(Default)]
struct Gathered {
    first: Option<Bytes>,
    rest: Option<BytesMut>,
}

impl Gathered {
    fn push(&mut self, chunk: Bytes) {
        match (&self.first, &mut self.rest) {
            (None, None) => self.first = Some(chunk),
            (Some(first), None) => {
                let mut all = BytesMut::with_capacity(first.len() + chunk.len());
                all.extend_from_slice(first);
                all.extend_from_slice(&chunk);
                self.rest = Some(all);
            }
            (_, Some(all)) => all.extend_from_slice(&chunk),
        }
    }

    fn bytes(&self) -> Bytes {
        match (&self.first, &self.rest) {
            (_, Some(all)) => Bytes::copy_from_slice(all),
            (Some(first), None) => first.clone(),
            (None, None) => Bytes::new(),
        }
    }
}

fn cursor_at(position: u64) -> ChangeCursor {
    ChangeCursor::new(format!("sim-{position}"))
}

#[async_trait]
impl Store for SimStore {
    fn abilities(&self) -> Abilities {
        self.with(|state| state.tree.abilities)
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let mut call = self.begin(Op::List, dir, None).await?;
        let listed = self.with(|state| state.tree.list(dir));
        let (cut, delay, error) = take_mid(&mut call.verdict);
        let (entries, in_flight) = self.finish(call, 0, listed).await?;
        Ok(Self::paced(entries, cut, delay, error, in_flight))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        let mut call = self.begin(Op::Walk, dir, None).await?;
        let walked = self.with(|state| state.tree.walk(dir));
        let (cut, delay, error) = take_mid(&mut call.verdict);
        let (entries, in_flight) = self.finish(call, 0, walked).await?;
        Ok(Self::paced(entries, cut, delay, error, in_flight))
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let call = self.begin(Op::Stat, path, None).await?;
        let found = self.with(|state| state.tree.stat(path));
        Ok(self.finish(call, 0, found).await?.0)
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let mut call = self.begin(Op::Read, path, None).await?;
        let (cut, delay, error) = take_mid(&mut call.verdict);
        let read = self.with(|state| {
            let content = state.tree.content(path)?;
            let content = match range {
                Some(range) => {
                    if !state.tree.abilities.has(Ability::RangeReads) {
                        return Err(Error::missing_ability("read a range of a file"));
                    }
                    let (start, end) = range.clamp(content.len() as u64);
                    // Both are within the content, which is in memory.
                    content.slice(start as usize..end as usize)
                }
                None => content,
            };
            Ok((content, state.chunk_size))
        });
        let size = read.as_ref().map_or(0, |(content, _)| content.len() as u64);
        let ((content, chunk_size), in_flight) = self.finish(call, size, read).await?;

        // Cut into chunks, with a boundary exactly where a fault strikes.
        let strike = cut.map(|at| at.min(content.len()));
        let mut chunks = Vec::with_capacity(content.len() / chunk_size + 2);
        let mut cut_index = None;
        let mut at = 0;
        while at < content.len() {
            if strike == Some(at) {
                cut_index = Some(chunks.len());
            }
            let mut end = (at + chunk_size).min(content.len());
            if let Some(strike) = strike.filter(|strike| *strike > at) {
                end = end.min(strike);
            }
            chunks.push(content.slice(at..end));
            at = end;
        }
        if strike.is_some() && cut_index.is_none() {
            cut_index = Some(chunks.len());
        }
        Ok(Self::paced(chunks, cut_index, delay, error, in_flight))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        let mut call = self.begin(Op::Write, path, None).await?;
        let mut taken = 0;
        let written = self
            .write_body(path, body, &options, &mut call.verdict, &mut taken)
            .await;
        Ok(self.finish(call, taken, written).await?.0)
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        let call = self.begin(Op::CreateDir, path, None).await?;
        let made = self.with(|state| state.tree.create_dir(path));
        self.finish(call, 0, made).await.map(drop)
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        let call = self.begin(Op::Delete, path, None).await?;
        let deleted = self.with(|state| state.tree.delete(path));
        self.finish(call, 0, deleted).await.map(drop)
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let mut call = self.begin(Op::Rename, from, Some(to)).await?;
        let one_step = self.abilities().has(Ability::AtomicRename);
        let (_, delay, error) = take_mid(&mut call.verdict);
        let apart = self.with(|state| {
            let disk = state.other_disk.as_ref();
            disk.is_some_and(|disk| from.starts_with(disk) != to.starts_with(disk))
                && state.tree.can_go(from, to)
        });
        let renamed = if apart {
            Err(Error::unsupported("the place is on another disk")
                .with_reason(Reason::AnotherDisk)
                .with_path(to))
        } else if one_step {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            match error {
                // One step has no middle: the fault strikes before it.
                Some(error) => Err(error),
                None => self.with(|state| {
                    state.tree.rename_arrive(from, to)?;
                    state.tree.rename_depart(from, to)
                }),
            }
        } else {
            // Copy, then delete, with a moment in between when both names
            // exist, and a fault that can strike in that moment.
            match self.with(|state| state.tree.rename_arrive(from, to)) {
                Err(error) => Err(error),
                Ok(()) => {
                    if delay.is_zero() {
                        tokio::task::yield_now().await;
                    } else {
                        tokio::time::sleep(delay).await;
                    }
                    match error {
                        Some(error) => Err(error),
                        None => self.with(|state| state.tree.rename_depart(from, to)),
                    }
                }
            }
        };
        Ok(self.finish(call, 0, renamed).await?.0)
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let call = self.begin(Op::Copy, from, Some(to)).await?;
        let copied = self.with(|state| state.tree.copy(from, to));
        let bytes = copied
            .as_ref()
            .ok()
            .and_then(|entry| entry.size)
            .unwrap_or(0);
        Ok(self.finish(call, bytes, copied).await?.0)
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let call = self.begin(Op::SetModified, path, None).await?;
        let set = self.with(|state| state.tree.set_modified(path, time));
        Ok(self.finish(call, 0, set).await?.0)
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        let root = RelPath::root();
        let call = self.begin(Op::Changes, &root, None).await?;
        let page = self.with(|state| {
            let tree = &state.tree;
            if !tree.abilities.has(Ability::ChangeFeed) {
                return Err(Error::missing_ability("report changes"));
            }
            let end = tree.feed_base + tree.feed.len() as u64;
            let Some(cursor) = cursor else {
                return Ok(ChangePage::new(Vec::new(), cursor_at(end)));
            };
            let position = cursor
                .as_str()
                .strip_prefix("sim-")
                .and_then(|n| n.parse::<u64>().ok());
            let Some(position) = position.filter(|p| (tree.feed_base..=end).contains(p)) else {
                return Ok(ChangePage::reset(cursor_at(end)));
            };
            // Within the feed, which is in memory.
            let start = (position - tree.feed_base) as usize;
            let stop = (start + state.feed_page).min(tree.feed.len());
            let ids = tree.abilities.has(Ability::StableIds);
            let changes = tree.feed[start..stop]
                .iter()
                .filter_map(|item| match item {
                    // A real feed reports a file as it is now; one that
                    // has since gone is covered by its own removal.
                    FeedItem::Upserted(path) => tree.stat(path).ok().map(Change::Upserted),
                    FeedItem::Removed(path, id) => Some(Change::Removed {
                        path: path.clone(),
                        store_id: ids.then(|| StoreId::new(id.to_string())),
                    }),
                })
                .collect();
            let next = tree.feed_base + stop as u64;
            Ok(ChangePage::new(changes, cursor_at(next)).with_more(stop < tree.feed.len()))
        });
        Ok(self.finish(call, 0, page).await?.0)
    }

    async fn usage(&self) -> Result<Usage> {
        let root = RelPath::root();
        let call = self.begin(Op::Usage, &root, None).await?;
        let usage = self.with(|state| {
            let tree = &state.tree;
            if !tree.abilities.has(Ability::Usage) {
                return Err(Error::missing_ability("report its usage"));
            }
            Ok(Usage::new(
                Some(tree.used),
                tree.capacity
                    .map(|capacity| capacity.saturating_sub(tree.used)),
                tree.capacity,
            ))
        });
        Ok(self.finish(call, 0, usage).await?.0)
    }

    async fn probe(&self) -> Result<ProbeReport> {
        let root = RelPath::root();
        let call = self.begin(Op::Probe, &root, None).await?;
        let report = crate::probe::run(self).await;
        Ok(self.finish(call, 0, report).await?.0)
    }

    /// A request nothing can carry out but a test, which reads the path
    /// back out of the address (`sim://upload/<path>`) and does to this
    /// store what the system would have done to a real one. Only when
    /// [`SimStore::set_direct`] switched it on.
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        let _in_flight = InFlight::new(&self.shared);
        self.with(|state| {
            if !state.direct {
                return Err(Error::missing_ability("hand a transfer to the system"));
            }
            let (method, way) = match what {
                Direct::Download => {
                    state.tree.stat(path)?;
                    ("GET", "download")
                }
                Direct::Upload { .. } => ("PUT", "upload"),
            };
            Ok(DirectRequest::new(
                method,
                format!(
                    "sim://{way}/{}?permission=sim-secret-signature",
                    path.as_str()
                ),
                vec![("X-Sim-Token".to_owned(), "sim-secret-token".to_owned())],
                Duration::from_secs(3600),
            ))
        })
    }

    async fn thumbnail(&self, path: &RelPath, _pixels: u32) -> Result<Option<Thumbnail>> {
        let _in_flight = InFlight::new(&self.shared);
        self.with(|state| {
            if !state.tree.abilities.thumbnails {
                return Ok(None);
            }
            state.tree.stat(path)?;
            Ok(state
                .thumbnails
                .get(path.as_str())
                .cloned()
                .and_then(Thumbnail::from_bytes))
        })
    }
}

/// Takes the mid-call part of a verdict: where, how long to wait, and the
/// error if there is one.
fn take_mid(verdict: &mut Verdict) -> (Option<usize>, Duration, Option<Error>) {
    let cut = verdict
        .mid_at
        .take()
        .map(|at| usize::try_from(at).unwrap_or(usize::MAX));
    (
        cut,
        std::mem::take(&mut verdict.mid_delay),
        verdict.mid_error.take(),
    )
}
