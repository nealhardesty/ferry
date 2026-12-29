//! Thumbnails (SPEC §9.6).
//!
//! This crate does not make pictures. It decides *when* one is made, keeps
//! what was made, and forgets the oldest when the cache is full. Making
//! them is the [`ThumbnailProvider`]'s work, and where that happens depends
//! on where the file is:
//!
//! | Source | Who makes it |
//! |---|---|
//! | Device files | The system thumbnail service, in the app |
//! | Drive files | Drive's own thumbnail links, fetched by `ferry-ffi` |
//! | Remote JPEG and HEIC, other remote images | The core, in phase 6 |
//!
//! `ferry-ffi` supplies one provider that looks at the location and sends
//! the request the right way. No image is decoded in Rust in this phase.
//!
//! # The pipeline
//!
//! A list asks for the thumbnail of every row that comes on screen and
//! drops the request when the row leaves. So requests arrive in bursts and
//! most are abandoned. The scheduler runs a few at once, takes the highest
//! priority first and, among equals, the *newest* first, because the rows
//! asked for last are the ones on screen now. A request nobody is waiting
//! for any more is taken out of the queue, or stopped if it is running.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use ferry_db::{LocationId, LocationKind, NewThumb, keys};
use ferry_store::{Error, ErrorKind, Result, async_trait};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use crate::error::{DbResultExt, OpsError, OpsResult};
use crate::immediate::hex;
use crate::ops::{Config, Ops};
use crate::types::Item;

/// The two sizes thumbnails are kept in (SPEC §9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThumbSize {
    /// 256 pixels on the long side: list rows and small icons.
    Small,
    /// 1,024 pixels: large icons and the first frame of a viewer.
    Large,
}

impl ThumbSize {
    /// The long side, in pixels.
    #[must_use]
    pub const fn pixels(self) -> u32 {
        match self {
            Self::Small => 256,
            Self::Large => 1024,
        }
    }
}

/// A request for one thumbnail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbRequest {
    /// The location.
    pub location: LocationId,
    /// The file.
    pub path: String,
    /// Which size.
    pub size: ThumbSize,
    /// The file's size in bytes, from its row.
    pub file_size: Option<u64>,
    /// The file's modified time, from its row.
    pub modified: Option<i64>,
    /// The file's version tag, from its row.
    pub version: Option<String>,
    /// Higher is sooner. Rows on screen ask with a higher number than rows
    /// being fetched ahead.
    pub priority: i32,
}

impl ThumbRequest {
    /// A request for the thumbnail of a list row.
    #[must_use]
    pub fn for_item(item: &Item, size: ThumbSize, priority: i32) -> Self {
        Self {
            location: item.location,
            path: item.path.clone(),
            size,
            file_size: item.size,
            modified: item.modified,
            version: item.version.clone(),
            priority,
        }
    }

    /// What the cache is keyed by beside the path: the size and the
    /// version, or the modified time where there is no version
    /// (SPEC §9.6). When the file changes, this changes, and the old
    /// thumbnail is no longer a hit.
    #[must_use]
    pub fn version_key(&self) -> String {
        let size = self.file_size.unwrap_or(0);
        match (&self.version, self.modified) {
            (Some(version), _) => format!("{size}:v:{version}"),
            (None, Some(modified)) => format!("{size}:m:{modified}"),
            (None, None) => format!("{size}:"),
        }
    }
}

/// A thumbnail: an image file in the cache, or, for a location whose
/// thumbnails must not reach the disk, its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    /// The image file. Present unless the thumbnail is kept in memory.
    pub path: Option<PathBuf>,
    /// The encoded image. Present only for thumbnails kept in memory
    /// (SPEC §9.6: vaults). Small, so it may cross the binding.
    pub bytes: Option<Arc<Vec<u8>>>,
}

/// What a provider hands back.
#[derive(Clone, Debug)]
pub enum ThumbData {
    /// The encoded image, with its file extension (`jpg`, `png`, `heic`).
    Bytes {
        /// The image.
        bytes: Vec<u8>,
        /// Its extension, without a dot.
        extension: String,
    },
    /// A file the provider wrote. It is moved into the cache; the provider
    /// must not use it afterwards.
    File(PathBuf),
}

/// Makes thumbnails. Implemented outside this crate (SPEC §9.6): by the
/// app for device files, through the system's thumbnail service, and by
/// `ferry-ffi` for stores that supply their own.
#[async_trait]
pub trait ThumbnailProvider: Send + Sync + 'static {
    /// Makes one thumbnail, no larger than the size asked for.
    ///
    /// `Ok(None)` means there is none to be had and the row shows a type
    /// icon. The call may be dropped at any await: the request was
    /// abandoned because its row left the screen.
    ///
    /// # Errors
    ///
    /// Whatever stopped it. `Unreachable` and `Locked` are not remembered;
    /// the row asks again when it next appears.
    async fn thumbnail(&self, request: &ThumbRequest) -> OpsResult<Option<ThumbData>>;
}

type Key = (LocationId, String, ThumbSize, String);
type Reply = OpsResult<Option<Thumbnail>>;

struct Waiting {
    request: ThumbRequest,
    priority: i32,
    seq: u64,
    ticket: u64,
    waiters: HashMap<u64, oneshot::Sender<Reply>>,
    running: Option<AbortHandle>,
    /// Making it reads over the network, so it waits while that is not
    /// wanted.
    fetches: bool,
}

#[derive(Default)]
struct Sched {
    /// Thumbnails that need the network wait ([`Ops::hold_remote_thumbnails`]).
    held: bool,
    next: u64,
    running: usize,
    jobs: HashMap<Key, Waiting>,
}

#[derive(Default)]
struct Memory {
    held: HashMap<Key, (Arc<Vec<u8>>, u64)>,
    bytes: u64,
    clock: u64,
}

pub(crate) struct ThumbState {
    provider: RwLock<Option<Arc<dyn ThumbnailProvider>>>,
    sched: Mutex<Sched>,
    memory: Mutex<Memory>,
    workers: usize,
    memory_cap: u64,
}

impl ThumbState {
    pub(crate) fn new(config: &Config) -> Self {
        Self {
            provider: RwLock::new(None),
            sched: Mutex::new(Sched::default()),
            memory: Mutex::new(Memory::default()),
            workers: config.thumb_workers.max(1),
            memory_cap: config.memory_thumb_bytes,
        }
    }
}

/// Takes a request out of the pipeline when the caller stops waiting.
struct Abandon {
    ops: Ops,
    key: Key,
    waiter: u64,
    armed: bool,
}

impl Drop for Abandon {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let state = &self.ops.inner.thumbs;
        let mut sched = state.sched.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(job) = sched.jobs.get_mut(&self.key) else {
            return;
        };
        job.waiters.remove(&self.waiter);
        if !job.waiters.is_empty() {
            return;
        }
        if let Some(job) = sched.jobs.remove(&self.key)
            && let Some(running) = job.running
        {
            running.abort();
            sched.running = sched.running.saturating_sub(1);
        }
        drop(sched);
        self.ops.pump_thumbnails();
    }
}

/// Thumbnails (ARCHITECTURE §9.2: Browse, thumbnail).
impl Ops {
    /// Sets who makes thumbnails. Until this is called every request
    /// answers `None` unless it is already cached.
    pub fn set_thumbnail_provider(&self, provider: Arc<dyn ThumbnailProvider>) {
        *self
            .inner
            .thumbs
            .provider
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(provider);
    }

    /// Whether thumbnails that have to be fetched over the network wait
    /// (SPEC §9.6). While they do, a cached one is still answered, one of
    /// a file on the device is still made, and a request for any other
    /// simply has no answer yet: it is not a failure and not "there is
    /// none", so the row that asked keeps its icon and gets its picture
    /// the moment this is turned off again.
    ///
    /// A fetch that is running when this is turned on is stopped, and
    /// starts again from the beginning when its turn comes.
    pub fn hold_remote_thumbnails(&self, hold: bool) {
        {
            let state = &self.inner.thumbs;
            let mut guard = state.sched.lock().unwrap_or_else(PoisonError::into_inner);
            let sched = &mut *guard;
            if std::mem::replace(&mut sched.held, hold) == hold {
                return;
            }
            if hold {
                for job in sched.jobs.values_mut().filter(|job| job.fetches) {
                    if let Some(running) = job.running.take() {
                        running.abort();
                        sched.running = sched.running.saturating_sub(1);
                        // Whatever it had ready to say is not listened to.
                        job.ticket = self.fresh_id();
                    }
                }
            }
        }
        self.pump_thumbnails();
    }

    /// The thumbnail of a file: from the cache at once, otherwise made in
    /// its turn. `None` when there is none to be had.
    ///
    /// **Dropping the call cancels the request.** A list drops it when the
    /// row scrolls off screen (SPEC §9.6); the work is then taken out of
    /// the queue, or stopped if it had started and nobody else wants it.
    ///
    /// # Errors
    ///
    /// The provider's error. A failed thumbnail is never cached.
    pub async fn thumbnail(&self, request: ThumbRequest) -> OpsResult<Option<Thumbnail>> {
        let key: Key = (
            request.location,
            request.path.clone(),
            request.size,
            request.version_key(),
        );
        if let Some(found) = self.cached_thumbnail(&key)? {
            return Ok(Some(found));
        }
        let state = &self.inner.thumbs;
        if state
            .provider
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            return Ok(None);
        }
        let fetches = self.inner.stores.uses_network(request.location);
        let waiter = self.fresh_id();
        let (reply, answered) = oneshot::channel();
        {
            let mut sched = state.sched.lock().unwrap_or_else(PoisonError::into_inner);
            sched.next += 1;
            let seq = sched.next;
            let ticket = self.fresh_id();
            let job = sched.jobs.entry(key.clone()).or_insert_with(|| Waiting {
                request: request.clone(),
                priority: request.priority,
                seq,
                ticket,
                waiters: HashMap::new(),
                running: None,
                fetches,
            });
            // Asked for again: it is wanted now, so it moves up.
            job.priority = job.priority.max(request.priority);
            job.seq = seq;
            job.waiters.insert(waiter, reply);
        }
        let mut abandon = Abandon {
            ops: self.clone(),
            key,
            waiter,
            armed: true,
        };
        self.pump_thumbnails();
        let result = answered.await;
        abandon.armed = false;
        result.unwrap_or_else(|_| Err(OpsError::new(ErrorKind::Cancelled, "cancelled")))
    }

    /// Bytes of thumbnails on disk.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn thumbnail_cache_bytes(&self) -> OpsResult<u64> {
        Ok(self.inner.db.thumb_cache_bytes()?)
    }

    /// Empties the thumbnail cache, on disk and in memory. Nothing is
    /// lost: thumbnails are made again when asked for (ARCHITECTURE §8).
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_thumbnails(&self) -> OpsResult<()> {
        for name in self.inner.db.clear_thumbs()? {
            let _ = std::fs::remove_file(self.inner.config.thumb_dir.join(name));
        }
        let mut memory = self.memory();
        memory.held.clear();
        memory.bytes = 0;
        Ok(())
    }

    /// Drops the thumbnails held in memory for one location: called when
    /// its vault locks, so nothing of its contents stays behind
    /// (SPEC §9.6, §10.5).
    pub fn forget_memory_thumbnails(&self, location: LocationId) {
        let mut memory = self.memory();
        memory.held.retain(|key, _| key.0 != location);
        memory.bytes = memory
            .held
            .values()
            .map(|(bytes, _)| bytes.len() as u64)
            .sum();
    }

    /// Makes the cache folder and the database agree: files nobody owns
    /// are deleted, rows whose file is gone are forgotten. Runs at
    /// [`Ops::start`]; the system may purge the folder at any time.
    ///
    /// # Errors
    ///
    /// If the database cannot be read or written.
    pub fn sweep_thumbnails(&self) -> OpsResult<()> {
        let dir = &self.inner.config.thumb_dir;
        let known: std::collections::HashSet<String> =
            self.inner.db.thumb_file_names()?.into_iter().collect();
        let mut on_disk = std::collections::HashSet::new();
        if let Ok(files) = std::fs::read_dir(dir) {
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if known.contains(&name) {
                    on_disk.insert(name);
                } else {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        }
        let gone: Vec<String> = known.difference(&on_disk).cloned().collect();
        if !gone.is_empty() {
            self.inner.db.forget_thumb_files(&gone)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ internals

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.inner
            .thumbs
            .memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Thumbnails of a vault's files are kept in memory only (SPEC §9.6).
    fn memory_only(&self, location: LocationId) -> bool {
        self.inner
            .db
            .location(location)
            .is_ok_and(|found| found.spec.kind == LocationKind::Vault)
    }

    fn cached_thumbnail(&self, key: &Key) -> Result<Option<Thumbnail>> {
        {
            let mut memory = self.memory();
            memory.clock += 1;
            let now = memory.clock;
            if let Some((bytes, used)) = memory.held.get_mut(key) {
                *used = now;
                return Ok(Some(Thumbnail {
                    path: None,
                    bytes: Some(Arc::clone(bytes)),
                }));
            }
        }
        let db = &self.inner.db;
        let Some(name) = db
            .thumb(key.0, &key.1, key.2.pixels(), &key.3, self.now())
            .store_err()?
        else {
            return Ok(None);
        };
        let path = self.inner.config.thumb_dir.join(&name);
        if path.is_file() {
            return Ok(Some(Thumbnail {
                path: Some(path),
                bytes: None,
            }));
        }
        // The system purged the file: the row is a lie.
        db.forget_thumb_files(&[name]).store_err()?;
        Ok(None)
    }

    /// Starts waiting requests while there is a free worker: highest
    /// priority first, newest first among equals.
    fn pump_thumbnails(&self) {
        let state = &self.inner.thumbs;
        let mut sched = state.sched.lock().unwrap_or_else(PoisonError::into_inner);
        while sched.running < state.workers {
            let held = sched.held;
            let Some(key) = sched
                .jobs
                .iter()
                .filter(|(_, job)| job.running.is_none() && !(held && job.fetches))
                .max_by_key(|(_, job)| (job.priority, job.seq))
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            let Some(job) = sched.jobs.get_mut(&key) else {
                break;
            };
            let (request, ticket) = (job.request.clone(), job.ticket);
            let ops = self.clone();
            let task_key = key.clone();
            let task = tokio::spawn(async move {
                let result = ops.make_thumbnail(&request, &task_key).await;
                ops.thumbnail_made(&task_key, ticket, result);
            });
            job.running = Some(task.abort_handle());
            sched.running += 1;
        }
    }

    fn thumbnail_made(&self, key: &Key, ticket: u64, result: Reply) {
        let state = &self.inner.thumbs;
        {
            let mut sched = state.sched.lock().unwrap_or_else(PoisonError::into_inner);
            // Only the task the job is waiting on may finish it: a request
            // abandoned and made again has a new ticket.
            if sched.jobs.get(key).is_some_and(|job| job.ticket == ticket)
                && let Some(job) = sched.jobs.remove(key)
            {
                sched.running = sched.running.saturating_sub(1);
                for (_, waiter) in job.waiters {
                    let _ = waiter.send(result.clone());
                }
            }
        }
        self.pump_thumbnails();
    }

    async fn make_thumbnail(&self, request: &ThumbRequest, key: &Key) -> Reply {
        let provider = self
            .inner
            .thumbs
            .provider
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(provider) = provider else {
            return Ok(None);
        };
        let Some(data) = provider.thumbnail(request).await? else {
            return Ok(None);
        };
        if self.memory_only(request.location) {
            let bytes = match data {
                ThumbData::Bytes { bytes, .. } => bytes,
                ThumbData::File(path) => {
                    // A provider that wrote a file for a vault location has
                    // already put it on disk; take it off again at once.
                    let bytes = tokio::fs::read(&path).await.map_err(Error::from_io)?;
                    let _ = tokio::fs::remove_file(&path).await;
                    bytes
                }
            };
            return Ok(Some(self.keep_in_memory(key, bytes)));
        }
        Ok(Some(self.keep_on_disk(request, key, data).await?))
    }

    fn keep_in_memory(&self, key: &Key, bytes: Vec<u8>) -> Thumbnail {
        let bytes = Arc::new(bytes);
        let cap = self.inner.thumbs.memory_cap;
        let mut memory = self.memory();
        memory.clock += 1;
        let now = memory.clock;
        memory.bytes += bytes.len() as u64;
        if let Some((old, _)) = memory.held.insert(key.clone(), (Arc::clone(&bytes), now)) {
            memory.bytes = memory.bytes.saturating_sub(old.len() as u64);
        }
        while memory.bytes > cap && memory.held.len() > 1 {
            let Some(oldest) = memory
                .held
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some((old, _)) = memory.held.remove(&oldest) {
                memory.bytes = memory.bytes.saturating_sub(old.len() as u64);
            }
        }
        Thumbnail {
            path: None,
            bytes: Some(bytes),
        }
    }

    async fn keep_on_disk(
        &self,
        request: &ThumbRequest,
        key: &Key,
        data: ThumbData,
    ) -> Result<Thumbnail> {
        let dir = &self.inner.config.thumb_dir;
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(Error::from_io)?;
        let extension = match &data {
            ThumbData::Bytes { extension, .. } => safe_extension(extension),
            ThumbData::File(path) => safe_extension(
                path.extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or("img"),
            ),
        };
        let mut hasher = Sha256::new();
        hasher.update(key.0.0.to_le_bytes());
        hasher.update(key.1.as_bytes());
        let name = format!(
            "{}-{}-{}.{extension}",
            hex(&hasher.finalize()[..10]),
            key.2.pixels(),
            self.scratch_id()
        );
        let path = dir.join(&name);
        let bytes = match data {
            ThumbData::Bytes { bytes, .. } => {
                tokio::fs::write(&path, &bytes)
                    .await
                    .map_err(Error::from_io)?;
                bytes.len() as u64
            }
            ThumbData::File(made) => {
                move_file(&made, &path).await?;
                tokio::fs::metadata(&path)
                    .await
                    .map_err(Error::from_io)?
                    .len()
            }
        };
        let db = &self.inner.db;
        let replaced = db
            .put_thumb(
                &NewThumb {
                    location_id: key.0,
                    path: key.1.clone(),
                    version: key.3.clone(),
                    size_class: key.2.pixels(),
                    file_name: name,
                    bytes,
                },
                self.now(),
            )
            .store_err();
        match replaced {
            Ok(Some(old)) => {
                let _ = tokio::fs::remove_file(dir.join(old)).await;
            }
            Ok(None) => {}
            Err(error) => {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(error);
            }
        }
        // The cap (SPEC §9.6: 500 MB by default, least recently used first).
        let cap = db.setting(&keys::THUMBS_CACHE_BYTES).store_err()?;
        for evicted in db.evict_thumbs(cap).store_err()? {
            let _ = tokio::fs::remove_file(dir.join(evicted)).await;
        }
        let _ = request;
        Ok(Thumbnail {
            path: Some(path),
            bytes: None,
        })
    }

    /// Forgets the thumbnails of a path and everything below it: the file
    /// was deleted, moved or rewritten.
    pub(crate) fn forget_thumbnails(&self, location: LocationId, path: &str) {
        if let Ok(names) = self.inner.db.forget_thumbs(location, path) {
            for name in names {
                let _ = std::fs::remove_file(self.inner.config.thumb_dir.join(name));
            }
        }
        let below = format!("{path}/");
        let mut memory = self.memory();
        memory.held.retain(|key, _| {
            key.0 != location || !(path.is_empty() || key.1 == path || key.1.starts_with(&below))
        });
        memory.bytes = memory
            .held
            .values()
            .map(|(bytes, _)| bytes.len() as u64)
            .sum();
    }
}

/// An extension is used in a file name: letters and digits only.
fn safe_extension(extension: &str) -> String {
    let cleaned: String = extension
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect::<String>()
        .to_lowercase();
    if cleaned.is_empty() {
        "img".to_owned()
    } else {
        cleaned
    }
}

/// Moves a file, copying when the two places are on different volumes.
async fn move_file(from: &Path, to: &Path) -> Result<()> {
    if tokio::fs::rename(from, to).await.is_ok() {
        return Ok(());
    }
    tokio::fs::copy(from, to).await.map_err(Error::from_io)?;
    let _ = tokio::fs::remove_file(from).await;
    Ok(())
}
