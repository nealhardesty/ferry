//! Opening files for the viewers and the editor, and saving edits back
//! (SPEC §9.3; ARCHITECTURE §9.2, "Browse": read to a file), small files
//! as bytes, new files, and looking inside archives. All of it is
//! `ferry-ops`; this file is the boundary's form of it.
//!
//! A working copy of a file inside a vault is a decrypted file on the
//! device for as long as it is open. When the vault locks, every working
//! copy and every unpacked archive entry that came out of it is deleted
//! (SPEC §10.5): save before locking.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use ferry_db::LocationId;
use ferry_ops::{CancelToken, FileStamp, ItemRef};
use serde::Serialize;

use crate::core::{Core, Shared};
use crate::error::FerryError;
use crate::job::{Job, job_handle};
use crate::ops::{BrowseItem, BrowseSort, ItemPlace};
use crate::runtime;

/// What this module keeps between calls.
#[derive(Debug, Default)]
pub(crate) struct Working {
    /// `ferry-ops`' number for an open in progress, to the handle's.
    tasks: Mutex<HashMap<u64, u64>>,
    /// Archive entries unpacked out of a location, to delete with it.
    unpacked: Mutex<Vec<(i64, PathBuf)>>,
}

impl Working {
    fn set_job(&self, task: u64, job: Option<u64>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        match job {
            Some(job) => tasks.insert(task, job),
            None => tasks.remove(&task),
        };
    }

    /// The handle's number for one of `ferry-ops`' opens.
    pub(crate) fn job_of(&self, task: u64) -> Option<u64> {
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&task)
            .copied()
    }
}

/// What a file was when it was read: the version a save is checked
/// against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FileVersion {
    /// Bytes.
    pub size: Option<u64>,
    /// Modified, in Unix milliseconds.
    pub modified_ms: Option<i64>,
    /// The store's version tag.
    pub version: Option<String>,
    /// [`crate::LocationRecord::place_number`] of its location when it was
    /// read. With another number a save answers `changed`, however alike
    /// the two files look. Keep it with the rest; `None` is not checked.
    #[uniffi(default = None)]
    pub place: Option<i64>,
}

impl From<FileStamp> for FileVersion {
    fn from(stamp: FileStamp) -> Self {
        Self {
            size: stamp.size,
            modified_ms: stamp.modified,
            version: stamp.version,
            place: stamp.place,
        }
    }
}

impl From<FileVersion> for FileStamp {
    fn from(version: FileVersion) -> Self {
        Self {
            size: version.size,
            modified: version.modified_ms,
            version: version.version,
            place: version.place,
        }
    }
}

/// A file a viewer or the editor can open by path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct WorkingCopy {
    /// Names the copy in later calls. The same file always gets the same
    /// one.
    pub id: String,
    /// Where the file lives.
    pub location_id: i64,
    /// Its path there.
    pub path: String,
    /// The file to open, as an absolute path.
    pub local_path: String,
    /// The file was opened where it is: a device file. Nothing was copied
    /// and there is nothing to save or discard.
    pub in_place: bool,
    /// What the file was when it was fetched.
    pub opened: FileVersion,
    /// When it was fetched, in Unix milliseconds.
    pub opened_ms: i64,
    /// The local file was changed since and has not been saved.
    pub edited: bool,
}

impl From<ferry_ops::WorkingCopy> for WorkingCopy {
    fn from(copy: ferry_ops::WorkingCopy) -> Self {
        Self {
            id: copy.id,
            location_id: copy.location.0,
            path: copy.path,
            local_path: copy.local_path.to_string_lossy().into_owned(),
            in_place: copy.in_place,
            opened: copy.opened.into(),
            opened_ms: copy.opened_at,
            edited: copy.edited,
        }
    }
}

/// What to do when the file changed at its source since it was opened
/// (SPEC §9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SaveMode {
    /// Do not save: answer `changed`, and let the user choose.
    IfUnchanged,
    /// Save beside it, as a conflict copy.
    ConflictCopy,
    /// Save over it.
    Overwrite,
}

impl From<SaveMode> for ferry_ops::SaveMode {
    fn from(mode: SaveMode) -> Self {
        match mode {
            SaveMode::IfUnchanged => Self::IfUnchanged,
            SaveMode::ConflictCopy => Self::ConflictCopy,
            SaveMode::Overwrite => Self::Overwrite,
        }
    }
}

/// How a save ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SaveResult {
    /// The file is saved: over the original, or as a copy.
    pub saved: bool,
    /// It was saved as a conflict copy, beside the original.
    pub as_copy: bool,
    /// The file changed at its source and nothing was written. Ask, then
    /// save again with `ConflictCopy` or `Overwrite`.
    pub changed: bool,
    /// The file as it is now: what was saved, or, when `changed`, what is
    /// at the source (`None` if it was deleted there).
    pub item: Option<BrowseItem>,
    /// The version to check the next save against, when `saved`.
    pub version: Option<FileVersion>,
}

impl SaveResult {
    /// `place`: the location's number from before the save began, so that
    /// one led elsewhere meanwhile is asked about at the next.
    pub(crate) fn of(outcome: ferry_ops::SaveOutcome, place: i64) -> Self {
        use ferry_ops::SaveOutcome;
        let version = |item: &ferry_ops::Item| FileVersion {
            size: item.size,
            modified_ms: item.modified,
            version: item.version.clone(),
            place: Some(place),
        };
        match outcome {
            SaveOutcome::Saved(item) => Self {
                saved: true,
                as_copy: false,
                changed: false,
                version: Some(version(&item)),
                item: Some(item.into()),
            },
            SaveOutcome::SavedAsCopy(item) => Self {
                saved: true,
                as_copy: true,
                changed: false,
                version: Some(version(&item)),
                item: Some(item.into()),
            },
            SaveOutcome::Changed { current } => Self {
                saved: false,
                as_copy: false,
                changed: true,
                version: None,
                item: current.map(Into::into),
            },
        }
    }
}

/// A small file read whole.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SmallFile {
    /// The file.
    pub item: BrowseItem,
    /// Its content.
    pub bytes: Vec<u8>,
    /// Pass back to [`Core::save_small`].
    pub version: FileVersion,
}

/// One folder inside an archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ArchivePage {
    /// The archive.
    pub archive: ItemPlace,
    /// The folder inside it. Empty for its root.
    pub path: String,
    /// What is in that folder. Each row's `path` is its path inside the
    /// archive.
    pub items: Vec<BrowseItem>,
    /// How many entries were left out as unsafe: a name that climbs out
    /// of the archive, a link, an encrypted entry.
    pub refused: u32,
}

job_handle!(
    /// A file being fetched for a viewer: cancel it, or wait for the
    /// working copy. Progress arrives as [`crate::Event::OpenProgress`]
    /// with this handle's `id()`.
    OpenFileJob => WorkingCopy
);

impl Shared {
    /// Deletes every decrypted file that came out of a location: its
    /// working copies and its unpacked archive entries. For a vault that
    /// has locked (SPEC §10.5).
    pub(crate) fn wipe_working_files_of(&self, location_id: i64) {
        let unpacked: Vec<PathBuf> = {
            let mut all = self
                .working
                .unpacked
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let (gone, kept) = std::mem::take(&mut *all)
                .into_iter()
                .partition(|(location, _)| *location == location_id);
            *all = kept;
            gone.into_iter().map(|(_, path)| path).collect()
        };
        let ops = self.ops.clone();
        let wipe = async move {
            for path in unpacked {
                let _ = tokio::fs::remove_file(&path).await;
            }
            for copy in ops.working_copies().await {
                if copy.location.0 == location_id {
                    let _ = ops.discard_working_copy(&copy.id).await;
                }
            }
        };
        if let Ok(runtime) = runtime::handle() {
            self.tasks.spawn_on(wipe, runtime.handle());
        }
    }
}

#[uniffi::export]
impl Core {
    /// Fetches a file to where a viewer or the editor can open it by path
    /// (SPEC §9.3). A device file is not copied: the job ends at once with
    /// the file's own path. A file fetched before and unchanged since is
    /// not fetched again, and a working copy with unsaved edits is handed
    /// back as it is.
    ///
    /// # Errors
    ///
    /// `Internal`, code `core.stopped`. The fetch's own errors come from
    /// the handle's `wait()`.
    pub fn open_file(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Arc<OpenFileJob>, FerryError> {
        self.shared.ensure_running()?;
        let core = Arc::clone(&self.shared);
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move {
                let task = core.ops.open_file(LocationId(location_id), &path);
                let number = task.id();
                core.working.set_job(number, Some(job.id()));
                let canceller = task.canceller();
                let result = tokio::select! {
                    biased;
                    () = job.token().cancelled() => {
                        canceller.cancel();
                        Err(FerryError::cancelled())
                    }
                    result = task.finish() => result.map(Into::into).map_err(Into::into),
                };
                core.working.set_job(number, None);
                result
            },
        )?;
        Ok(OpenFileJob::new(job))
    }

    /// Saves a working copy back to where it came from. The new file
    /// appears only when complete, and the old one is not gone before it
    /// does. A file that changed at its source is not an error: the
    /// result says `changed`.
    ///
    /// # Errors
    ///
    /// `NotFound` when there is no such working copy; the store's own.
    pub async fn save_working_copy(
        &self,
        id: String,
        mode: SaveMode,
    ) -> Result<SaveResult, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let location = shared.ops.working_copy(&id).await?.location;
            let place = shared.db.location(location)?.place_number;
            let saved = shared.ops.save_working_copy(&id, mode.into()).await?;
            Ok(SaveResult::of(saved, place))
        })
        .await
    }

    /// Every working copy there is, the edited ones included.
    pub async fn working_copies(&self) -> Vec<WorkingCopy> {
        let ops = self.shared.ops.clone();
        runtime::run(async move {
            Ok(ops
                .working_copies()
                .await
                .into_iter()
                .map(Into::into)
                .collect())
        })
        .await
        .unwrap_or_default()
    }

    /// One working copy, as it is now: `edited` says whether the local
    /// file has changed since it was fetched.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn working_copy(&self, id: String) -> Result<WorkingCopy, FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.working_copy(&id).await?.into()) }).await
    }

    /// Deletes a working copy, unsaved edits included.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn discard_working_copy(&self, id: String) -> Result<(), FerryError> {
        let ops = self.shared.ops.clone();
        runtime::run(async move { Ok(ops.discard_working_copy(&id).await?) }).await
    }

    /// Reads a file of at most 1 MB whole, with the version to save it
    /// against: for the editor and for previews.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `store.unsupported.too_large`, for a larger
    /// file: open it with [`Core::open_file`].
    pub async fn read_small(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<SmallFile, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let file = shared
                .ops
                .read_small(LocationId(location_id), &path)
                .await?;
            Ok(SmallFile {
                item: file.item.into(),
                bytes: file.bytes,
                version: file.stamp.into(),
            })
        })
        .await
    }

    /// Saves a small file from bytes, checked against the version
    /// [`Core::read_small`] gave, as a working copy's save is.
    ///
    /// # Errors
    ///
    /// `Unsupported` for more than 1 MB; the store's own.
    pub async fn save_small(
        &self,
        location_id: i64,
        path: String,
        bytes: Vec<u8>,
        opened: FileVersion,
        mode: SaveMode,
    ) -> Result<SaveResult, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.refuse_ferry_own(location_id, &path)?;
            let location = LocationId(location_id);
            let place = shared.db.location(location)?.place_number;
            let saved = shared
                .ops
                .write_small(location, &path, bytes, &opened.into(), mode.into())
                .await?;
            Ok(SaveResult::of(saved, place))
        })
        .await
    }

    /// Makes a file with the given contents, at most 1 MB: a new text,
    /// Markdown or HTML file (SPEC §17.1).
    ///
    /// # Errors
    ///
    /// `Conflict`, code `store.conflict.already_exists`, when the name is
    /// taken.
    pub async fn new_file(
        &self,
        location_id: i64,
        folder: String,
        name: String,
        contents: Vec<u8>,
    ) -> Result<BrowseItem, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.refuse_ferry_own_in(location_id, &folder, &name)?;
            Ok(shared
                .ops
                .new_file(LocationId(location_id), &folder, &name, contents)
                .await?
                .into())
        })
        .await
    }

    /// Whether a location can be written to at all, so that the app can
    /// hide what cannot work.
    ///
    /// # Errors
    ///
    /// When the store cannot be opened; `Locked` for a locked vault.
    pub async fn is_writable(&self, location_id: i64) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { Ok(shared.ops.is_writable(LocationId(location_id)).await?) })
            .await
    }

    /// One folder inside a zip, without extracting anything: only the
    /// archive's index is fetched (SPEC §9.1). `sort`: `None` is by name,
    /// folders first.
    ///
    /// # Errors
    ///
    /// `Corrupt` when the file is not a zip; `NotFound` when the folder
    /// is not in it.
    pub async fn list_archive(
        &self,
        archive: ItemPlace,
        inner_path: String,
        sort: Option<BrowseSort>,
    ) -> Result<ArchivePage, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let sort = sort.map_or_else(ferry_ops::SortSpec::default, Into::into);
            let listing = shared
                .ops
                .list_archive(&ItemRef::from(archive), &inner_path, sort)
                .await?;
            Ok(ArchivePage {
                archive: listing.archive.into(),
                path: listing.path,
                items: listing.items.into_iter().map(Into::into).collect(),
                refused: listing.refused,
            })
        })
        .await
    }

    /// Unpacks one file of an archive to app storage, so that a viewer
    /// can open it by path, and returns that path. It is removed after
    /// seven days, or when the vault it came out of locks.
    ///
    /// # Errors
    ///
    /// `NotFound` when the entry is not in the archive; `Unsupported`
    /// for one that is refused.
    pub async fn open_archive_entry(
        &self,
        archive: ItemPlace,
        entry: String,
    ) -> Result<String, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let location_id = archive.location_id;
            let token = CancelToken::new();
            let place = ItemRef::from(archive);
            let path = tokio::select! {
                () = shared.root.cancelled() => return Err(FerryError::cancelled()),
                path = shared.ops.open_archive_entry(&place, &entry, &token) => path?,
            };
            if shared.is_inside_vault(location_id)? {
                shared
                    .working
                    .unpacked
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((location_id, path.clone()));
            }
            Ok(path.to_string_lossy().into_owned())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
