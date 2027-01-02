//! The handle everything hangs from.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ferry_db::{Db, LocationId};
use ferry_store::{Result, Store};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast};

use crate::env::{Clock, Stores, system_clock};
use crate::error::DbResultExt;
use crate::event::{EventStream, OpsEvent};

/// The size of one piece of a transfer: 1 MB (SPEC §9.1).
pub const CHUNK: usize = 1024 * 1024;

/// The largest file returned as bytes instead of a path
/// (ARCHITECTURE §9.1).
pub const SMALL_READ_LIMIT: u64 = 1024 * 1024;

/// The largest new file made from bytes. More than a text begins with:
/// pages taken out of a PDF are written like this too, so that what comes
/// out of a vault never passes through a plain file on the way.
pub const NEW_FILE_LIMIT: u64 = 256 * 1024 * 1024;

/// How this crate is set up. Every field has the default the documents
/// give; a caller changes what it must.
#[derive(Clone, Debug)]
pub struct Config {
    /// Where working copies of remote files are kept (SPEC §9.3). In app
    /// storage that the system does not purge: one that was changed and not
    /// saved is a person's work, and is nowhere else.
    pub work_dir: PathBuf,
    /// Where decrypted working copies of a vault's files are, which go when
    /// it locks, and what was unpacked from an archive to look at. Nothing
    /// in it has to last. Working copies an older version kept here are
    /// moved to `work_dir` by [`Ops::start`].
    pub scratch_dir: PathBuf,
    /// Where thumbnail files are kept (SPEC §9.6). May be purged at any
    /// time without loss.
    pub thumb_dir: PathBuf,
    /// Jobs that run at once: 2 (SPEC §9.2).
    pub jobs_at_once: usize,
    /// Files a job moves at once, and the cap on transfers per connection:
    /// 4 on Wi-Fi, 2 on mobile data (SPEC §23). The owner changes it as the
    /// network changes, with [`Ops::set_files_at_once`].
    pub files_at_once: usize,
    /// Read every copied file back from its destination and compare it
    /// with what was sent. Off by default: the size is always checked, and
    /// the hash wherever the destination supplies one (SPEC §6.6).
    pub verify_by_reading: bool,
    /// Thumbnails made at once.
    pub thumb_workers: usize,
    /// Bytes of thumbnails kept in memory for locations whose thumbnails
    /// must never reach the disk (SPEC §9.6: vaults).
    pub memory_thumb_bytes: u64,
    /// The least time between two progress events for one job.
    pub progress_interval: Duration,
    /// Days an unedited working copy is kept: 7 (SPEC §9.3).
    pub working_copy_days: u32,
    /// Seconds a list fetched from the store counts as fresh, so that
    /// asking again does not ask the store again.
    pub fresh_for: Duration,
    /// Write every zip entry in the zip64 form, whatever its size. For
    /// tests: the form is otherwise used only where the format needs it.
    #[doc(hidden)]
    pub force_zip64: bool,
}

impl Config {
    /// The defaults, with every folder under `data_dir`.
    #[must_use]
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            work_dir: data_dir.join("working"),
            scratch_dir: data_dir.join("scratch"),
            thumb_dir: data_dir.join("thumbs"),
            jobs_at_once: 2,
            files_at_once: 4,
            verify_by_reading: false,
            thumb_workers: 3,
            memory_thumb_bytes: 32 * 1024 * 1024,
            progress_interval: Duration::from_millis(100),
            working_copy_days: 7,
            fresh_for: Duration::from_secs(5),
            force_zip64: false,
        }
    }
}

/// File operations done by hand, and what Browse needs to show files.
///
/// One of these exists for the life of the app. It is cheap to clone and
/// every clone is the same queue, the same caches and the same events.
#[derive(Clone)]
pub struct Ops {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) db: Db,
    pub(crate) stores: Arc<dyn Stores>,
    pub(crate) clock: Clock,
    pub(crate) events: broadcast::Sender<OpsEvent>,
    pub(crate) config: Config,
    pub(crate) files_at_once: AtomicUsize,
    pub(crate) next_id: AtomicU64,
    /// How many immediate operations are putting a file in place just now.
    pub(crate) placing: AtomicU64,
    pub(crate) limits: Mutex<HashMap<LimitKey, Arc<Limit>>>,
    pub(crate) listings: crate::browse::ListingState,
    pub(crate) queue: crate::queue::QueueState,
    pub(crate) thumbs: crate::thumbs::ThumbState,
    pub(crate) archives: crate::archive::IndexCache,
}

/// What a transfer limit belongs to: a connection, or a location that has
/// none (a device folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum LimitKey {
    Connection(i64),
    Location(i64),
}

/// The cap on transfers of one connection. It can be changed while
/// transfers run: a slot taken away while it is in use is owed, and is
/// given up when the transfer that holds it ends.
#[derive(Debug)]
pub(crate) struct Limit {
    slots: Arc<Semaphore>,
    /// Slots to take back as they come free.
    owed: Mutex<usize>,
}

impl Limit {
    fn new(slots: usize) -> Self {
        Self {
            slots: Arc::new(Semaphore::new(slots)),
            owed: Mutex::new(0),
        }
    }

    fn change(&self, before: usize, now: usize) {
        let mut owed = self.owed.lock().unwrap_or_else(PoisonError::into_inner);
        if now > before {
            let more = now - before;
            let kept = more.min(*owed);
            *owed -= kept;
            self.slots.add_permits(more - kept);
        } else {
            let fewer = before - now;
            *owed += fewer - self.slots.forget_permits(fewer);
        }
    }

    /// Waits for a slot. `None` never happens: the semaphore is not closed.
    pub(crate) async fn slot(self: Arc<Self>) -> Option<Slot> {
        let permit = Arc::clone(&self.slots).acquire_owned().await.ok()?;
        Some(Slot {
            limit: self,
            permit: Some(permit),
        })
    }
}

/// A transfer's place under a [`Limit`], given back when dropped.
#[derive(Debug)]
pub(crate) struct Slot {
    limit: Arc<Limit>,
    permit: Option<OwnedSemaphorePermit>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut owed = self
            .limit
            .owed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(permit) = self.permit.take()
            && *owed > 0
        {
            *owed -= 1;
            permit.forget();
        }
    }
}

impl std::fmt::Debug for Ops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ops")
            .field("config", &self.inner.config)
            .finish_non_exhaustive()
    }
}

impl Ops {
    /// Sets up file operations over a database and a way to open stores.
    ///
    /// Nothing runs yet. Call [`Ops::start`] once the runtime is up to
    /// pick the queue up where the last launch left it.
    #[must_use]
    pub fn new(db: Db, stores: Arc<dyn Stores>, config: Config) -> Self {
        Self::with_clock(db, stores, config, system_clock())
    }

    /// The same, on a clock the caller controls.
    #[must_use]
    pub fn with_clock(db: Db, stores: Arc<dyn Stores>, config: Config, clock: Clock) -> Self {
        let (events, _) = broadcast::channel(4096);
        let files_at_once = AtomicUsize::new(config.files_at_once.max(1));
        Self {
            inner: Arc::new(Inner {
                db,
                stores,
                clock,
                events,
                files_at_once,
                next_id: AtomicU64::new(1),
                placing: AtomicU64::new(0),
                limits: Mutex::new(HashMap::new()),
                listings: crate::browse::ListingState::default(),
                queue: crate::queue::QueueState::default(),
                thumbs: crate::thumbs::ThumbState::new(&config),
                archives: crate::archive::IndexCache::default(),
                config,
            }),
        }
    }

    /// Subscribes to the events. Subscribe before [`Ops::start`] to see
    /// the interrupted jobs announced.
    #[must_use]
    pub fn subscribe(&self) -> EventStream {
        EventStream::new(self.inner.events.subscribe())
    }

    /// The configuration this was made with.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    /// The database this works on.
    #[must_use]
    pub fn db(&self) -> &Db {
        &self.inner.db
    }

    /// Changes how many files a job moves at once, and with it the cap on
    /// transfers per connection. Called when the network or the setting
    /// changes (SPEC §9.7). A running copy, move or delete follows from its
    /// next file on: more files start at once, and with fewer, the ones in
    /// flight are finished first.
    pub fn set_files_at_once(&self, files: usize) {
        let files = files.clamp(1, 16);
        // Under the lock, so that a limit made meanwhile has one width or
        // the other and is never changed twice.
        let limits = self
            .inner
            .limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let before = self.inner.files_at_once.swap(files, Ordering::Relaxed);
        for limit in limits.values() {
            limit.change(before, files);
        }
    }

    /// How many files a job moves at once just now.
    #[must_use]
    pub fn files_at_once(&self) -> usize {
        self.inner.files_at_once.load(Ordering::Relaxed).max(1)
    }

    pub(crate) fn now(&self) -> i64 {
        (self.inner.clock)()
    }

    pub(crate) fn emit(&self, event: OpsEvent) {
        // No subscriber is not an error: the command-line tool has none.
        let _ = self.inner.events.send(event);
    }

    pub(crate) fn folder_changed(&self, location: LocationId, path: &str) {
        self.forget_listing(location, path);
        self.inner.stores.folder_changed(location, path, true);
        self.emit(OpsEvent::FolderChanged {
            location,
            path: path.to_owned(),
        });
    }

    /// What is kept of an item by its path (favourites, recents, where a
    /// document was left) follows it to its new one (SPEC §17.6). Every
    /// rename and move made in Ferry ends here, also those of `ferry-ffi`.
    /// The move stands even if the database cannot be written.
    pub fn item_moved(&self, from: (LocationId, &str), to: (LocationId, &str)) {
        let favourites = self.inner.db.places_follow(from, to).unwrap_or(false);
        self.inner.stores.item_moved(from, to, favourites);
    }

    /// And goes with one that was deleted.
    pub fn item_deleted(&self, location: LocationId, path: &str) {
        let favourites = self.inner.db.forget_places(location, path).unwrap_or(false);
        self.inner.stores.item_deleted(location, path, favourites);
    }

    pub(crate) async fn store(&self, location: LocationId) -> Result<Arc<dyn Store>> {
        self.inner.stores.store(location).await
    }

    /// Which place a location leads to now: see
    /// [`FileStamp::place`](crate::FileStamp::place). Asked **before** its
    /// store when something is read, and **after** it when a stamp is
    /// checked: if it is led elsewhere in between, the two then differ, and
    /// the person is asked.
    pub(crate) fn place_of(&self, location: LocationId) -> Result<i64> {
        Ok(self.inner.db.location(location).store_err()?.place_number)
    }

    /// A number no other call of this run has been given.
    pub(crate) fn fresh_id(&self) -> u64 {
        self.inner.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Marks an immediate operation as putting a file in place, until the
    /// guard is dropped. Listing leaves stranded backups alone meanwhile.
    pub(crate) fn placing(&self) -> Placing {
        self.inner.placing.fetch_add(1, Ordering::Relaxed);
        Placing(Arc::clone(&self.inner))
    }

    /// An identifier for a temporary name that no other launch will reuse.
    pub(crate) fn scratch_id(&self) -> String {
        format!("{:x}-{:x}", self.now(), self.fresh_id())
    }

    /// The limit on transfers for the connection a location belongs to
    /// (ARCHITECTURE §6.4: the cap belongs to a connection, not a
    /// location).
    pub(crate) fn limit_for(&self, location: LocationId) -> Result<(LimitKey, Arc<Limit>)> {
        let key = match self
            .inner
            .db
            .location(location)
            .store_err()?
            .spec
            .connection_id
        {
            Some(connection) => LimitKey::Connection(connection.0),
            None => LimitKey::Location(location.0),
        };
        let mut limits = self
            .inner
            .limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let limit = limits
            .entry(key)
            .or_insert_with(|| Arc::new(Limit::new(self.files_at_once())));
        Ok((key, Arc::clone(limit)))
    }
}

/// See [`Ops::placing`].
pub(crate) struct Placing(Arc<Inner>);

impl Drop for Placing {
    fn drop(&mut self) {
        self.0.placing.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// How many slots can be had right now.
    fn free(limit: &Arc<Limit>) -> usize {
        limit.slots.available_permits()
    }

    #[tokio::test]
    async fn a_limit_made_smaller_while_every_slot_is_taken_gets_there_and_back() {
        let limit = Arc::new(Limit::new(4));
        let mut held = Vec::new();
        for _ in 0..4 {
            held.push(Arc::clone(&limit).slot().await.unwrap());
        }
        // Nothing is free, so three are owed.
        limit.change(4, 1);
        drop(held.pop());
        drop(held.pop());
        assert_eq!(free(&limit), 0, "given up as they came free");
        // One is still owed; wide again, it is simply kept.
        limit.change(1, 4);
        assert_eq!(free(&limit), 2);
        drop(held);
        assert_eq!(free(&limit), 4, "never more than the limit");
        // The easy way, with slots to spare.
        limit.change(4, 2);
        assert_eq!(free(&limit), 2);
        limit.change(2, 3);
        assert_eq!(free(&limit), 3);
    }
}
