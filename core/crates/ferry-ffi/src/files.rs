//! Files: listing a folder and working on what is in it
//! (ARCHITECTURE §9.2, "Browse" and "Operations").
//!
//! These calls work on any location, the inside of an unlocked vault
//! included, through the storage interface and nothing else. They are the
//! direct ones: list, look, read a little, write a little, make a folder,
//! rename, and the three that take long enough to be runs — bring a file
//! down to a path, send one up from a path, copy between locations, delete.
//!
//! **File content does not cross the boundary** (ARCHITECTURE §9.1): a
//! transfer is given a path on the device and the core reads or writes it.
//! The exception is a read or write of up to 1 MiB, for the editor and
//! previews.
//!
//! The transfer queue with its pause, resume and clash answers, archives,
//! search and thumbnails are `ferry-ops`, and arrive with it. What is here
//! runs at once and is not remembered across a restart.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ferry_store::{
    Ability, Body, ByteRange, ByteStream, Bytes, Entry, RelPath, Store, StoreExt, Timestamp,
    WriteOptions,
};
use futures_util::StreamExt;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::convert::rel_path;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Bus, Event};

use crate::job::{Job, JobContext, job_handle};
use crate::runtime;

/// The most a small read or write carries across the boundary
/// (ARCHITECTURE §9.1).
pub const SMALL_LIMIT: u64 = 1024 * 1024;

/// How long a folder's listing is kept for the pages after the first.
const LISTING_TTL: Duration = Duration::from_secs(60);
/// How many folders' listings are kept at once.
const LISTINGS_KEPT: usize = 16;
/// How much is read from a device file at a time when sending it up.
const UPLOAD_CHUNK: usize = 256 * 1024;
/// The least time between two progress events of one job.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A file with content.
    File,
    /// A folder.
    Folder,
    /// A symbolic link. Listed, never followed (SPEC §6.3).
    Link,
    /// A socket, a device, or anything else that is not content.
    Other,
}

/// One file or folder in a location (ARCHITECTURE §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FileEntry {
    /// Its name within its folder.
    pub name: String,
    /// Its path from the location's root, `/`-separated. The root is the
    /// empty string.
    pub path: String,
    /// What it is.
    pub kind: EntryKind,
    /// Its size in bytes. `None` for folders.
    pub size: Option<u64>,
    /// When it was modified, in Unix milliseconds, where the store says.
    pub modified_ms: Option<i64>,
    /// A tag that changes when the content does, where the store has one.
    pub version: Option<String>,
    /// An identity that survives renames, where the store has one.
    pub store_id: Option<String>,
    /// The store marks it hidden (a dot-file, a hidden attribute).
    pub hidden: bool,
    /// The store marks it read-only.
    pub read_only: bool,
    /// Something is under this name that cannot be read: a vault's file
    /// that was cut short (SPEC §10.4). Its kind is `Other`; it cannot be
    /// opened or copied, and it can be deleted.
    #[uniffi(default = false)]
    pub damaged: bool,
    /// This folder is a share of a server, at the top of an SMB
    /// connection to all of a server's shares (SPEC §8.11): entered like
    /// a folder, never made, renamed or deleted from here.
    #[uniffi(default = false)]
    pub share: bool,
}

impl From<&Entry> for FileEntry {
    fn from(entry: &Entry) -> Self {
        Self {
            name: entry.name().to_owned(),
            path: entry.path.as_str().to_owned(),
            kind: match entry.kind {
                ferry_store::EntryKind::File => EntryKind::File,
                ferry_store::EntryKind::Folder => EntryKind::Folder,
                ferry_store::EntryKind::Link => EntryKind::Link,
                _ => EntryKind::Other,
            },
            size: entry.size,
            modified_ms: entry.modified.map(Timestamp::as_millis),
            version: entry.version.as_ref().map(|v| v.as_str().to_owned()),
            store_id: entry.store_id.as_ref().map(|id| id.as_str().to_owned()),
            hidden: entry.hidden,
            read_only: entry.read_only,
            damaged: entry.damaged,
            share: entry.share,
        }
    }
}

/// What a listing is ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SortKey {
    /// By name, ignoring case, with numbers in their natural order
    /// (`2.txt` before `10.txt`).
    #[default]
    Name,
    /// By modified time.
    Modified,
    /// By size.
    Size,
}

/// How to list a folder (SPEC §17.4).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListRequest {
    /// The `next` of the page before. `None` lists the folder afresh.
    #[uniffi(default = None)]
    pub cursor: Option<String>,
    /// The most entries to return, from 1 to 1,000.
    #[uniffi(default = 200)]
    pub limit: u32,
    /// The order.
    pub sort: SortKey,
    /// Largest, newest or last name first.
    #[uniffi(default = false)]
    pub descending: bool,
    /// Folders before files, whatever the order.
    #[uniffi(default = true)]
    pub folders_first: bool,
    /// Include entries the store marks hidden.
    #[uniffi(default = true)]
    pub show_hidden: bool,
}

impl Default for ListRequest {
    fn default() -> Self {
        Self {
            cursor: None,
            limit: 200,
            sort: SortKey::Name,
            descending: false,
            folders_first: true,
            show_hidden: true,
        }
    }
}

/// One page of a folder (ARCHITECTURE §9.1: long lists are paged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct EntryPage {
    /// The entries, in the order asked for.
    pub entries: Vec<FileEntry>,
    /// Pass this as [`ListRequest::cursor`] for the next page. `None` when
    /// this page is the last.
    pub next: Option<String>,
    /// How many entries the folder has in all, with this request's
    /// hidden-files choice.
    pub total: u64,
}

/// How far a file job has got. Carried by [`Event::FileProgress`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FileProgress {
    /// The location being read from, or deleted in.
    pub location_id: i64,
    /// The entry being worked on now.
    pub path: String,
    /// Bytes moved so far, over the whole job.
    pub bytes_done: u64,
    /// Bytes the job will move, when known.
    pub bytes_total: Option<u64>,
    /// Files finished so far.
    pub files_done: u64,
    /// Files the job covers, when known.
    pub files_total: Option<u64>,
}

/// What a file job did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, uniffi::Record)]
pub struct FileReport {
    /// Files copied or deleted.
    pub files: u64,
    /// Folders created or deleted.
    pub folders: u64,
    /// Bytes moved.
    pub bytes: u64,
    /// Entries left alone, with the reason for each: a link, a special
    /// file, a file that was already there.
    pub skipped: Vec<SkippedEntry>,
    /// How long it took, in milliseconds.
    pub millis: u64,
}

/// An entry a file job left alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SkippedEntry {
    /// The entry.
    pub path: String,
    /// A stable code: `link`, `special`, `exists`, `damaged`.
    pub reason: String,
}

job_handle!(
    /// A download, upload, copy or delete in progress: cancel it, or wait
    /// for what it did. Progress arrives as [`Event::FileProgress`] with
    /// this handle's `id()`.
    FileJob => FileReport
);

struct Listed {
    entries: Arc<Vec<FileEntry>>,
    at: Instant,
}

/// Folder listings kept for a moment, so that the pages after the first do
/// not list the folder again. In memory only: a vault's names are never
/// written down (SPEC §10.5), and the listings are dropped when any vault
/// locks.
#[derive(Default)]
pub(crate) struct Listings {
    kept: Mutex<HashMap<(i64, String), Listed>>,
    /// Goes up whenever a listing is dropped because its folder changed.
    /// One that was being read from the store meanwhile may show the
    /// folder as it was: it is handed to whoever asked, and not kept.
    dropped: AtomicU64,
}

impl std::fmt::Debug for Listings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Listings")
    }
}

impl Listings {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(i64, String), Listed>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, location: i64, path: &str) -> Option<Arc<Vec<FileEntry>>> {
        self.lock()
            .get(&(location, path.to_owned()))
            .filter(|listed| listed.at.elapsed() < LISTING_TTL)
            .map(|listed| Arc::clone(&listed.entries))
    }

    /// What [`put`](Self::put) is told, read before the store is asked.
    fn mark(&self) -> u64 {
        self.dropped.load(Ordering::Acquire)
    }

    /// Keeps a listing, unless one was dropped since `asked` was read.
    fn put(&self, location: i64, path: &str, entries: Arc<Vec<FileEntry>>, asked: u64) {
        let mut kept = self.lock();
        if self.mark() != asked {
            return;
        }
        kept.retain(|_, listed| listed.at.elapsed() < LISTING_TTL);
        if kept.len() >= LISTINGS_KEPT
            && let Some(oldest) = kept
                .iter()
                .min_by_key(|(_, listed)| listed.at)
                .map(|(key, _)| key.clone())
        {
            kept.remove(&oldest);
        }
        kept.insert(
            (location, path.to_owned()),
            Listed {
                entries,
                at: Instant::now(),
            },
        );
    }

    pub(crate) fn forget_location(&self, location: i64) {
        let mut kept = self.lock();
        self.dropped.fetch_add(1, Ordering::AcqRel);
        kept.retain(|(kept, _), _| *kept != location);
    }

    /// Drops the listing of one folder, and of the folders below it when
    /// `below` is set.
    pub(crate) fn forget_folder(&self, location: i64, path: &str, below: bool) {
        let mut kept = self.lock();
        self.dropped.fetch_add(1, Ordering::AcqRel);
        let prefix = format!("{path}/");
        kept.retain(|(at, folder), _| {
            *at != location
                || !(folder == path || (below && (path.is_empty() || folder.starts_with(&prefix))))
        });
    }

    pub(crate) fn clear(&self) {
        let mut kept = self.lock();
        self.dropped.fetch_add(1, Ordering::AcqRel);
        kept.clear();
    }
}

/// A name as a key that sorts the way people expect: without case, and
/// with runs of digits compared as numbers.
pub(crate) fn natural_key(name: &str) -> Vec<(u8, u128, String)> {
    let mut key = Vec::new();
    let mut chars = name.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut number: u128 = 0;
            while let Some(&d) = chars.peek().filter(|d| d.is_ascii_digit()) {
                number = number
                    .saturating_mul(10)
                    .saturating_add(u128::from(d.to_digit(10).unwrap_or(0)));
                chars.next();
            }
            key.push((0, number, String::new()));
        } else {
            let mut text = String::new();
            while let Some(&t) = chars.peek().filter(|t| !t.is_ascii_digit()) {
                text.extend(t.to_lowercase());
                chars.next();
            }
            key.push((1, 0, text));
        }
    }
    key
}

pub(crate) fn sorted(entries: &[FileEntry], request: &ListRequest) -> Vec<FileEntry> {
    let mut entries: Vec<FileEntry> = entries
        .iter()
        .filter(|entry| request.show_hidden || !entry.hidden)
        .cloned()
        .collect();
    entries.sort_by(|a, b| {
        let by_name = || {
            natural_key(&a.name)
                .cmp(&natural_key(&b.name))
                .then_with(|| a.name.cmp(&b.name))
        };
        let order = match request.sort {
            SortKey::Name => by_name(),
            SortKey::Modified => a.modified_ms.cmp(&b.modified_ms).then_with(by_name),
            SortKey::Size => a.size.cmp(&b.size).then_with(by_name),
        };
        let order = if request.descending {
            order.reverse()
        } else {
            order
        };
        if request.folders_first {
            let folder = |entry: &FileEntry| entry.kind != EntryKind::Folder;
            folder(a).cmp(&folder(b)).then(order)
        } else {
            order
        }
    });
    entries
}

fn page_of(entries: Vec<FileEntry>, request: &ListRequest) -> Result<EntryPage, FerryError> {
    let offset = match request.cursor.as_deref() {
        None => 0,
        Some(cursor) => cursor.parse::<usize>().map_err(|_| {
            FerryError::new(ErrorKind::Unsupported, "files.cursor.invalid")
                .with_message("the cursor is not one a listing returned")
        })?,
    };
    let limit = request.limit.clamp(1, 1000) as usize;
    let total = entries.len();
    let end = offset.saturating_add(limit).min(total);
    let page: Vec<FileEntry> = entries.into_iter().skip(offset).take(limit).collect();
    Ok(EntryPage {
        entries: page,
        next: (end < total).then(|| end.to_string()),
        total: total as u64,
    })
}

/// Reports a job's progress, no more often than is useful.
struct Meter {
    bus_job: u64,
    location_id: i64,
    bytes: AtomicU64,
    files: AtomicU64,
    bytes_total: Option<u64>,
    files_total: Option<u64>,
    last: Mutex<Instant>,
}

impl Meter {
    fn new(
        job: &JobContext,
        location_id: i64,
        bytes_total: Option<u64>,
        files_total: Option<u64>,
    ) -> Self {
        Self {
            bus_job: job.id(),
            location_id,
            bytes: AtomicU64::new(0),
            files: AtomicU64::new(0),
            bytes_total,
            files_total,
            last: Mutex::new(
                Instant::now()
                    .checked_sub(PROGRESS_EVERY)
                    .unwrap_or_else(Instant::now),
            ),
        }
    }

    fn emit(&self, bus: &Bus, path: &str, force: bool) {
        {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            if !force && last.elapsed() < PROGRESS_EVERY {
                return;
            }
            *last = Instant::now();
        }
        bus.emit(Event::FileProgress {
            job: self.bus_job,
            progress: FileProgress {
                location_id: self.location_id,
                path: path.to_owned(),
                bytes_done: self.bytes.load(Ordering::Relaxed),
                bytes_total: self.bytes_total,
                files_done: self.files.load(Ordering::Relaxed),
                files_total: self.files_total,
            },
        });
    }
}

fn io_error(code: &str, path: &Path, error: &std::io::Error) -> FerryError {
    FerryError::from_io(code, path, error)
}

fn millis_since(began: Instant) -> u64 {
    u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn already_exists(path: &str) -> FerryError {
    FerryError::new(ErrorKind::Conflict, "files.exists")
        .with_retryable(false)
        .with_path(path)
        .with_message("something is already there")
}

/// The bytes of a device file as a stream that can be opened again, so the
/// retry layer may repeat a failed upload (ARCHITECTURE §6.4).
fn device_file_stream(path: PathBuf) -> ByteStream {
    let stream = futures_util::stream::unfold(
        (path, None::<tokio::fs::File>, false),
        |(path, mut file, done)| async move {
            if done {
                return None;
            }
            if file.is_none() {
                match tokio::fs::File::open(&path).await {
                    Ok(opened) => file = Some(opened),
                    Err(error) => {
                        return Some((Err(ferry_store::Error::from_io(error)), (path, None, true)));
                    }
                }
            }
            let mut buffer = vec![0_u8; UPLOAD_CHUNK];
            let read = match file.as_mut() {
                Some(file) => file.read(&mut buffer).await,
                None => Ok(0),
            };
            match read {
                Ok(0) => None,
                Ok(n) => {
                    buffer.truncate(n);
                    Some((Ok(Bytes::from(buffer)), (path, file, false)))
                }
                Err(error) => Some((Err(ferry_store::Error::from_io(error)), (path, None, true))),
            }
        },
    );
    Box::pin(stream)
}

impl Shared {
    /// A file call changed what is at `path`: the folder it is in, and
    /// whatever is kept about what lies below, is asked for again
    /// (`folders.rs`).
    pub(crate) fn file_call_changed(&self, location_id: i64, path: &RelPath) {
        let folder = path.parent().unwrap_or_default();
        self.folder_written(location_id, folder.as_str(), true);
    }

    async fn list_folder(
        &self,
        location_id: i64,
        path: &str,
        request: ListRequest,
    ) -> Result<EntryPage, FerryError> {
        // Always through the store first: a locked vault says so here, and
        // nothing kept from before it locked is handed out.
        let store = self.store(location_id).await?;
        let dir = rel_path(path)?;
        let kept = request
            .cursor
            .as_ref()
            .and_then(|_| self.listings.get(location_id, dir.as_str()));
        let entries = match kept {
            Some(entries) => entries,
            None => {
                let asked = self.listings.mark();
                let listed: Vec<FileEntry> = store
                    .list_all(&dir)
                    .await?
                    .iter()
                    .map(FileEntry::from)
                    .collect();
                let listed = Arc::new(listed);
                self.listings
                    .put(location_id, dir.as_str(), Arc::clone(&listed), asked);
                listed
            }
        };
        page_of(sorted(&entries, &request), &request)
    }

    /// A folder's entries for Browse inside a vault, never from disk:
    /// from the store, or from what was kept in memory a moment ago.
    pub(crate) async fn entries_in_memory(
        &self,
        location_id: i64,
        path: &str,
        fresh: bool,
    ) -> Result<Arc<Vec<FileEntry>>, FerryError> {
        // Through the store first, so a locked vault says so.
        let store = self.store(location_id).await?;
        let dir = rel_path(path)?;
        if !fresh && let Some(kept) = self.listings.get(location_id, dir.as_str()) {
            return Ok(kept);
        }
        let asked = self.listings.mark();
        let listed: Vec<FileEntry> = store
            .list_all(&dir)
            .await?
            .iter()
            .map(FileEntry::from)
            .collect();
        let listed = Arc::new(listed);
        self.listings
            .put(location_id, dir.as_str(), Arc::clone(&listed), asked);
        Ok(listed)
    }

    /// Brings one file down to a path on the device.
    async fn download_file(
        &self,
        store: &Arc<dyn Store>,
        from: &RelPath,
        to: &Path,
        overwrite: bool,
        meter: &Meter,
        job: &JobContext,
    ) -> Result<u64, FerryError> {
        if !overwrite && tokio::fs::try_exists(to).await.unwrap_or(false) {
            return Err(already_exists(&to.to_string_lossy()));
        }
        let entry = store.stat(from).await?;
        if let Some(parent) = to.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| io_error("files.download.folder", parent, &e))?;
        }
        // Written beside its final place and moved in when whole, so a
        // reader never sees half a file and an interruption leaves nothing
        // that looks like one (SPEC §6.6).
        let mut partial = to.as_os_str().to_owned();
        partial.push(format!(".~part-{}", job.id()));
        let partial = PathBuf::from(partial);
        let result = async {
            let mut stream = store.read(from, None).await?;
            let mut file = tokio::fs::File::create(&partial)
                .await
                .map_err(|e| io_error("files.download.create", &partial, &e))?;
            let mut written = 0_u64;
            while let Some(chunk) = job
                .until_cancelled(async { Ok(stream.next().await) })
                .await?
            {
                let chunk = chunk?;
                file.write_all(&chunk)
                    .await
                    .map_err(|e| io_error("files.download.write", &partial, &e))?;
                written += chunk.len() as u64;
                meter.bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                meter.emit(&self.bus, from.as_str(), false);
            }
            // `write_all` returns before the bytes are on disk (SPEC §27).
            file.flush()
                .await
                .map_err(|e| io_error("files.download.write", &partial, &e))?;
            if let Some(expected) = entry.size
                && expected != written
            {
                return Err(FerryError::new(ErrorKind::Corrupt, "files.download.size")
                    .with_path(from.as_str())
                    .with_message(format!("{written} bytes arrived, {expected} expected")));
            }
            let file = file.into_std().await;
            if let Some(modified) = entry.modified {
                // Best effort: a file system that cannot keep the time
                // still has the file.
                let _ = file.set_modified(modified.into());
            }
            drop(file);
            tokio::fs::rename(&partial, to)
                .await
                .map_err(|e| io_error("files.download.place", to, &e))?;
            Ok(written)
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&partial).await;
        }
        result
    }

    /// Sends one device file up to a path in a location.
    async fn upload_file(
        self: &Arc<Self>,
        store: &Arc<dyn Store>,
        from: &Path,
        to: &RelPath,
        overwrite: bool,
        meter: &Arc<Meter>,
        job: &JobContext,
    ) -> Result<u64, FerryError> {
        let found = tokio::fs::metadata(from)
            .await
            .map_err(|e| io_error("files.upload.source", from, &e))?;
        if !found.is_file() {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "files.upload.not-a-file")
                    .with_path(from.to_string_lossy()),
            );
        }
        let size = found.len();
        let abilities = store.abilities();
        let mut options = WriteOptions::new().expect_size(size);
        if !overwrite {
            if abilities.has(Ability::WriteIfAbsent) {
                options = options.if_absent();
            } else if store.exists(to).await? {
                return Err(already_exists(to.as_str()));
            }
        }
        if abilities.has(Ability::SetModified)
            && let Ok(modified) = found.modified()
        {
            options = options.modified(Timestamp::from(modified));
        }
        let source = from.to_owned();
        let counter = Arc::clone(meter);
        let core = Arc::clone(self);
        let shown = to.as_str().to_owned();
        // A repeated attempt reads the file again from the start, so the
        // count starts again with it.
        let base = meter.bytes.load(Ordering::Relaxed);
        let body = Body::restartable(move || {
            counter.bytes.store(base, Ordering::Relaxed);
            let counter = Arc::clone(&counter);
            let core = Arc::clone(&core);
            let shown = shown.clone();
            Box::pin(device_file_stream(source.clone()).inspect(move |chunk| {
                if let Ok(chunk) = chunk {
                    counter
                        .bytes
                        .fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    counter.emit(&core.bus, &shown, false);
                }
            }))
        })
        .with_size(size);
        job.until_cancelled(async { Ok(store.write(to, body, options).await?) })
            .await
            .map_err(|error| {
                if error.detail().code == "store.conflict.already_exists" {
                    already_exists(to.as_str())
                } else {
                    error
                }
            })?;
        Ok(size)
    }

    /// Copies one file from a location to a location, streaming.
    #[allow(clippy::too_many_arguments)]
    async fn copy_file(
        self: &Arc<Self>,
        from_store: &Arc<dyn Store>,
        from: &RelPath,
        to_store: &Arc<dyn Store>,
        to: &RelPath,
        overwrite: bool,
        meter: &Arc<Meter>,
        job: &JobContext,
    ) -> Result<u64, FerryError> {
        let entry = from_store.stat(from).await?;
        let size = entry.size.unwrap_or(0);
        let abilities = to_store.abilities();
        let mut options = WriteOptions::new().expect_size(size);
        if !overwrite {
            if abilities.has(Ability::WriteIfAbsent) {
                options = options.if_absent();
            } else if to_store.exists(to).await? {
                return Err(already_exists(to.as_str()));
            }
        }
        if abilities.has(Ability::SetModified)
            && let Some(modified) = entry.modified
        {
            options = options.modified(modified);
        }
        let counter = Arc::clone(meter);
        let core = Arc::clone(self);
        let shown = from.as_str().to_owned();
        let stream = from_store.read(from, None).await?;
        // One-shot: the source is another store's stream. A failure
        // part-way is reported, not repeated (ARCHITECTURE §6.4).
        let body = Body::from_stream(stream.inspect(move |chunk| {
            if let Ok(chunk) = chunk {
                counter
                    .bytes
                    .fetch_add(chunk.len() as u64, Ordering::Relaxed);
                counter.emit(&core.bus, &shown, false);
            }
        }))
        .with_size(size);
        job.until_cancelled(async { Ok(to_store.write(to, body, options).await?) })
            .await
            .map_err(|error| {
                if error.detail().code == "store.conflict.already_exists" {
                    already_exists(to.as_str())
                } else {
                    error
                }
            })?;
        Ok(size)
    }

    #[allow(clippy::too_many_arguments)]
    async fn copy_tree(
        self: &Arc<Self>,
        from_location: i64,
        from: RelPath,
        to_location: i64,
        to: RelPath,
        overwrite: bool,
        job: JobContext,
    ) -> Result<FileReport, FerryError> {
        let began = Instant::now();
        let from_store = self.store(from_location).await?;
        let to_store = self.store(to_location).await?;
        let top = from_store.stat(&from).await?;
        let mut report = FileReport::default();

        // (source entry, destination path), folders before their contents.
        let mut work: Vec<(Entry, RelPath)> = Vec::new();
        if top.is_folder() {
            if from_location == to_location && to.starts_with(&from) {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "files.copy.into-itself")
                        .with_path(to.as_str())
                        .with_message("a folder cannot be copied into itself"),
                );
            }
            work.push((top.clone(), to.clone()));
            for entry in from_store.walk_all(&from).await? {
                job.check()?;
                let Some(tail) = entry.path.strip_prefix(&from) else {
                    continue;
                };
                let target = to.join_path(&tail);
                work.push((entry, target));
            }
        } else {
            work.push((top, to.clone()));
        }
        let files_total = work.iter().filter(|(entry, _)| entry.is_file()).count() as u64;
        let bytes_total: u64 = work.iter().filter_map(|(entry, _)| entry.size).sum();
        let meter = Arc::new(Meter::new(
            &job,
            from_location,
            Some(bytes_total),
            Some(files_total),
        ));
        for (entry, target) in work {
            job.check()?;
            match entry.kind {
                ferry_store::EntryKind::Folder => {
                    to_store.create_dir(&target).await?;
                    report.folders += 1;
                }
                ferry_store::EntryKind::File => {
                    let copied = self
                        .copy_file(
                            &from_store,
                            &entry.path,
                            &to_store,
                            &target,
                            overwrite,
                            &meter,
                            &job,
                        )
                        .await;
                    match copied {
                        Ok(bytes) => {
                            report.files += 1;
                            report.bytes += bytes;
                            meter.files.fetch_add(1, Ordering::Relaxed);
                        }
                        // In a tree, a file already there is left and
                        // reported; a single file that is there is the
                        // caller's answer.
                        Err(error)
                            if error.detail().code == "files.exists" && !from.eq(&entry.path) =>
                        {
                            report.skipped.push(SkippedEntry {
                                path: entry.path.as_str().to_owned(),
                                reason: "exists".to_owned(),
                            });
                        }
                        Err(error) => return Err(error),
                    }
                }
                ferry_store::EntryKind::Link => report.skipped.push(SkippedEntry {
                    path: entry.path.as_str().to_owned(),
                    reason: "link".to_owned(),
                }),
                // A damaged file (SPEC §10.4) has nothing to copy. Asked
                // for by itself, that is the answer; met in a folder, it
                // is left and said, and the rest is copied.
                _ if entry.damaged && from.eq(&entry.path) => {
                    return Err(ferry_store::Error::corrupt(
                        "the file is damaged and cannot be read: it can only be deleted",
                    )
                    .with_reason(ferry_store::Reason::Damaged)
                    .with_path(&entry.path)
                    .into());
                }
                _ if entry.damaged => report.skipped.push(SkippedEntry {
                    path: entry.path.as_str().to_owned(),
                    reason: "damaged".to_owned(),
                }),
                _ => report.skipped.push(SkippedEntry {
                    path: entry.path.as_str().to_owned(),
                    reason: "special".to_owned(),
                }),
            }
            meter.emit(&self.bus, entry.path.as_str(), false);
        }
        self.listings.forget_location(to_location);
        meter.emit(&self.bus, to.as_str(), true);
        report.millis = millis_since(began);
        Ok(report)
    }

    async fn delete_tree(
        self: &Arc<Self>,
        location_id: i64,
        path: RelPath,
        recursive: bool,
        job: JobContext,
    ) -> Result<FileReport, FerryError> {
        let began = Instant::now();
        if path.is_root() {
            return Err(FerryError::new(ErrorKind::Unsupported, "files.delete.root")
                .with_message("a location's root is removed by removing the location"));
        }
        let store = self.store(location_id).await?;
        let top = store.stat(&path).await?;
        let mut report = FileReport::default();
        let mut doomed: Vec<Entry> = Vec::new();
        if top.is_folder() && recursive {
            // Deepest first, so each folder is empty when its turn comes.
            doomed = store.walk_all(&path).await?;
            doomed.sort_by_key(|entry| std::cmp::Reverse(entry.path.depth()));
        }
        doomed.push(top);
        let meter = Meter::new(&job, location_id, None, Some(doomed.len() as u64));
        for entry in doomed {
            job.check()?;
            match store.delete(&entry.path).await {
                Ok(()) => {}
                // Gone already is what was wanted.
                Err(error) if error.is_not_found() => {}
                Err(error) => return Err(error.into()),
            }
            if entry.is_folder() {
                report.folders += 1;
            } else {
                report.files += 1;
                report.bytes += entry.size.unwrap_or(0);
            }
            meter.files.fetch_add(1, Ordering::Relaxed);
            meter.emit(&self.bus, entry.path.as_str(), false);
        }
        self.ops
            .item_deleted(ferry_db::LocationId(location_id), path.as_str());
        self.listings.forget_location(location_id);
        meter.emit(&self.bus, path.as_str(), true);
        report.millis = millis_since(began);
        Ok(report)
    }
}

#[uniffi::export]
impl Core {
    /// Lists one folder of a location, a page at a time.
    ///
    /// A request without a cursor lists the folder afresh; the pages after
    /// it are cut from that same listing while it is kept, about a minute.
    ///
    /// # Errors
    ///
    /// `NotFound` when the folder is not there; `Conflict`, code
    /// `store.conflict.not_a_folder`, for a file; `Locked`, code
    /// `vault.locked`, inside a locked vault; `Corrupt` inside a vault
    /// with an entry that cannot be read (SPEC §10.4); and the store's own
    /// `Unreachable` or `Auth`.
    pub async fn list(
        &self,
        location_id: i64,
        path: String,
        request: ListRequest,
    ) -> Result<EntryPage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.list_folder(location_id, &path, request).await }).await
    }

    /// One entry. The root of a location is a folder with the empty path.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    pub async fn stat(&self, location_id: i64, path: String) -> Result<FileEntry, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let store = shared.store(location_id).await?;
            Ok(FileEntry::from(&store.stat(&rel_path(&path)?).await?))
        })
        .await
    }

    /// Reads part of a file into memory: at most [`SMALL_LIMIT`] bytes
    /// (ARCHITECTURE §9.1). For the editor, previews, and reading a file
    /// through in pieces. Inside a vault only the chunks that cover the
    /// range are decrypted (SPEC §10.4).
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `files.read.too-large`, for more than the
    /// limit; `NotFound`; `Conflict` for a folder.
    pub async fn read_range(
        &self,
        location_id: i64,
        path: String,
        offset: u64,
        length: u64,
    ) -> Result<Vec<u8>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if length > SMALL_LIMIT {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "files.read.too-large")
                        .with_message("at most 1 MiB is read into memory at a time"),
                );
            }
            let store = shared.store(location_id).await?;
            let bytes = store
                .read_range(&rel_path(&path)?, ByteRange::new(offset, length))
                .await?;
            Ok(bytes.to_vec())
        })
        .await
    }

    /// Writes a whole small file from memory: at most [`SMALL_LIMIT`]
    /// bytes. For the editor and for New File.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `files.write.too-large`; `Conflict`, code
    /// `files.exists`, when something is there and `overwrite` is off.
    pub async fn write_small(
        &self,
        location_id: i64,
        path: String,
        content: Vec<u8>,
        overwrite: bool,
    ) -> Result<FileEntry, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if content.len() as u64 > SMALL_LIMIT {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "files.write.too-large")
                        .with_message("at most 1 MiB is written from memory at a time"),
                );
            }
            shared.refuse_ferry_own(location_id, &path)?;
            let store = shared.store(location_id).await?;
            let target = rel_path(&path)?;
            let mut options = WriteOptions::new().expect_size(content.len() as u64);
            if !overwrite {
                if store.abilities().has(Ability::WriteIfAbsent) {
                    options = options.if_absent();
                } else if store.exists(&target).await? {
                    return Err(already_exists(target.as_str()));
                }
            }
            let written = store
                .write(&target, Body::from_bytes(content), options)
                .await
                .map_err(|error| {
                    let error = FerryError::from(error);
                    if error.detail().code == "store.conflict.already_exists" {
                        already_exists(target.as_str())
                    } else {
                        error
                    }
                })?;
            shared.listings.forget_location(location_id);
            shared.file_call_changed(location_id, &target);
            Ok(FileEntry::from(&written))
        })
        .await
    }

    /// Creates a folder and any missing parents. Succeeds when it is
    /// already there.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `store.conflict.not_a_folder`, when the path or a
    /// parent is a file.
    pub async fn create_folder(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<FileEntry, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.refuse_ferry_own(location_id, &path)?;
            let store = shared.store(location_id).await?;
            let target = rel_path(&path)?;
            store.create_dir(&target).await?;
            shared.listings.forget_location(location_id);
            shared.file_call_changed(location_id, &target);
            // A store without empty folders has nothing to show yet
            // (ARCHITECTURE §6.1): answer with what was asked for.
            match store.try_stat(&target).await? {
                Some(entry) => Ok(FileEntry::from(&entry)),
                None => Ok(FileEntry::from(&Entry::folder(target))),
            }
        })
        .await
    }

    /// Renames or moves a file or folder inside one location. A folder
    /// moves with everything in it. Nothing is overwritten.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`, code `store.conflict.already_exists`, when
    /// the destination is taken; `Unsupported` where the store cannot
    /// rename.
    pub async fn rename(
        &self,
        location_id: i64,
        from: String,
        to: String,
    ) -> Result<FileEntry, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.refuse_ferry_own(location_id, &from)?;
            shared.refuse_ferry_own(location_id, &to)?;
            let store = shared.store(location_id).await?;
            let (from, to) = (rel_path(&from)?, rel_path(&to)?);
            let moved = store.rename(&from, &to).await?;
            let at = ferry_db::LocationId(location_id);
            shared
                .ops
                .item_moved((at, from.as_str()), (at, to.as_str()));
            shared.listings.forget_location(location_id);
            shared.file_call_changed(location_id, &from);
            shared.file_call_changed(location_id, &to);
            Ok(FileEntry::from(&moved))
        })
        .await
    }

    /// Brings one file down to a path on the device. The file appears at
    /// `local_path` only when it is whole.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`. What the transfer meets comes from
    /// the handle's `wait()`: `Conflict`, code `files.exists`, when
    /// something is at `local_path` and `overwrite` is off; `Corrupt`,
    /// code `files.download.size`, when fewer bytes arrived than the store
    /// promised.
    pub fn download(
        &self,
        location_id: i64,
        path: String,
        local_path: String,
        overwrite: bool,
    ) -> Result<Arc<FileJob>, FerryError> {
        self.shared.ensure_running()?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move {
                let began = Instant::now();
                let store = core.store(location_id).await?;
                let from = rel_path(&path)?;
                let size = store.stat(&from).await?.size;
                let meter = Meter::new(&job, location_id, size, Some(1));
                let bytes = core
                    .download_file(
                        &store,
                        &from,
                        Path::new(&local_path),
                        overwrite,
                        &meter,
                        &job,
                    )
                    .await?;
                meter.files.store(1, Ordering::Relaxed);
                meter.emit(&core.bus, from.as_str(), true);
                Ok(FileReport {
                    files: 1,
                    bytes,
                    millis: millis_since(began),
                    ..FileReport::default()
                })
            },
        )?;
        Ok(FileJob::new(job))
    }

    /// Sends one file from a path on the device up to a location. Missing
    /// parent folders are created. The file's modified time is kept where
    /// the store can set one.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`. From `wait()`: `Conflict`, code
    /// `files.exists`, when something is there and `overwrite` is off;
    /// `NotFound`, code `files.upload.source`, when `local_path` is not
    /// there.
    pub fn upload(
        &self,
        local_path: String,
        location_id: i64,
        path: String,
        overwrite: bool,
    ) -> Result<Arc<FileJob>, FerryError> {
        self.shared.ensure_running()?;
        self.shared.refuse_ferry_own(location_id, &path)?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move {
                let began = Instant::now();
                let store = core.store(location_id).await?;
                let to = rel_path(&path)?;
                let source = PathBuf::from(&local_path);
                let size = tokio::fs::metadata(&source).await.ok().map(|m| m.len());
                let meter = Arc::new(Meter::new(&job, location_id, size, Some(1)));
                let bytes = core
                    .upload_file(&store, &source, &to, overwrite, &meter, &job)
                    .await?;
                core.listings.forget_location(location_id);
                core.file_call_changed(location_id, &to);
                meter.files.store(1, Ordering::Relaxed);
                meter.emit(&core.bus, to.as_str(), true);
                Ok(FileReport {
                    files: 1,
                    bytes,
                    millis: millis_since(began),
                    ..FileReport::default()
                })
            },
        )?;
        Ok(FileJob::new(job))
    }

    /// Copies a file, or a folder with everything in it, from one location
    /// to another or within one. Content is streamed from store to store;
    /// into or out of a vault it is encrypted or decrypted on the way and
    /// never written anywhere else (SPEC §10.4, SPEC §10.5).
    ///
    /// In a folder, a file already at the destination is left alone and
    /// listed in the report unless `overwrite` is on. Links and special
    /// files are listed and not copied (SPEC §6.3).
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`. From `wait()`: `Conflict`, code
    /// `files.exists`, for a single file that is already there;
    /// `Unsupported`, code `files.copy.into-itself`.
    pub fn copy(
        &self,
        from_location_id: i64,
        from_path: String,
        to_location_id: i64,
        to_path: String,
        overwrite: bool,
    ) -> Result<Arc<FileJob>, FerryError> {
        self.shared.ensure_running()?;
        self.shared.refuse_ferry_own(to_location_id, &to_path)?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move {
                let from = rel_path(&from_path)?;
                let to = rel_path(&to_path)?;
                let done = core
                    .copy_tree(
                        from_location_id,
                        from,
                        to_location_id,
                        to.clone(),
                        overwrite,
                        job,
                    )
                    .await;
                // Whatever came of it: a copy that stopped half-way wrote.
                core.file_call_changed(to_location_id, &to);
                done
            },
        )?;
        Ok(FileJob::new(job))
    }

    /// Deletes a file, a link, or a folder. A folder that is not empty
    /// needs `recursive`, and is then deleted file by file, deepest first,
    /// stopping at the first failure. **There is no trash here**: a sync
    /// keeps what it removes (SPEC §6.8); this is the user deleting by
    /// hand.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`. From `wait()`: `NotFound`;
    /// `Conflict`, code `store.conflict.folder_not_empty`, without
    /// `recursive`; `Unsupported`, code `files.delete.root`.
    pub fn delete(
        &self,
        location_id: i64,
        path: String,
        recursive: bool,
    ) -> Result<Arc<FileJob>, FerryError> {
        self.shared.ensure_running()?;
        self.shared.refuse_ferry_own(location_id, &path)?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move {
                let target = rel_path(&path)?;
                let done = core
                    .delete_tree(location_id, target.clone(), recursive, job)
                    .await;
                core.file_call_changed(location_id, &target);
                done
            },
        )?;
        Ok(FileJob::new(job))
    }
}

#[cfg(test)]
mod tests;
