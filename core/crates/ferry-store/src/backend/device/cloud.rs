//! A device folder that a cloud service keeps: iCloud Drive (SPEC §8.2,
//! ARCHITECTURE §7.2).
//!
//! To the file system such a folder is a folder, and [`DeviceStore`] does
//! the work. Four things are different, and each needs the platform: the
//! app supplies them as a [`CloudFiles`], and [`CloudStore`] is the device
//! store with those four things put right.
//!
//! 1. **Every read and write is coordinated.** Another process (the
//!    service's own) reads and writes the same files. Each operation here
//!    opens a coordinated access first ([`CloudFiles::begin`]) and holds
//!    it until the operation, or the stream it returned, is done.
//! 2. **A file may be in the cloud and not on the device.** The service
//!    leaves a stand-in in its place: a file with all its metadata and no
//!    content, or, on older systems, a small file called `.<name>.icloud`.
//!    Here such a file is **always listed as itself**: its own name, its
//!    true size and its modified time, as the platform reports them. It is
//!    never listed as a stand-in, never as an empty file, and never left
//!    out. A stand-in the platform cannot account for fails the listing,
//!    retryably. That is promise P1 of SPEC §7: a sync that saw the file
//!    missing would delete the other side's copy, and one that saw it
//!    empty would replace the other side's copy with nothing.
//!    Reading one brings it down first: [`CloudFiles::begin`] for
//!    [`CloudIntent::Read`] returns when the bytes are on the device.
//!    A file that has not changed is never read by a sync, so a sync over
//!    a folder of files that are not downloaded downloads nothing.
//! 3. **The service changes the folder by itself.** The platform watches
//!    and tells the core, which drops what it had listed. That is above
//!    this crate (`ferry-ffi`, `Core::cloud_changed`); a listing here is
//!    always read afresh.
//! 4. **The service keeps conflicting versions out of sight.** Two devices
//!    wrote the same file; the service chose one and holds the other as an
//!    unresolved version that no listing shows. A listing here brings each
//!    of them out as a file beside the original, named as Ferry names a
//!    conflict copy (SPEC §6.7), and marks it resolved
//!    ([`CloudFiles::keep_version`]). Nothing is discarded: the user sees
//!    both and a sync carries both.
//!
//! Nothing here is derived from another application: the behaviour of the
//! service is as its platform's public documentation describes it, and
//! what could not be tried against the real service is marked `V-24` in
//! SPEC §8.2.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::{StreamExt, stream};

use super::DeviceStore;
use crate::ability::Abilities;
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, EntryKind, Timestamp};
use crate::error::{Error, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Precondition, ProbeReport, Store, Usage, WriteOptions,
};
use crate::walk::walk_by_listing;

/// What a coordinated access is for. The platform chooses its options by
/// it (on Apple's systems: reading, writing for merging or replacing,
/// deleting, moving).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloudIntent {
    /// The content will be read. The access is granted when the content
    /// is on the device: the platform downloads it first.
    Read,
    /// The item will be created, replaced or changed in place.
    Write,
    /// The item will be deleted.
    Delete,
    /// The item will be moved to the second path.
    Move,
}

/// Whether a file's content is on the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CloudContent {
    /// It is here, and can be read without the network.
    #[default]
    Here,
    /// It is in the cloud only. Reading it downloads it.
    NotDownloaded,
    /// It is on its way down.
    Downloading,
}

/// A version of a file the service kept when two devices wrote it and it
/// chose the other one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudVersion {
    /// Names the version to [`CloudFiles::keep_version`]. Opaque here.
    pub id: String,
    /// When that version was written.
    pub modified: Option<Timestamp>,
    /// The device that wrote it, as the service names it.
    pub device: Option<String>,
}

/// What the platform knows of one item in a cloud folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudItem {
    /// Its real name: never a stand-in's.
    pub name: String,
    /// It is a folder.
    pub is_folder: bool,
    /// The size of its content, wherever the content is.
    pub size: Option<u64>,
    /// When its content was last modified.
    pub modified: Option<Timestamp>,
    /// Whether the content is on this device.
    pub content: CloudContent,
    /// The service has this version of it: nothing is waiting to go up.
    pub uploaded: bool,
    /// It is on its way up.
    pub uploading: bool,
    /// How far a download or an upload has got, 0 to 100.
    pub percent: Option<u8>,
    /// Versions the service is holding back as conflicts.
    pub conflicts: Vec<CloudVersion>,
    /// Why the service cannot move it, in the platform's words: for a
    /// details disclosure, never parsed.
    pub error: Option<String>,
}

/// What the platform does for a cloud folder. Paths are absolute.
///
/// Implemented by the app over the system's file coordinator, metadata
/// query and file versions; by [`crate::testing::cloud::FakeCloud`] for
/// tests.
#[async_trait]
pub trait CloudFiles: fmt::Debug + Send + Sync + 'static {
    /// What is in a folder, by real name, whether its content is on the
    /// device or not. An item the service has not finished learning about
    /// may be missing: the store then fails the listing, it does not
    /// guess.
    ///
    /// # Errors
    ///
    /// `Unreachable` when the service cannot say now; `Permission`.
    async fn items(&self, folder: &Path) -> Result<Vec<CloudItem>>;

    /// One item, by its real path. `None` when the service knows of
    /// nothing there.
    ///
    /// # Errors
    ///
    /// As [`items`](Self::items).
    async fn item(&self, path: &Path) -> Result<Option<CloudItem>>;

    /// Opens coordinated access to `path` (and, for a move, to where it is
    /// going), held until the guard is dropped. For [`CloudIntent::Read`]
    /// it returns once the content is on the device.
    ///
    /// # Errors
    ///
    /// `Unreachable` when a download cannot be done now (no network, the
    /// account signed out); `Permission`; `Cancelled`.
    async fn begin(
        &self,
        intent: CloudIntent,
        path: &Path,
        other: Option<&Path>,
    ) -> Result<Box<dyn Send + Sync>>;

    /// Asks for an item's content to be brought down, and returns without
    /// waiting for it.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unreachable`.
    async fn start_download(&self, path: &Path) -> Result<()>;

    /// Removes the device's copy of an item's content, leaving it in the
    /// cloud.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when it has not been uploaded.
    async fn evict(&self, path: &Path) -> Result<()>;

    /// Writes a held-back version of `path` out as the new file `save_as`
    /// in the same folder, and marks that version resolved, so that it is
    /// not reported again. `save_as` does not exist.
    ///
    /// # Errors
    ///
    /// `NotFound` when the version has gone; `Unreachable` when its
    /// content cannot be had now.
    async fn keep_version(&self, path: &Path, version: &str, save_as: &Path) -> Result<()>;
}

/// Names the file a held-back version is brought out as: the original
/// name, the device that wrote the version, when, and a number to try
/// next when the name is taken (0 first). The engine's namer for conflict
/// copies, handed down by whoever builds the store.
pub type ConflictNamer =
    Arc<dyn Fn(&str, Option<&str>, Option<Timestamp>, u32) -> String + Send + Sync>;

/// The name a stand-in file has for the file `name`: `.<name>.icloud`.
#[must_use]
pub fn stand_in_name(name: &str) -> String {
    format!(".{name}.icloud")
}

/// The real name a stand-in file's name is for. `None` for any other name.
#[must_use]
pub fn stand_in_for(name: &str) -> Option<&str> {
    name.strip_prefix('.')?
        .strip_suffix(".icloud")
        .filter(|real| !real.is_empty())
}

/// A device folder kept by a cloud service. See the
/// [module documentation](self).
#[derive(Clone)]
pub struct CloudStore {
    device: DeviceStore,
    cloud: Arc<dyn CloudFiles>,
    namer: ConflictNamer,
}

impl fmt::Debug for CloudStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudStore")
            .field("device", &self.device)
            .field("cloud", &self.cloud)
            .finish_non_exhaustive()
    }
}

impl CloudStore {
    /// `device` with `cloud` doing what the platform must. Held-back
    /// versions are named `<name> (conflict N)` until
    /// [`with_namer`](Self::with_namer) says otherwise.
    #[must_use]
    pub fn new(device: DeviceStore, cloud: Arc<dyn CloudFiles>) -> Self {
        Self {
            device,
            cloud,
            namer: Arc::new(|name, _device, _modified, ordinal| {
                let (stem, extension) = match name.rfind('.') {
                    Some(dot) if dot > 0 => name.split_at(dot),
                    _ => (name, ""),
                };
                format!("{stem} (conflict {}){extension}", ordinal + 1)
            }),
        }
    }

    /// The same store naming held-back versions with `namer`.
    #[must_use]
    pub fn with_namer(mut self, namer: ConflictNamer) -> Self {
        self.namer = namer;
        self
    }

    /// The device store underneath: the same folder with none of the
    /// above.
    #[must_use]
    pub fn device(&self) -> &DeviceStore {
        &self.device
    }

    fn abs(&self, path: &RelPath) -> PathBuf {
        if path.is_root() {
            self.device.root().to_owned()
        } else {
            self.device.root().join(path.as_str())
        }
    }

    /// Where the stand-in of `path` would be.
    fn stand_in(path: &RelPath) -> Option<RelPath> {
        let parent = path.parent()?;
        parent.join(stand_in_name(path.name())).ok()
    }

    /// Whether a stand-in file is in the place of `path`.
    async fn has_stand_in(&self, path: &RelPath) -> Result<bool> {
        let Some(stand_in) = Self::stand_in(path) else {
            return Ok(false);
        };
        match self.device.stat(&stand_in).await {
            Ok(entry) => Ok(entry.is_file()),
            Err(error) if error.is_not_found() => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// The entry of something that is in the cloud only, as the platform
    /// describes it.
    fn entry_of(path: RelPath, item: &CloudItem) -> Entry {
        if item.is_folder {
            Entry::folder(path).with_modified(item.modified)
        } else {
            Entry::new(path, EntryKind::File)
                .with_size(item.size)
                .with_modified(item.modified)
        }
    }

    /// The failure for a stand-in the platform did not account for. It is
    /// not "not found", which a sync would act on, and it is worth trying
    /// again: the service usually knows a moment later.
    fn unaccounted(path: &RelPath) -> Error {
        Error::unreachable(
            "this file is in iCloud and not on the device, and iCloud has not yet said what it is",
        )
        .with_retryable(true)
        .with_path(path)
    }

    fn taken(path: &RelPath) -> Error {
        Error::conflict("a file that is in iCloud and not on the device has that name")
            .with_reason(Reason::AlreadyExists)
            .with_path(path)
    }

    /// Brings out the versions the service is holding back of one file,
    /// each as a file beside it. What cannot be brought out now stays
    /// held, and is tried at the next listing: nothing is lost by waiting.
    async fn keep_conflicts(
        &self,
        dir: &RelPath,
        item: &CloudItem,
        names: &mut HashSet<String>,
        out: &mut Vec<Entry>,
    ) {
        let Ok(original) = dir.join(&item.name) else {
            return;
        };
        for version in &item.conflicts {
            // The first name nothing has. A version is reported until it
            // is marked resolved, which `keep_version` does in the same
            // step as writing it out, so none is brought out twice.
            let name = (0..100_u32)
                .map(|ordinal| {
                    (self.namer)(
                        &item.name,
                        version.device.as_deref(),
                        version.modified,
                        ordinal,
                    )
                })
                .find(|name| !names.contains(name));
            let Some(name) = name else { continue };
            let Ok(target) = dir.join(&name) else {
                continue;
            };
            let kept = self
                .cloud
                .keep_version(&self.abs(&original), &version.id, &self.abs(&target))
                .await;
            if kept.is_err() {
                continue;
            }
            if let Ok(entry) = self.device.stat(&target).await {
                names.insert(name);
                out.push(entry);
            }
        }
    }
}

/// A stream that keeps `guard` until it is dropped.
fn holding<T: Send + 'static>(
    inner: std::pin::Pin<Box<dyn futures_util::Stream<Item = T> + Send>>,
    guard: Box<dyn Send + Sync>,
) -> std::pin::Pin<Box<dyn futures_util::Stream<Item = T> + Send>> {
    Box::pin(stream::unfold(
        (inner, guard),
        |(mut inner, guard)| async move { inner.next().await.map(|item| (item, (inner, guard))) },
    ))
}

#[async_trait]
impl Store for CloudStore {
    fn abilities(&self) -> Abilities {
        self.device.abilities()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let at = self.abs(dir);
        let guard = self.cloud.begin(CloudIntent::Read, &at, None).await?;
        let mut listed = self.device.list(dir).await?;
        let mut real: Vec<Entry> = Vec::new();
        let mut stand_ins: Vec<String> = Vec::new();
        while let Some(entry) = listed.next().await {
            let entry = entry?;
            match stand_in_for(entry.name()) {
                Some(name) if entry.is_file() => stand_ins.push(name.to_owned()),
                _ => real.push(entry),
            }
        }
        drop(listed);
        let mut names: HashSet<String> = real.iter().map(|e| e.name().to_owned()).collect();
        // A stand-in beside the file it stands for is a leftover: the
        // file is here.
        stand_ins.retain(|name| !names.contains(name));

        let known = self.cloud.items(&at).await;
        let known: HashMap<String, CloudItem> = match known {
            Ok(items) => items
                .into_iter()
                .map(|item| (item.name.clone(), item))
                .collect(),
            // Without the platform's word a stand-in cannot be described,
            // and is not left out: the listing fails as the platform did.
            Err(error) if !stand_ins.is_empty() => return Err(error.or_path(dir)),
            // Everything is here. Held-back versions wait for next time.
            Err(_) => HashMap::new(),
        };
        let mut out = real;
        for name in stand_ins {
            let path = dir.join(&name)?;
            let Some(item) = known.get(&name) else {
                return Err(Self::unaccounted(&path));
            };
            names.insert(name);
            out.push(Self::entry_of(path, item));
        }
        for item in known.values() {
            if !item.conflicts.is_empty() && !item.is_folder && names.contains(&item.name) {
                self.keep_conflicts(dir, item, &mut names, &mut out).await;
            }
        }
        drop(guard);
        Ok(Box::pin(stream::iter(out.into_iter().map(Ok))))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let missing = match self.device.stat(path).await {
            Err(error) if error.is_not_found() => error,
            other => return other,
        };
        // Nothing has that name. If a stand-in has, the file exists and
        // is in the cloud: it is described, never reported missing.
        if !self.has_stand_in(path).await? {
            return Err(missing);
        }
        match self.cloud.item(&self.abs(path)).await? {
            Some(item) => Ok(Self::entry_of(path.clone(), &item)),
            None => Err(Self::unaccounted(path)),
        }
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        // Granted when the content is on the device.
        let guard = self
            .cloud
            .begin(CloudIntent::Read, &self.abs(path), None)
            .await?;
        match self.device.read(path, range).await {
            Ok(bytes) => Ok(holding(bytes, guard)),
            Err(error) if error.is_not_found() && self.has_stand_in(path).await? => {
                Err(Error::unreachable(
                    "the file is in iCloud and has not been downloaded to the device",
                )
                .with_retryable(true)
                .with_path(path))
            }
            Err(error) => Err(error),
        }
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        let _guard = self
            .cloud
            .begin(CloudIntent::Write, &self.abs(path), None)
            .await?;
        // To the file system a file that is not downloaded is not there.
        // It is there: "only if nothing is" must refuse, and "only if it
        // is still this version" cannot be answered without its content.
        let replaced = self.has_stand_in(path).await?;
        if replaced && options.precondition != Precondition::None {
            return Err(match options.precondition {
                Precondition::Absent => Self::taken(path),
                _ => Error::conflict("the file changed: it is in iCloud and not on the device")
                    .with_reason(Reason::VersionMismatch)
                    .with_path(path),
            });
        }
        let written = self.device.write(path, body, options).await?;
        if replaced && let Some(stand_in) = Self::stand_in(path) {
            // The new file is the file now. Its stand-in would bring the
            // old one back beside it.
            match self.device.delete(&stand_in).await {
                Ok(()) => {}
                Err(error) if error.is_not_found() => {}
                Err(error) => return Err(error),
            }
        }
        Ok(written)
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        let _guard = self
            .cloud
            .begin(CloudIntent::Write, &self.abs(path), None)
            .await?;
        if self.has_stand_in(path).await? {
            return Err(Self::taken(path));
        }
        self.device.create_dir(path).await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        let _guard = self
            .cloud
            .begin(CloudIntent::Delete, &self.abs(path), None)
            .await?;
        match self.device.delete(path).await {
            Err(error) if error.is_not_found() => {
                // Deleting a file that is not downloaded deletes it from
                // the cloud: its stand-in is the file.
                match Self::stand_in(path) {
                    Some(stand_in) if self.has_stand_in(path).await? => {
                        self.device.delete(&stand_in).await
                    }
                    _ => Err(error),
                }
            }
            other => other,
        }
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let _guard = self
            .cloud
            .begin(CloudIntent::Move, &self.abs(from), Some(&self.abs(to)))
            .await?;
        if from != to && self.has_stand_in(to).await? {
            return Err(Self::taken(to));
        }
        let missing = match self.device.rename(from, to).await {
            Err(error) if error.is_not_found() => error,
            other => return other,
        };
        if !self.has_stand_in(from).await? {
            return Err(missing);
        }
        // A file that is not downloaded moves without coming down: its
        // stand-in is renamed, and it is the same file under a new name.
        let (Some(old), Some(new)) = (Self::stand_in(from), Self::stand_in(to)) else {
            return Err(missing);
        };
        match self.device.stat(to).await {
            Ok(_) => return Err(Self::taken(to)),
            Err(error) if error.is_not_found() => {}
            Err(error) => return Err(error),
        }
        let item = self.cloud.item(&self.abs(from)).await?;
        self.device.rename(&old, &new).await?;
        match item {
            Some(item) => Ok(Self::entry_of(to.clone(), &item)),
            None => Ok(Entry::new(to.clone(), EntryKind::File)),
        }
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let _reading = self
            .cloud
            .begin(CloudIntent::Read, &self.abs(from), None)
            .await?;
        let _writing = self
            .cloud
            .begin(CloudIntent::Write, &self.abs(to), None)
            .await?;
        if self.has_stand_in(to).await? {
            return Err(Self::taken(to));
        }
        self.device.copy(from, to).await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let _guard = self
            .cloud
            .begin(CloudIntent::Write, &self.abs(path), None)
            .await?;
        self.device.set_modified(path, time).await
    }

    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.device.changes(cursor).await
    }

    async fn usage(&self) -> Result<Usage> {
        self.device.usage().await
    }

    async fn probe(&self) -> Result<ProbeReport> {
        crate::probe::run(self).await
    }
}
