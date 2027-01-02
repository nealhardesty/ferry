//! Opening and editing files (SPEC §9.3, §22.1).
//!
//! A viewer needs a file it can open by path. A device file is opened where
//! it is. Anything else is downloaded once to a *working copy* in app
//! storage, and the viewer or editor works on that. Saving uploads it with
//! a precondition on the version that was downloaded, so an edit made
//! elsewhere in the meantime is never silently overwritten: the save is
//! refused and the app offers a conflict copy, overwriting, or discarding.
//!
//! File content does not cross the binding (ARCHITECTURE §9.1). The one
//! exception is here too: [`Ops::read_small`] and [`Ops::write_small`]
//! carry files under 1 MB as bytes, for the editor and for previews.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use bytes::Bytes;
use ferry_db::{LocationId, keys};
use ferry_store::{
    Body, ByteStream, CancelToken, Entry, Error, ErrorKind, RelPath, Result, Store, StoreExt,
    Timestamp, WriteOptions,
};
use futures_util::{StreamExt, stream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use crate::error::{DbResultExt, OpsError, OpsResult, rel};
use crate::event::OpsEvent;
use crate::immediate::{hex, too_large};
use crate::names::{conflict_name, numbered_name};
use crate::ops::{CHUNK, Ops, SMALL_READ_LIMIT};
use crate::transfer::{Meter, ProgressSink, is_late_clash, metered, write_safely};
use crate::types::{FileStamp, Item};

/// A file a viewer or editor can open by path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingCopy {
    /// Names the copy in later calls. The same file always gets the same
    /// one.
    pub id: String,
    /// Where the file lives.
    pub location: LocationId,
    /// Its path there.
    pub path: String,
    /// The file to open.
    pub local_path: PathBuf,
    /// The file was opened where it is; nothing was copied, and there is
    /// nothing to save or discard (SPEC §17.1: device files open in place).
    pub in_place: bool,
    /// What the file was when it was fetched: the version a save is
    /// checked against.
    pub opened: FileStamp,
    /// When it was fetched, Unix milliseconds.
    pub opened_at: i64,
    /// The local file has been changed since it was fetched and has not
    /// been saved.
    pub edited: bool,
}

/// What to do if the file changed at its source since it was opened
/// (SPEC §9.3 step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveMode {
    /// Save only if it has not changed; otherwise report
    /// [`SaveOutcome::Changed`] and write nothing. The first attempt.
    IfUnchanged,
    /// Keep both: save beside it as a conflict copy (SPEC §6.7).
    ConflictCopy,
    /// Replace whatever is there now.
    Overwrite,
}

/// What a save did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// Saved over the version that was opened.
    Saved(Item),
    /// Saved beside the changed file, under a conflict name.
    SavedAsCopy(Item),
    /// Nothing was written: the file changed at its source since it was
    /// opened. `current` is what is there now; `None` if it was deleted.
    /// The app offers the three choices of SPEC §9.3.
    Changed {
        /// The file as it now is.
        current: Option<Item>,
    },
}

/// A small file, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmallFile {
    /// The file.
    pub item: Item,
    /// Its bytes.
    pub bytes: Vec<u8>,
    /// What it was when read. Hand it back to [`Ops::write_small`].
    pub stamp: FileStamp,
}

/// A fetch in progress ([`Ops::open_file`]).
#[derive(Debug)]
pub struct OpenTask {
    id: u64,
    token: CancelToken,
    work: JoinHandle<OpsResult<WorkingCopy>>,
}

impl OpenTask {
    /// Names this fetch in [`OpsEvent::OpenProgress`].
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Stops the fetch. A partial download is removed.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    /// A handle that cancels this fetch from elsewhere.
    #[must_use]
    pub fn canceller(&self) -> CancelToken {
        self.token.clone()
    }

    /// Waits for the file.
    ///
    /// # Errors
    ///
    /// The store's error; `Cancelled` after [`OpenTask::cancel`].
    pub async fn finish(self) -> OpsResult<WorkingCopy> {
        match self.work.await {
            Ok(result) => result,
            Err(_) => Err(OpsError::new(
                ErrorKind::Internal,
                "the fetch stopped unexpectedly",
            )),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Sidecar {
    location: i64,
    path: String,
    name: String,
    size: Option<u64>,
    modified: Option<i64>,
    version: Option<String>,
    opened_at: i64,
    /// The local file as it was when fetched or last saved.
    local_size: u64,
    local_modified: i64,
}

const SIDECAR: &str = ".ferry-copy.json";

struct OpenSink {
    ops: Ops,
    task: u64,
    total: Option<u64>,
    done: AtomicU64,
    last: std::sync::Mutex<Instant>,
}

impl ProgressSink for OpenSink {
    fn moved(&self, delta: i64) {
        let done = if delta >= 0 {
            self.done.fetch_add(delta.unsigned_abs(), Ordering::Relaxed) + delta.unsigned_abs()
        } else {
            self.done.store(0, Ordering::Relaxed);
            0
        };
        let mut last = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.elapsed() < self.ops.inner.config.progress_interval && Some(done) != self.total {
            return;
        }
        *last = Instant::now();
        drop(last);
        self.ops.emit(OpsEvent::OpenProgress {
            task: self.task,
            bytes_done: done,
            bytes_total: self.total,
        });
    }
}

/// Opening files for viewers and the editor, and saving edits back.
impl Ops {
    /// Fetches a file to where a viewer can open it by path
    /// (ARCHITECTURE §9.2: Browse, read to a file). Progress arrives as
    /// [`OpsEvent::OpenProgress`]; the task can be cancelled.
    ///
    /// A device file is not copied: the task finishes at once with the
    /// file's own path. A file fetched before and unchanged since is not
    /// fetched again. A working copy with unsaved edits is returned as it
    /// is, never overwritten.
    #[must_use]
    pub fn open_file(&self, location: LocationId, path: &str) -> OpenTask {
        let id = self.fresh_id();
        let token = CancelToken::new();
        let (ops, path, task_token) = (self.clone(), path.to_owned(), token.clone());
        let work = tokio::spawn(async move {
            ops.fetch_working_copy(location, &path, id, &task_token)
                .await
                .map_err(|error| OpsError::from(error).in_location(location))
        });
        OpenTask { id, token, work }
    }

    async fn fetch_working_copy(
        &self,
        location: LocationId,
        path: &str,
        task: u64,
        token: &CancelToken,
    ) -> Result<WorkingCopy> {
        let path = rel(path)?;
        let store = token.run(self.store(location)).await?;
        let entry = token.run(store.stat(&path)).await?;
        if let Some(damaged) = crate::queue::uncarriable(&entry).filter(|_| entry.damaged) {
            return Err(damaged);
        }
        if !entry.is_file() {
            return Err(Error::unsupported("only a file can be opened").with_path(&path));
        }
        if let Some(local) = self.inner.stores.local_path(location, &path) {
            return Ok(WorkingCopy {
                id: copy_id(location, &path),
                location,
                path: path.as_str().to_owned(),
                local_path: local,
                in_place: true,
                opened: FileStamp::of(&entry),
                opened_at: self.now(),
                edited: false,
            });
        }

        let id = copy_id(location, &path);
        let dir = self.dir_for(location, &id);
        if let Some(copy) = self.read_copy(&dir).await {
            // Unsaved edits are the user's work: hand them back untouched.
            // An unedited copy of what is still there needs no second fetch.
            if copy.edited || copy.opened.matches(&entry) {
                return Ok(copy);
            }
        }

        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(Error::from_io)?;
        let partial = dir.join(format!(".download-{task}"));
        let local = dir.join(entry.name());
        let sink = Arc::new(OpenSink {
            ops: self.clone(),
            task,
            total: entry.size,
            done: AtomicU64::new(0),
            last: std::sync::Mutex::new(
                Instant::now()
                    .checked_sub(Duration::from_secs(1))
                    .unwrap_or_else(Instant::now),
            ),
        });
        let meter = Meter::new(Some(sink), false);
        let fetched = async {
            let source = token.run(store.read(&path, None)).await?;
            let mut source = metered(source, &meter, token);
            let mut file = tokio::fs::File::create(&partial)
                .await
                .map_err(Error::from_io)?;
            while let Some(chunk) = source.next().await {
                file.write_all(&chunk?).await.map_err(Error::from_io)?;
            }
            // `write_all` returns before the bytes are on disk (SPEC §27).
            file.flush().await.map_err(Error::from_io)?;
            drop(file);
            if let Some(expected) = entry.size
                && expected != meter.sent()
            {
                return Err(Error::corrupt(format!(
                    "{} bytes arrived where {expected} were expected",
                    meter.sent()
                ))
                .with_path(&path));
            }
            tokio::fs::rename(&partial, &local)
                .await
                .map_err(Error::from_io)
        }
        .await;
        if let Err(error) = fetched {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(error);
        }
        let copy = self
            .write_sidecar(&dir, location, &path, &FileStamp::of(&entry), &local)
            .await?;
        Ok(copy)
    }

    /// Saves a working copy back to where it came from (SPEC §9.3 step 3).
    ///
    /// With [`SaveMode::IfUnchanged`] the upload carries a precondition on
    /// the version that was fetched where the store can check one; where
    /// it cannot, the file is looked at just before the write. Either way
    /// the new file appears only when complete, and the old one is not
    /// gone before it does.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is no such working copy; the store's error
    /// when the upload fails. A changed file is not an error: it is
    /// [`SaveOutcome::Changed`].
    pub async fn save_working_copy(&self, id: &str, mode: SaveMode) -> OpsResult<SaveOutcome> {
        let dir = self.copy_dir(id)?;
        let Some(copy) = self.read_copy(&dir).await else {
            return Err(OpsError::new(ErrorKind::NotFound, "no such working copy"));
        };
        let path = rel(&copy.path)?;
        let local = copy.local_path.clone();
        let size = tokio::fs::metadata(&local)
            .await
            .map_err(Error::from_io)?
            .len();
        let body = move || file_body(&local, size);
        let outcome = self
            .save_back(copy.location, &path, &body, size, Some(&copy.opened), mode)
            .await
            .map_err(|error| OpsError::from(error).in_location(copy.location))?;
        match &outcome {
            SaveOutcome::Saved(item) => {
                let stamp = FileStamp {
                    size: item.size,
                    modified: item.modified,
                    version: item.version.clone(),
                };
                self.write_sidecar(&dir, copy.location, &path, &stamp, &copy.local_path)
                    .await?;
            }
            SaveOutcome::SavedAsCopy(_) => {
                // The edits are safe in the copy. The working copy still
                // answers for the original, which is still different.
                self.write_sidecar(&dir, copy.location, &path, &copy.opened, &copy.local_path)
                    .await?;
            }
            SaveOutcome::Changed { .. } => {}
        }
        Ok(outcome)
    }

    /// The working copies there are, edited ones first.
    pub async fn working_copies(&self) -> Vec<WorkingCopy> {
        let mut copies = Vec::new();
        for root in self.copy_roots() {
            let Ok(mut dirs) = tokio::fs::read_dir(root).await else {
                continue;
            };
            while let Ok(Some(dir)) = dirs.next_entry().await {
                if let Some(copy) = self.read_copy(&dir.path()).await
                    && copies.iter().all(|known: &WorkingCopy| known.id != copy.id)
                {
                    copies.push(copy);
                }
            }
        }
        copies.sort_by(|a, b| b.edited.cmp(&a.edited).then(b.opened_at.cmp(&a.opened_at)));
        copies
    }

    /// One working copy, as it now is.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is none with this ID.
    pub async fn working_copy(&self, id: &str) -> OpsResult<WorkingCopy> {
        let dir = self.copy_dir(id)?;
        self.read_copy(&dir)
            .await
            .ok_or_else(|| OpsError::new(ErrorKind::NotFound, "no such working copy"))
    }

    /// Removes a working copy, unsaved edits and all (SPEC §9.3: discard).
    ///
    /// # Errors
    ///
    /// If the files cannot be removed.
    pub async fn discard_working_copy(&self, id: &str) -> OpsResult<()> {
        let dir = self.copy_dir(id)?;
        match tokio::fs::remove_dir_all(&dir).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::from_io(error).into())
            }
            _ => Ok(()),
        }
    }

    /// Makes every working copy of a file in one of `locations`, which are
    /// about to lead elsewhere, one of a file nobody has seen. What a person
    /// changed in it stays, and is listed. It is never saved over the file
    /// of that name at the new place without asking: a save with
    /// [`SaveMode::IfUnchanged`] answers [`SaveOutcome::Changed`]. One that
    /// was not changed is fetched again when it is opened again.
    ///
    /// # Errors
    ///
    /// If one cannot be written down.
    pub async fn part_working_copies(&self, locations: &[LocationId]) -> OpsResult<()> {
        for copy in self.working_copies().await {
            if !locations.contains(&copy.location) {
                continue;
            }
            let file = self.copy_dir(&copy.id)?.join(SIDECAR);
            let text = tokio::fs::read(&file).await.map_err(Error::from_io)?;
            let mut sidecar: Sidecar = serde_json::from_slice(&text)
                .map_err(|error| Error::internal(error.to_string()))?;
            // Another server's sizes, times and tags say nothing here.
            (sidecar.size, sidecar.modified, sidecar.version) = (None, None, None);
            let text =
                serde_json::to_vec(&sidecar).map_err(|error| Error::internal(error.to_string()))?;
            // Whole or not at all: without it the edits would be lost sight of.
            let partial = file.with_extension("new");
            tokio::fs::write(&partial, text)
                .await
                .map_err(Error::from_io)?;
            tokio::fs::rename(&partial, &file)
                .await
                .map_err(Error::from_io)?;
        }
        Ok(())
    }

    /// Removes working copies with no unsaved changes that were fetched
    /// more than seven days ago (SPEC §9.3 step 5). Returns how many went.
    /// Runs at [`Ops::start`].
    ///
    /// # Errors
    ///
    /// If the working folder cannot be read.
    pub fn clean_working_copies(&self) -> OpsResult<u32> {
        let limit = self.now() - i64::from(self.inner.config.working_copy_days) * ferry_db::DAY_MS;
        let dirs = self.copy_roots().into_iter().flat_map(std::fs::read_dir);
        let mut removed = 0;
        for dir in dirs.flatten().flatten() {
            let dir = dir.path();
            let Some(sidecar) = read_sidecar_blocking(&dir) else {
                // A file unpacked from an archive for a viewer: a copy of
                // something read-only, with nothing of the user's in it.
                let unpacked = dir
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("zip-"));
                let made_at = std::fs::metadata(&dir)
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|since| i64::try_from(since.as_millis()).ok());
                if unpacked
                    && made_at.is_some_and(|at| at < limit)
                    && std::fs::remove_dir_all(&dir).is_ok()
                {
                    removed += 1;
                }
                continue;
            };
            let local = dir.join(&sidecar.name);
            if sidecar.opened_at < limit
                && !is_edited(&sidecar, std::fs::metadata(&local).ok().as_ref())
                && std::fs::remove_dir_all(&dir).is_ok()
            {
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Reads a file of at most 1 MB whole, for the editor and for previews
    /// (ARCHITECTURE §9.1).
    ///
    /// # Errors
    ///
    /// `Unsupported` with the code `unsupported.too_large` for a larger
    /// file: open it with [`Ops::open_file`] instead.
    pub async fn read_small(&self, location: LocationId, path: &str) -> OpsResult<SmallFile> {
        let path = rel(path)?;
        let store = self.store(location).await?;
        let entry = store.stat(&path).await?;
        if let Some(size) = entry.size
            && size > SMALL_READ_LIMIT
        {
            return Err(too_large(size).at(path.as_str()));
        }
        let mut stream = store.read(&path, None).await?;
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size.unwrap_or(0)).unwrap_or(0));
        while let Some(chunk) = stream.next().await {
            bytes.extend_from_slice(&chunk?);
            if bytes.len() as u64 > SMALL_READ_LIMIT {
                return Err(too_large(bytes.len() as u64).at(path.as_str()));
            }
        }
        Ok(SmallFile {
            item: Item::from_entry(location, &entry),
            stamp: FileStamp::of(&entry),
            bytes,
        })
    }

    /// Saves a small file from bytes, with the same check as a working
    /// copy: `opened` is the stamp [`Ops::read_small`] returned.
    ///
    /// # Errors
    ///
    /// `Unsupported` with `unsupported.too_large` for more than 1 MB; the
    /// store's error when the write fails.
    pub async fn write_small(
        &self,
        location: LocationId,
        path: &str,
        bytes: Vec<u8>,
        opened: &FileStamp,
        mode: SaveMode,
    ) -> OpsResult<SaveOutcome> {
        if bytes.len() as u64 > SMALL_READ_LIMIT {
            return Err(too_large(bytes.len() as u64).at(path));
        }
        let path = rel(path)?;
        let bytes = Bytes::from(bytes);
        let size = bytes.len() as u64;
        let body = move || Body::from_bytes(bytes.clone());
        self.save_back(location, &path, &body, size, Some(opened), mode)
            .await
            .map_err(|error| OpsError::from(error).in_location(location))
    }

    /// The save itself (SPEC §9.3 steps 3 and 4).
    async fn save_back(
        &self,
        location: LocationId,
        path: &RelPath,
        body: &(dyn Fn() -> Body + Send + Sync),
        size: u64,
        opened: Option<&FileStamp>,
        mode: SaveMode,
    ) -> Result<SaveOutcome> {
        let store = self.store(location).await?;
        let token = CancelToken::new();
        let options = || WriteOptions::new().expect_size(size);
        let parent = path.parent().unwrap_or_default();
        let current = store.try_stat(path).await?;
        if current.as_ref().is_some_and(|entry| !entry.is_file()) {
            return Err(Error::conflict("a folder now has this name").with_path(path));
        }
        let unchanged = match (&current, opened) {
            (Some(now), Some(then)) => then.matches(now),
            // Nothing to compare with: the caller did not open a version.
            (_, None) => true,
            (None, Some(_)) => false,
        };
        let changed = |current: Option<Entry>| SaveOutcome::Changed {
            current: current.map(|entry| Item::from_entry(location, &entry)),
        };

        let outcome = match mode {
            SaveMode::IfUnchanged if !unchanged => return Ok(changed(current)),
            SaveMode::IfUnchanged | SaveMode::Overwrite => {
                let _placing = self.placing();
                let written = write_safely(
                    &store,
                    path,
                    body(),
                    options(),
                    current.as_ref(),
                    &token,
                    &self.scratch_id(),
                )
                .await;
                match written {
                    Ok(entry) => SaveOutcome::Saved(Item::from_entry(location, &entry)),
                    // It changed between our look and the write, and the
                    // store's own precondition caught it.
                    Err(error) if is_late_clash(&error) => {
                        if mode == SaveMode::Overwrite {
                            let now = store.try_stat(path).await?;
                            let _placing = self.placing();
                            let entry = write_safely(
                                &store,
                                path,
                                body(),
                                options(),
                                now.as_ref(),
                                &token,
                                &self.scratch_id(),
                            )
                            .await?;
                            SaveOutcome::Saved(Item::from_entry(location, &entry))
                        } else {
                            return Ok(changed(store.try_stat(path).await?));
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
            SaveMode::ConflictCopy if unchanged && current.is_some() => {
                // Nothing to conflict with after all: an ordinary save.
                let _placing = self.placing();
                let entry = write_safely(
                    &store,
                    path,
                    body(),
                    options(),
                    current.as_ref(),
                    &token,
                    &self.scratch_id(),
                )
                .await?;
                SaveOutcome::Saved(Item::from_entry(location, &entry))
            }
            SaveMode::ConflictCopy => {
                let target = match &current {
                    // Deleted at the source: the edit takes the name back.
                    None => path.clone(),
                    Some(_) => self.conflict_path(&*store, path).await?,
                };
                let _placing = self.placing();
                let entry = write_safely(
                    &store,
                    &target,
                    body(),
                    options(),
                    None,
                    &token,
                    &self.scratch_id(),
                )
                .await?;
                let item = Item::from_entry(location, &entry);
                if current.is_none() {
                    SaveOutcome::Saved(item)
                } else {
                    SaveOutcome::SavedAsCopy(item)
                }
            }
        };
        self.forget_thumbnails(location, path.as_str());
        self.folder_changed(location, parent.as_str());
        Ok(outcome)
    }

    /// A free conflict name beside `path` (SPEC §6.7). The side is this
    /// device's name: the edit was made here.
    pub(crate) async fn conflict_path(&self, store: &dyn Store, path: &RelPath) -> Result<RelPath> {
        let side = self
            .inner
            .db
            .setting(&keys::DEVICE_NAME)
            .store_err()?
            .unwrap_or_else(|| "this device".to_owned());
        let parent = path.parent().unwrap_or_default();
        let name = conflict_name(path.name(), &side, Timestamp::from_millis(self.now()));
        let mut candidate = parent.join(&name)?;
        let mut n = 2;
        while store.try_stat(&candidate).await?.is_some() {
            candidate = parent.join(numbered_name(&name, false, n))?;
            n += 1;
        }
        Ok(candidate)
    }

    fn copy_dir(&self, id: &str) -> OpsResult<PathBuf> {
        // An ID is a hex digest; anything else is not ours and could be a
        // path.
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(OpsError::new(ErrorKind::NotFound, "no such working copy"));
        }
        let kept = self.copy_roots().map(|root| root.join(id));
        let [lasting, scratch] = kept;
        Ok(if !lasting.exists() && scratch.exists() {
            scratch
        } else {
            lasting
        })
    }

    /// Where working copies are: those that last, and a vault's.
    fn copy_roots(&self) -> [&Path; 2] {
        let config = &self.inner.config;
        [&config.work_dir, &config.scratch_dir]
    }

    /// Where the working copy of a file in this location goes. A vault's is
    /// decrypted, and must not outlive more than it has to.
    fn dir_for(&self, location: LocationId, id: &str) -> PathBuf {
        let [lasting, scratch] = self.copy_roots();
        if self.inner.stores.keeps_names_private(location) {
            scratch.join(id)
        } else {
            lasting.join(id)
        }
    }

    /// Moves the working copies an older version left where the system may
    /// clear them. Each goes whole, in one step, so an app that ends in the
    /// middle has every one in the old place or the new; those a person
    /// changed go first. One that cannot be moved stays, and is used there.
    pub(crate) fn move_working_copies(&self) {
        let [lasting, scratch] = self.copy_roots();
        let Ok(dirs) = std::fs::read_dir(scratch) else {
            return;
        };
        let edited = |dir: &Path| {
            let sidecar = read_sidecar_blocking(dir)?;
            let local = std::fs::metadata(dir.join(&sidecar.name)).ok();
            Some((is_edited(&sidecar, local.as_ref()), sidecar))
        };
        let mut found: Vec<(bool, PathBuf)> = dirs
            .flatten()
            .filter_map(|dir| {
                let (edited, sidecar) = edited(&dir.path())?;
                let location = LocationId(sidecar.location);
                (!self.inner.stores.keeps_names_private(location)).then(|| (edited, dir.path()))
            })
            .collect();
        if found.is_empty() || std::fs::create_dir_all(lasting).is_err() {
            return;
        }
        found.sort_by_key(|(edited, _)| !edited);
        for (is_edited, from) in found {
            let Some(name) = from.file_name() else {
                continue;
            };
            let to = lasting.join(name);
            if to.exists() {
                // One of the same file is there already. What a person
                // changed is never removed for it.
                let theirs = edited(&to).is_some_and(|(edited, _)| edited);
                if !is_edited {
                    let _ = std::fs::remove_dir_all(&from);
                    continue;
                }
                if theirs || std::fs::remove_dir_all(&to).is_err() {
                    continue;
                }
            }
            let _ = std::fs::rename(&from, &to);
        }
    }

    async fn read_copy(&self, dir: &Path) -> Option<WorkingCopy> {
        let text = tokio::fs::read(dir.join(SIDECAR)).await.ok()?;
        let sidecar: Sidecar = serde_json::from_slice(&text).ok()?;
        let local = dir.join(&sidecar.name);
        let metadata = tokio::fs::metadata(&local).await.ok()?;
        Some(WorkingCopy {
            id: dir.file_name()?.to_str()?.to_owned(),
            location: LocationId(sidecar.location),
            path: sidecar.path.clone(),
            edited: is_edited(&sidecar, Some(&metadata)),
            local_path: local,
            in_place: false,
            opened: FileStamp {
                size: sidecar.size,
                modified: sidecar.modified,
                version: sidecar.version,
            },
            opened_at: sidecar.opened_at,
        })
    }

    async fn write_sidecar(
        &self,
        dir: &Path,
        location: LocationId,
        path: &RelPath,
        stamp: &FileStamp,
        local: &Path,
    ) -> Result<WorkingCopy> {
        let metadata = tokio::fs::metadata(local).await.map_err(Error::from_io)?;
        let sidecar = Sidecar {
            location: location.0,
            path: path.as_str().to_owned(),
            name: path.name().to_owned(),
            size: stamp.size,
            modified: stamp.modified,
            version: stamp.version.clone(),
            opened_at: self.now(),
            local_size: metadata.len(),
            local_modified: modified_millis(&metadata),
        };
        let text =
            serde_json::to_vec(&sidecar).map_err(|error| Error::internal(error.to_string()))?;
        tokio::fs::write(dir.join(SIDECAR), text)
            .await
            .map_err(Error::from_io)?;
        Ok(WorkingCopy {
            id: copy_id(location, path),
            location,
            path: sidecar.path,
            local_path: local.to_owned(),
            in_place: false,
            opened: stamp.clone(),
            opened_at: sidecar.opened_at,
            edited: false,
        })
    }
}

/// The same file always has the same working copy: the ID is a digest of
/// where it lives.
fn copy_id(location: LocationId, path: &RelPath) -> String {
    let mut hasher = Sha256::new();
    hasher.update(location.0.to_le_bytes());
    hasher.update(path.as_str().as_bytes());
    hex(&hasher.finalize()[..12])
}

fn modified_millis(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

fn is_edited(sidecar: &Sidecar, metadata: Option<&std::fs::Metadata>) -> bool {
    metadata.is_some_and(|metadata| {
        metadata.len() != sidecar.local_size || modified_millis(metadata) != sidecar.local_modified
    })
}

fn read_sidecar_blocking(dir: &Path) -> Option<Sidecar> {
    serde_json::from_slice(&std::fs::read(dir.join(SIDECAR)).ok()?).ok()
}

/// A local file as the body of a write, in 1 MB pieces. It can be opened
/// again, so a failed upload may be retried.
pub(crate) fn file_body(path: &Path, size: u64) -> Body {
    let path = path.to_owned();
    Body::restartable(move || file_stream(path.clone())).with_size(size)
}

pub(crate) fn file_stream(path: PathBuf) -> ByteStream {
    enum State {
        Unopened(PathBuf),
        Open(tokio::fs::File),
    }
    Box::pin(stream::try_unfold(
        State::Unopened(path),
        |state| async move {
            let mut file = match state {
                State::Unopened(path) => {
                    tokio::fs::File::open(&path).await.map_err(Error::from_io)?
                }
                State::Open(file) => file,
            };
            let mut piece = Vec::with_capacity(CHUNK.min(256 * 1024));
            let mut limited = (&mut file).take(CHUNK as u64);
            let read = limited
                .read_to_end(&mut piece)
                .await
                .map_err(Error::from_io)?;
            if read == 0 {
                return Ok(None);
            }
            Ok(Some((Bytes::from(piece), State::Open(file))))
        },
    ))
}
