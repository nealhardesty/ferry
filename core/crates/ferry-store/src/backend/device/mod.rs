//! Device folders (ARCHITECTURE §7.1, SPEC §8.1): a folder on the local
//! file system, through the Rust standard library and Tokio.
//!
//! # What it promises, and what it leaves to others
//!
//! * **Honest abilities.** A local write is *not* atomic: the file appears
//!   empty and fills up, and a failed or cancelled write leaves what had
//!   arrived. This backend says so ([`Ability::AtomicWrites`] is off), and
//!   the engine writes to a temporary name and renames, which *is* one step
//!   here (SPEC §6.6). It has stable IDs (device and file number), sets
//!   modified times, copies inside the volume, and has no version tags, no
//!   content hashes and, for now, no change feed.
//! * **Probed abilities.** Whether names are case-sensitive, whether
//!   Unicode forms are told apart and how fine modified times are depend on
//!   the volume: an iPhone's own storage, an SD card and a USB stick all
//!   differ. [`DeviceStore::new`] declares the platform's usual answer;
//!   [`Store::probe`] tests the folder itself, and [`DeviceStore::probed`]
//!   or [`DeviceStore::with_abilities`] makes the declaration match.
//! * **Links are reported, never followed** (SPEC §6.3). A symbolic link is
//!   an entry of kind [`EntryKind::Link`]. Nothing is read through one,
//!   written through one or listed below one, so a link inside a location
//!   cannot lead a sync out of it.
//! * **Nothing escapes the root.** A [`RelPath`] has no `..`, and every
//!   folder on the way to a path is checked not to be a link.
//!
//! Names that are not valid UTF-8 cannot be expressed as a [`RelPath`] and
//! are left out of listings. They can exist on Linux and Android; they
//! cannot on Apple's file systems.
//!
//! # Folders picked on iOS
//!
//! A folder outside the app's container is reached through a
//! security-scoped bookmark, and access must be opened around each use
//! (ARCHITECTURE §7.1, §9.3). The app supplies that as a [`FolderAccess`];
//! this backend opens it before every operation and holds it until the
//! operation, or the stream it returned, is finished. Moving a finished
//! file into a folder owned by another file provider goes through the
//! system's file coordinator, which belongs to that same service and is not
//! here yet.

pub mod cloud;
#[cfg(test)]
mod tests;

pub use cloud::{
    CloudContent, CloudFiles, CloudIntent, CloudItem, CloudStore, CloudVersion, ConflictNamer,
};

use std::fmt;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use bytes::BytesMut;
use futures_util::{StreamExt, stream};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::ability::{Abilities, Ability, NameRules};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, EntryKind, StoreId, Timestamp};
use crate::error::{Error, Reason, Result};
use crate::path::{RelPath, fold_name};
use crate::store::{
    ChangeCursor, ChangePage, Precondition, ProbeReport, Store, Usage, WriteOptions,
};
use crate::walk::walk_by_listing;

/// Opens access to a folder for the length of one operation.
///
/// On iOS a picked folder is only reachable between
/// `startAccessingSecurityScopedResource` and its matching stop. The app
/// implements this trait over that pair (ARCHITECTURE §9.3); the guard it
/// returns is dropped when the operation, or the stream it returned, is
/// done. Elsewhere no access object is needed.
pub trait FolderAccess: fmt::Debug + Send + Sync + 'static {
    /// Opens access. The returned guard closes it when dropped.
    ///
    /// # Errors
    ///
    /// `Permission` when the bookmark no longer resolves or access is
    /// refused.
    fn begin(&self) -> Result<Box<dyn Send>>;
}

/// A folder on the local file system. See the [module documentation](self).
///
/// A handle: clones share the same settings and cost nothing.
#[derive(Clone)]
pub struct DeviceStore {
    inner: Arc<Inner>,
}

struct Inner {
    root: PathBuf,
    abilities: Abilities,
    sync_writes: bool,
    chunk_size: usize,
    access: Option<Arc<dyn FolderAccess>>,
}

impl fmt::Debug for DeviceStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The root is a path on the user's device: it belongs in the log
        // only as a location's name, which the caller has. Not here.
        f.debug_struct("DeviceStore")
            .field("abilities", &self.inner.abilities)
            .finish()
    }
}

/// Whether a path is being looked up or made. It decides what a file in
/// the way means: nothing there, or something in the way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Look,
    Make,
}

impl DeviceStore {
    /// A store rooted at `root`, declaring what this platform's own file
    /// system usually does. The folder is not touched until the first call.
    ///
    /// For a volume that may differ (an SD card, a USB drive, a network
    /// mount), probe it: [`DeviceStore::probed`].
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Inner {
                root: root.into(),
                abilities: Self::platform_abilities(),
                sync_writes: true,
                chunk_size: 256 * 1024,
                access: None,
            }),
        }
    }

    /// What this platform's usual file system can do: APFS on Apple
    /// systems (names matched without case or Unicode form), a
    /// case-sensitive file system elsewhere.
    #[must_use]
    pub fn platform_abilities() -> Abilities {
        let mut abilities = Abilities::none()
            .with(Ability::Write)
            .with(Ability::ModifiedTimes)
            .with(Ability::SetModified)
            .with(Ability::Rename)
            .with(Ability::AtomicRename)
            .with(Ability::Copy)
            .with(Ability::EmptyFolders)
            .with(Ability::WriteIfAbsent)
            .with(Ability::RangeReads)
            .with_modified_precision_ms(1)
            .with_names(NameRules::posix());
        if cfg!(unix) {
            abilities = abilities.with(Ability::StableIds).with(Ability::Usage);
        }
        if !cfg!(target_vendor = "apple") {
            abilities = abilities
                .with(Ability::CaseSensitive)
                .with(Ability::NormalizationSensitive);
        }
        abilities
    }

    fn rebuilt(&self, change: impl FnOnce(&mut Inner)) -> Self {
        let mut inner = Inner {
            root: self.inner.root.clone(),
            abilities: self.inner.abilities,
            sync_writes: self.inner.sync_writes,
            chunk_size: self.inner.chunk_size,
            access: self.inner.access.clone(),
        };
        change(&mut inner);
        Self {
            inner: Arc::new(inner),
        }
    }

    /// This store declaring `abilities`: the ones a probe found and the
    /// database kept with the location.
    #[must_use]
    pub fn with_abilities(&self, abilities: Abilities) -> Self {
        self.rebuilt(|inner| inner.abilities = abilities)
    }

    /// This store holding only the names that the drive under it really
    /// holds (SPEC §6.5). WSL2 writes any name into a folder of Windows
    /// without a word: `con.txt`, which no Windows program can open, and
    /// `a:b`, which Windows sees with another character. A probe cannot
    /// tell, since WSL2 reads back what it was given.
    #[must_use]
    pub fn with_names_of_its_drive(&self) -> Self {
        if on_a_windows_drive(&self.inner.root) {
            let names = self.inner.abilities.names.intersect(&NameRules::portable());
            self.rebuilt(|inner| inner.abilities.names = names)
        } else {
            self.clone()
        }
    }

    /// This store with every write flushed to the device before it returns
    /// (the default), or not. Turning it off is for tests and for scratch
    /// data: a write that returned could then be lost to a power cut.
    #[must_use]
    pub fn with_sync_writes(&self, sync: bool) -> Self {
        self.rebuilt(|inner| inner.sync_writes = sync)
    }

    /// This store reading in chunks of `bytes`. Default 256 KiB.
    #[must_use]
    pub fn with_chunk_size(&self, bytes: usize) -> Self {
        self.rebuilt(|inner| inner.chunk_size = bytes.max(1))
    }

    /// This store opening `access` around every operation.
    #[must_use]
    pub fn with_access(&self, access: Arc<dyn FolderAccess>) -> Self {
        self.rebuilt(|inner| inner.access = Some(access))
    }

    /// Probes the folder and returns this store declaring what was found.
    ///
    /// # Errors
    ///
    /// When the folder cannot be reached.
    pub async fn probed(&self) -> Result<Self> {
        let report = self.probe().await?;
        Ok(self.with_abilities(report.abilities))
    }

    /// The folder this store is rooted at.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.inner.root
    }

    fn access(&self) -> Result<Option<Box<dyn Send>>> {
        self.inner
            .access
            .as_ref()
            .map(|access| access.begin())
            .transpose()
    }

    fn has(&self, ability: Ability) -> bool {
        self.inner.abilities.has(ability)
    }

    fn need(&self, ability: Ability, what: &str) -> Result<()> {
        if self.has(ability) {
            Ok(())
        } else {
            Err(Error::missing_ability(what))
        }
    }

    fn writable(&self) -> Result<()> {
        if self.has(Ability::Write) {
            Ok(())
        } else {
            Err(Error::permission("this location is read-only"))
        }
    }

    /// Runs file-system calls off the async threads, holding folder access
    /// for their length.
    async fn blocking<T, F>(&self, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&Inner) -> Result<T> + Send + 'static,
    {
        let access = self.access()?;
        let inner = Arc::clone(&self.inner);
        let joined = tokio::task::spawn_blocking(move || {
            let result = work(&inner).map_err(|error| inner.blame(error));
            drop(access);
            result
        })
        .await;
        match joined {
            Ok(result) => result,
            Err(join) if join.is_cancelled() => Err(Error::cancelled()),
            Err(_) => Err(Error::internal("a file-system task panicked")),
        }
    }
}

impl Inner {
    /// What a failure outside [`DeviceStore::blocking`] means.
    fn failed(&self, error: io::Error, path: &RelPath) -> Error {
        self.blame(Error::from_io(error).with_path(path))
    }

    /// Tells a disk that fails from a server that went away. The system says
    /// "input/output error" for both, and only the first needs a person.
    fn blame(&self, error: Error) -> Error {
        if error.reason() == Some(Reason::DiskError) && on_a_server(&self.root) {
            error.of_a_server()
        } else {
            error
        }
    }

    /// The file-system path for `path`, having checked that no folder on
    /// the way is a link or a file.
    fn locate(&self, path: &RelPath, purpose: Purpose) -> Result<PathBuf> {
        let mut at = self.root.clone();
        let mut segments = path.segments().peekable();
        let mut missing = false;
        while let Some(name) = segments.next() {
            at.push(name);
            if segments.peek().is_none() || missing {
                continue;
            }
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.is_dir() => {}
                // A link or a file where a folder should be.
                Ok(_) => {
                    return Err(match purpose {
                        Purpose::Look => Error::not_found_at(path),
                        Purpose::Make => Error::conflict("a parent is not a folder")
                            .with_reason(Reason::NotAFolder)
                            .with_path(path),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => match purpose {
                    Purpose::Look => return Err(Error::not_found_at(path)),
                    // The rest will be created, so cannot be links.
                    Purpose::Make => missing = true,
                },
                Err(error) => return Err(Error::from_io(error).with_path(path)),
            }
        }
        Ok(at)
    }

    /// Metadata of the thing itself, never of what a link points at.
    fn look(&self, path: &RelPath) -> Result<(PathBuf, Metadata)> {
        let at = self.locate(path, Purpose::Look)?;
        // The root is wherever it is, through a link or not; everything
        // below it is looked at as itself.
        let meta = if path.is_root() {
            fs::metadata(&at)
        } else {
            fs::symlink_metadata(&at)
        };
        match meta {
            Ok(meta) => Ok((at, meta)),
            Err(error) => Err(lookup_error(error, path)),
        }
    }

    fn stat(&self, path: &RelPath) -> Result<Entry> {
        let (_, meta) = self.look(path)?;
        Ok(self.entry(path.clone(), &meta))
    }

    fn entry(&self, path: RelPath, meta: &Metadata) -> Entry {
        let kind = if meta.file_type().is_symlink() {
            EntryKind::Link
        } else if meta.is_dir() {
            EntryKind::Folder
        } else if meta.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        let hidden = path.name().starts_with('.') || flagged_hidden(meta);
        let mut entry = Entry::new(path, kind);
        if kind == EntryKind::File {
            entry.size = Some(meta.len());
        }
        if self.abilities.has(Ability::ModifiedTimes) {
            entry.modified = meta.modified().ok().map(|time| {
                Timestamp::from(time).truncated_to(self.abilities.modified_precision_ms)
            });
        }
        if self.abilities.has(Ability::StableIds) {
            entry.store_id = if entry.path.is_root() {
                top_id(&self.root, meta)
            } else {
                store_id(meta)
            };
        }
        entry.hidden = hidden;
        // A folder's write bit governs its contents, not itself; only
        // files are reported read-only.
        entry.read_only = kind == EntryKind::File && meta.permissions().readonly();
        entry
    }

    fn make_parents(&self, at: &Path, path: &RelPath) -> Result<()> {
        let Some(parent) = at.parent() else {
            return Ok(());
        };
        fs::create_dir_all(parent).map_err(|error| creation_error(error, path))
    }
}

/// A failure while looking something up: anything that means "it is not
/// there" is `NotFound`, including reaching below a file.
fn lookup_error(error: io::Error, path: &RelPath) -> Error {
    match error.kind() {
        io::ErrorKind::NotADirectory => Error::not_found_at(path),
        _ => Error::from_io(error).with_path(path),
    }
}

/// A failure while making something: a file in the way of a folder is a
/// conflict.
fn creation_error(error: io::Error, path: &RelPath) -> Error {
    match error.kind() {
        io::ErrorKind::NotADirectory | io::ErrorKind::AlreadyExists => {
            Error::conflict("a parent is not a folder")
                .with_reason(Reason::NotAFolder)
                .with_path(path)
                .with_source(error)
        }
        _ => Error::from_io(error).with_path(path),
    }
}

#[cfg(unix)]
fn store_id(meta: &Metadata) -> Option<StoreId> {
    use std::os::unix::fs::MetadataExt as _;
    // The file number alone is unique only within a volume, and a location
    // can span mount points.
    Some(StoreId::new(format!("{:x}:{:x}", meta.dev(), meta.ino())))
}

#[cfg(not(unix))]
fn store_id(_meta: &Metadata) -> Option<StoreId> {
    None
}

/// The identity of a location's top folder (SPEC §6.19): its file number
/// and the time it was made.
///
/// Not the ID its entries carry. That one names the volume by its device
/// number, which is handed out when the volume is mounted and can differ
/// after a restart; this one must mean the same folder for as long as the
/// folder lives. The time it was made is there because a file number
/// alone can be given to another folder once this one is deleted.
///
/// `None`, so that the sync falls back on a marker file, where the
/// folder has no time of making, or (on Apple systems) is not on APFS:
/// file numbers on FAT and exFAT volumes are made up at each mount.
#[cfg(unix)]
fn top_id(at: &Path, meta: &Metadata) -> Option<StoreId> {
    use std::os::unix::fs::MetadataExt as _;
    if !keeps_file_numbers(at) || meta.ino() == 0 {
        return None;
    }
    let made = meta
        .created()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    if made == 0 {
        return None;
    }
    Some(StoreId::new(format!("{:x}@{made:x}", meta.ino())))
}

#[cfg(not(unix))]
fn top_id(_at: &Path, _meta: &Metadata) -> Option<StoreId> {
    None
}

/// Whether the volume a folder is on keeps a file's number for the file's
/// whole life.
#[cfg(target_vendor = "apple")]
fn keeps_file_numbers(at: &Path) -> bool {
    let Ok(info) = rustix::fs::statfs(at) else {
        return false;
    };
    let name: Vec<u8> = info
        .f_fstypename
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    name == b"apfs"
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn keeps_file_numbers(_at: &Path) -> bool {
    true
}

#[cfg(unix)]
fn same_file(a: &Metadata, b: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(_a: &Metadata, _b: &Metadata) -> bool {
    false
}

/// The Finder's hidden flag, on Apple systems.
#[cfg(target_vendor = "apple")]
fn flagged_hidden(meta: &Metadata) -> bool {
    use std::os::darwin::fs::MetadataExt as _;
    const UF_HIDDEN: u32 = 0x8000;
    meta.st_flags() & UF_HIDDEN != 0
}

#[cfg(not(target_vendor = "apple"))]
fn flagged_hidden(_meta: &Metadata) -> bool {
    false
}

/// Whether a folder is on a drive that a server holds.
#[cfg(target_vendor = "apple")]
fn on_a_server(folder: &Path) -> bool {
    /// `MNT_LOCAL`: the drive is in or at this device.
    const LOCAL: u32 = 0x1000;
    rustix::fs::statfs(folder).is_ok_and(|info| info.f_flags & LOCAL == 0)
}

#[cfg(not(target_vendor = "apple"))]
fn on_a_server(folder: &Path) -> bool {
    // The list of mounts is the system's own: reading it asks no server.
    fs::read_to_string("/proc/self/mountinfo").is_ok_and(|mounts| a_servers(&mounts, &real(folder)))
}

/// Where a folder really is, when a link leads to it.
#[cfg(not(target_vendor = "apple"))]
fn real(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned())
}

/// Whether a folder is one of Windows, seen from Linux in WSL2.
#[cfg(target_os = "linux")]
fn on_a_windows_drive(folder: &Path) -> bool {
    let in_windows = fs::read_to_string("/proc/sys/kernel/osrelease")
        .is_ok_and(|system| system.to_lowercase().contains("microsoft"));
    in_windows
        && fs::read_to_string("/proc/self/mountinfo")
            .is_ok_and(|mounts| windows_holds(&mounts, &real(folder)))
}

#[cfg(not(target_os = "linux"))]
fn on_a_windows_drive(_folder: &Path) -> bool {
    false
}

/// The same, in WSL2, from Linux's list of mounts.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn windows_holds(mounts: &str, folder: &Path) -> bool {
    matches!(
        kind_of_drive(mounts, folder),
        Some("9p" | "drvfs" | "virtiofs")
    )
}

/// The same, from Linux's list of mounts.
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
fn a_servers(mounts: &str, folder: &Path) -> bool {
    kind_of_drive(mounts, folder).is_some_and(|kind| match kind {
        "nfs" | "nfs4" | "cifs" | "smb3" | "smbfs" | "ceph" | "glusterfs" | "lustre" | "afs"
        | "davfs" => true,
        // sshfs, rclone and their like. `fuseblk` is a disk. What Android
        // and a desktop show through FUSE is on the device.
        "fuse.sshfs" | "fuse.rclone" | "fuse.davfs2" | "fuse.glusterfs" | "fuse.s3fs"
        | "fuse.curlftpfs" | "fuse.smbnetfs" => true,
        _ => false,
    })
}

/// The kind of file system a folder is on, by Linux's list of mounts.
#[cfg_attr(target_vendor = "apple", allow(dead_code))]
fn kind_of_drive<'a>(mounts: &'a str, folder: &Path) -> Option<&'a str> {
    mounts
        .lines()
        .filter_map(|line| {
            let (mount, drive) = line.split_once(" - ")?;
            let at = mount.split(' ').nth(4)?.replace("\\040", " ");
            Some((PathBuf::from(at), drive.split(' ').next()?))
        })
        .filter(|(at, _)| folder.starts_with(at))
        // The last of those at one place covers the others.
        .max_by_key(|(at, _)| at.components().count())
        .map(|(_, kind)| kind)
}

/// Options that refuse to open through a link at the last step.
fn no_follow(options: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    options
}

/// Renames without replacing, in one step where the system can.
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            Err(errno) => {
                let error = io::Error::from(errno);
                // Some file systems (FAT, some network mounts) do not have
                // the exclusive form. Fall back to looking first.
                if !matches!(
                    error.kind(),
                    io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
                ) {
                    return Err(error);
                }
            }
        }
    }
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::Error::from(io::ErrorKind::AlreadyExists)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(error) => Err(error),
    }
}

fn already_exists(path: &RelPath) -> Error {
    Error::conflict("the destination already exists")
        .with_reason(Reason::AlreadyExists)
        .with_path(path)
}

/// Set when the call that holds it is dropped: how a thread working for
/// a call learns that nobody is waiting for what it makes.
#[derive(Default)]
struct Unwanted(Arc<AtomicBool>);

impl Drop for Unwanted {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl Store for DeviceStore {
    fn abilities(&self) -> Abilities {
        self.inner.abilities
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let folder = dir.clone();
        let reading = self
            .blocking(move |inner| {
                let (at, meta) = inner.look(&folder)?;
                if !meta.is_dir() {
                    // A file, or a link (which is not followed).
                    return Err(Error::conflict("not a folder")
                        .with_reason(Reason::NotAFolder)
                        .with_path(&folder));
                }
                fs::read_dir(&at).map_err(|error| lookup_error(error, &folder))
            })
            .await?;

        // The folder is read on a blocking thread, a page ahead of the
        // caller at most; dropping the stream stops it at the next entry.
        let (send, receive) = mpsc::channel::<Result<Entry>>(256);
        let access = self.access()?;
        let inner = Arc::clone(&self.inner);
        let folder = dir.clone();
        tokio::task::spawn_blocking(move || {
            let _access = access;
            for item in reading {
                let entry = match item {
                    Ok(item) => {
                        // A name that is not UTF-8 cannot be a RelPath.
                        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                            continue;
                        };
                        match item.metadata() {
                            Ok(meta) => Ok(inner.entry(folder.join_unchecked(&name), &meta)),
                            // Gone between being listed and being looked
                            // at: it is simply not there.
                            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                            Err(error) => {
                                Err(Error::from_io(error).with_path(&folder.join_unchecked(&name)))
                            }
                        }
                    }
                    Err(error) => Err(Error::from_io(error).with_path(&folder)),
                };
                let failed = entry.is_err();
                let entry = entry.map_err(|error| inner.blame(error));
                if send.blocking_send(entry).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Box::pin(stream::unfold(
            receive,
            |mut receive| async move { receive.recv().await.map(|entry| (entry, receive)) },
        )))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let path = path.clone();
        self.blocking(move |inner| inner.stat(&path)).await
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        if range.is_some() {
            self.need(Ability::RangeReads, "read a range of a file")?;
        }
        let asked = path.clone();
        let (file, size) = self
            .blocking(move |inner| {
                let (at, meta) = inner.look(&asked)?;
                if meta.file_type().is_symlink() {
                    return Err(Error::unsupported("links are not followed")
                        .with_reason(Reason::IsALink)
                        .with_path(&asked));
                }
                if meta.is_dir() {
                    return Err(Error::conflict("a folder has no content")
                        .with_reason(Reason::IsAFolder)
                        .with_path(&asked));
                }
                if !meta.is_file() {
                    return Err(Error::unsupported("not a regular file").with_path(&asked));
                }
                let file = no_follow(fs::OpenOptions::new().read(true))
                    .open(&at)
                    .map_err(|error| lookup_error(error, &asked))?;
                Ok((file, meta.len()))
            })
            .await?;

        let (start, end) = range.map_or((0, size), |range| range.clamp(size));
        let mut file = tokio::fs::File::from_std(file);
        if start > 0 {
            file.seek(io::SeekFrom::Start(start))
                .await
                .map_err(|error| self.inner.failed(error, path))?;
        }
        let state = (
            file,
            end - start,
            self.access()?,
            path.clone(),
            Arc::clone(&self.inner),
        );
        Ok(Box::pin(stream::unfold(Some(state), |state| async move {
            let (mut file, left, access, path, inner) = state?;
            if left == 0 {
                return None;
            }
            let want = usize::try_from(left).unwrap_or(usize::MAX);
            let want = want.min(inner.chunk_size);
            let mut buffer = BytesMut::with_capacity(want);
            match (&mut file).take(want as u64).read_buf(&mut buffer).await {
                // The file ended early: it shrank while being read. What
                // there is, is what there is; the caller compares sizes
                // (SPEC §6.6).
                Ok(0) => None,
                Ok(got) => {
                    let left = left - got as u64;
                    Some((Ok(buffer.freeze()), Some((file, left, access, path, inner))))
                }
                Err(error) => Some((Err(inner.failed(error, &path)), None)),
            }
        })))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.writable()?;
        if path.is_root() {
            return Err(Error::conflict("the root is a folder").with_reason(Reason::IsAFolder));
        }
        if options.modified.is_some() {
            self.need(Ability::SetModified, "set a modified time")?;
        }
        let exclusive = match &options.precondition {
            Precondition::None => false,
            Precondition::Absent => {
                self.need(Ability::WriteIfAbsent, "write only if absent")?;
                true
            }
            Precondition::Version(_) => {
                return Err(Error::missing_ability("write only if the version matches"));
            }
        };

        // The file is made on another thread, which goes on when this
        // call is dropped (a cancelled transfer, a save given up). The
        // caller then removes what was left, and must not have the file
        // appear after it looked: a file this call made and nobody is
        // waiting for is removed by the thread that made it.
        let unwanted = Unwanted::default();
        let dropped = Arc::clone(&unwanted.0);
        let target = path.clone();
        let file = self
            .blocking(move |inner| {
                let at = inner.locate(&target, Purpose::Make)?;
                let mut was_there = true;
                match fs::symlink_metadata(&at) {
                    Ok(meta) if meta.is_dir() => {
                        return Err(Error::conflict("a folder is in the way")
                            .with_reason(Reason::IsAFolder)
                            .with_path(&target));
                    }
                    Ok(_) if exclusive => return Err(already_exists(&target)),
                    Ok(meta) if meta.file_type().is_symlink() => {
                        return Err(Error::unsupported("links are not written through")
                            .with_reason(Reason::IsALink)
                            .with_path(&target));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        was_there = false;
                        inner.make_parents(&at, &target)?;
                    }
                    Err(error) => return Err(creation_error(error, &target)),
                }
                let mut open = fs::OpenOptions::new();
                open.write(true);
                if exclusive {
                    open.create_new(true);
                } else {
                    open.create(true).truncate(true);
                }
                let file = no_follow(&mut open)
                    .open(&at)
                    .map_err(|error| match error.kind() {
                        io::ErrorKind::AlreadyExists => already_exists(&target),
                        _ => creation_error(error, &target),
                    })?;
                if !was_there && dropped.load(Ordering::SeqCst) {
                    drop(file);
                    let _ = fs::remove_file(&at);
                    return Err(Error::cancelled());
                }
                Ok(file)
            })
            .await?;
        // Past this point the file exists and whoever drops the call
        // finds it there.
        drop(unwanted);

        // From here a failure leaves a partial file, as this backend
        // declares: no AtomicWrites.
        let access = self.access()?;
        let mut file = tokio::fs::File::from_std(file);
        let mut chunks = body.into_stream();
        let mut written: u64 = 0;
        while let Some(chunk) = chunks.next().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(error) => {
                    // What arrived is written out before the failure is
                    // reported, so that what is left is exactly that.
                    let _ = file.flush().await;
                    return Err(error);
                }
            };
            file.write_all(&chunk)
                .await
                .map_err(|error| self.inner.failed(error, path))?;
            written += chunk.len() as u64;
        }
        file.flush()
            .await
            .map_err(|error| self.inner.failed(error, path))?;
        if options
            .expected_size
            .is_some_and(|expected| expected != written)
        {
            return Err(Error::corrupt(format!(
                "the body was {written} bytes, not the {} expected",
                options.expected_size.unwrap_or_default()
            ))
            .with_reason(Reason::SizeMismatch)
            .with_path(path));
        }
        drop(access);

        let file = file.into_std().await;
        let target = path.clone();
        self.blocking(move |inner| {
            let attach = |error: io::Error| Error::from_io(error).with_path(&target);
            if let Some(time) = options.modified {
                file.set_modified(time.into()).map_err(attach)?;
            }
            if inner.sync_writes {
                file.sync_all().map_err(attach)?;
            }
            let meta = file.metadata().map_err(attach)?;
            Ok(inner.entry(target.clone(), &meta))
        })
        .await
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.writable()?;
        if path.is_root() {
            return Ok(());
        }
        let path = path.clone();
        self.blocking(move |inner| {
            let at = inner.locate(&path, Purpose::Make)?;
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.is_dir() => Ok(()),
                Ok(_) => Err(Error::conflict("something that is not a folder is there")
                    .with_reason(Reason::NotAFolder)
                    .with_path(&path)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir_all(&at).map_err(|error| creation_error(error, &path))
                }
                Err(error) => Err(creation_error(error, &path)),
            }
        })
        .await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.writable()?;
        if path.is_root() {
            return Err(Error::unsupported(
                "the root of a location cannot be deleted",
            ));
        }
        let path = path.clone();
        self.blocking(move |inner| {
            let (at, meta) = inner.look(&path)?;
            let removed = if meta.is_dir() {
                crate::remove::remove_dir(&at)
            } else {
                crate::remove::remove_file(&at)
            };
            removed.map_err(|error| lookup_error(error, &path))
        })
        .await
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.writable()?;
        self.need(Ability::Rename, "rename")?;
        if from.is_root() {
            return Err(Error::unsupported(
                "the root of a location cannot be renamed",
            ));
        }
        if to.is_root() {
            return Err(already_exists(to));
        }
        let (from, to) = (from.clone(), to.clone());
        self.blocking(move |inner| {
            let (source, source_meta) = inner.look(&from)?;
            let exact = inner.abilities.has(Ability::CaseSensitive);
            if to != from
                && to.key(exact) != from.key(exact)
                && to.key(exact).starts_with(&from.key(exact))
            {
                return Err(
                    Error::unsupported("a folder cannot be moved into itself").with_path(&to)
                );
            }
            let target = inner.locate(&to, Purpose::Make)?;
            // The one case where the destination may already "exist": it is
            // the source under another spelling (a change of case on a
            // volume that ignores case) or the very same path.
            let same_place =
                from.parent().map(|p| p.key(false)) == to.parent().map(|p| p.key(false));
            let respelled = same_place
                && fold_name(from.name(), false, false) == fold_name(to.name(), false, false)
                && fs::symlink_metadata(&target)
                    .is_ok_and(|target_meta| same_file(&source_meta, &target_meta));
            let moved = if respelled {
                fs::rename(&source, &target)
            } else {
                inner.make_parents(&target, &to)?;
                rename_exclusive(&source, &target)
            };
            moved.map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
                    already_exists(&to)
                }
                io::ErrorKind::NotFound => Error::not_found_at(&from),
                io::ErrorKind::InvalidInput => {
                    Error::unsupported("a folder cannot be moved into itself").with_path(&to)
                }
                _ => creation_error(error, &to),
            })?;
            inner.stat(&to)
        })
        .await
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.writable()?;
        self.need(Ability::Copy, "copy inside the store")?;
        if to.is_root() {
            return Err(already_exists(to));
        }
        let (from, to) = (from.clone(), to.clone());
        self.blocking(move |inner| {
            let (source, source_meta) = inner.look(&from)?;
            if source_meta.is_dir() {
                return Err(Error::conflict("a folder cannot be copied")
                    .with_reason(Reason::IsAFolder)
                    .with_path(&from));
            }
            if !source_meta.is_file() {
                return Err(Error::unsupported("only files can be copied").with_path(&from));
            }
            let target = inner.locate(&to, Purpose::Make)?;
            inner.make_parents(&target, &to)?;
            // Created exclusively, so nothing is ever replaced, even by a
            // file that appears at the last moment.
            let mut reader = no_follow(fs::OpenOptions::new().read(true))
                .open(&source)
                .map_err(|error| lookup_error(error, &from))?;
            let mut writer = no_follow(fs::OpenOptions::new().write(true).create_new(true))
                .open(&target)
                .map_err(|error| match error.kind() {
                    io::ErrorKind::AlreadyExists => already_exists(&to),
                    _ => creation_error(error, &to),
                })?;
            let finish = (|| {
                // The standard library copies file to file inside the
                // kernel where it can.
                io::copy(&mut reader, &mut writer)?;
                if let Ok(time) = source_meta.modified() {
                    writer.set_modified(time)?;
                }
                if inner.sync_writes {
                    writer.sync_all()?;
                }
                writer.metadata()
            })();
            match finish {
                Ok(meta) => Ok(inner.entry(to.clone(), &meta)),
                Err(error) => {
                    // The half-made copy is ours alone: nothing else could
                    // have had that name.
                    let _ = fs::remove_file(&target);
                    Err(Error::from_io(error).with_path(&to))
                }
            }
        })
        .await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.writable()?;
        self.need(Ability::SetModified, "set a modified time")?;
        if path.is_root() {
            return Err(Error::unsupported("the root has no modified time to set"));
        }
        let path = path.clone();
        self.blocking(move |inner| {
            let (at, meta) = inner.look(&path)?;
            if meta.file_type().is_symlink() {
                return Err(Error::unsupported("links are not followed")
                    .with_reason(Reason::IsALink)
                    .with_path(&path));
            }
            // Setting a time needs a handle but not write access to the
            // content: a read-only handle will do, also for a folder.
            let file = no_follow(fs::OpenOptions::new().read(true))
                .open(&at)
                .map_err(|error| lookup_error(error, &path))?;
            file.set_modified(time.into())
                .map_err(|error| lookup_error(error, &path))?;
            let meta = file
                .metadata()
                .map_err(|error| lookup_error(error, &path))?;
            Ok(inner.entry(path.clone(), &meta))
        })
        .await
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        // File-system events are a hint to start a run, never a record of
        // what changed (ARCHITECTURE §7.1): every run scans.
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        self.need(Ability::Usage, "report its usage")?;
        self.blocking(|inner| volume_usage(&inner.root)).await
    }

    async fn probe(&self) -> Result<ProbeReport> {
        crate::probe::run(self).await
    }
}

/// Space on the volume the root is on. This is the volume's, not the
/// folder's: a device folder has no size of its own short of adding up
/// every file.
#[cfg(unix)]
fn volume_usage(root: &Path) -> Result<Usage> {
    let stat = rustix::fs::statvfs(root).map_err(|errno| Error::from_io(io::Error::from(errno)))?;
    let block = stat.f_frsize;
    let total = stat.f_blocks.saturating_mul(block);
    let free = stat.f_bfree.saturating_mul(block);
    // What an ordinary program may use, which can be less than what is
    // free.
    let available = stat.f_bavail.saturating_mul(block);
    Ok(Usage::new(
        Some(total.saturating_sub(free)),
        Some(available),
        Some(total),
    ))
}

#[cfg(not(unix))]
fn volume_usage(_root: &Path) -> Result<Usage> {
    Err(Error::missing_ability("report its usage"))
}
