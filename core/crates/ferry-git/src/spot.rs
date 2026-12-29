//! Where a path of the working copy is, reached through no link.
//!
//! A path such as `d/f` names a file of the repository only while `d` is a
//! folder. When `d` is a link, `d/f` is a file somewhere else: of another
//! folder, or of nobody Ferry knows. Another branch, another program or a
//! server's commit can make `d` a link at any moment, also between a look
//! and what follows it. So nothing here is asked or changed by its whole
//! path: the folders are opened one by one, following no link, and the file
//! is named relative to the folder that was opened. Below a link there is
//! nothing.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{ErrorKind as Io, Read as _};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use git2::{IndexEntry, IndexTime};
use rustix::fs::{
    AtFlags, CWD, FileType, Mode, OFlags, RenameFlags, Stat, mkdirat, open, openat, readlinkat,
    renameat, statat, unlinkat,
};
use rustix::io::Errno;

/// What tells one state of a file from another without reading it: its
/// length, when it was written, whether it is a folder, and its number.
pub(crate) type Stamp = Option<(u64, (i64, i64), bool, (u64, u64))>;

/// A file as the system is asked about it: a folder that is open, and a
/// name in it.
pub(crate) type At<'a> = (BorrowedFd<'a>, &'a Path);

/// A file by a plain path: only for what is in Ferry's own folder.
pub(crate) fn plain(path: &Path) -> At<'_> {
    (CWD, path)
}

/// The folder a path is in, opened, and its name there.
#[derive(Debug)]
pub(crate) struct Spot {
    folder: OwnedFd,
    name: OsString,
}

impl Spot {
    /// `None`: a folder above it is not there, or is no folder but a file
    /// or a link. Then nothing is at the path.
    pub(crate) fn find(root: &Path, path: &str) -> std::io::Result<Option<Self>> {
        Self::reach(root, path, false)
    }

    /// Makes the folders above it. `None`: something else is where one of
    /// them should be.
    pub(crate) fn make(root: &Path, path: &str) -> std::io::Result<Option<Self>> {
        Self::reach(root, path, true)
    }

    fn reach(root: &Path, path: &str, make: bool) -> std::io::Result<Option<Self>> {
        let (above, name) = path.rsplit_once('/').unwrap_or(("", path));
        Ok(folder_at(root, above, make)?.map(|folder| Self {
            folder,
            name: name.into(),
        }))
    }

    pub(crate) fn at(&self) -> At<'_> {
        (self.folder.as_fd(), Path::new(&self.name))
    }

    pub(crate) fn stamp(&self) -> std::io::Result<Stamp> {
        stamp_of(self.at())
    }

    /// Removes a folder that is empty.
    pub(crate) fn remove_folder(&self) -> std::io::Result<()> {
        let (folder, name) = self.at();
        Ok(unlinkat(folder, name, AtFlags::REMOVEDIR)?)
    }

    /// Has the names in the folder on the disk. Not every file system can be
    /// asked for that.
    pub(crate) fn keep_name(&self) {
        let _ = rustix::fs::fsync(&self.folder);
    }
}

/// Opens a folder of the working copy step by step. `None`: there is none,
/// or a link or a file is in its place. Makes what is not there if `make`.
pub(crate) fn folder_at(root: &Path, path: &str, make: bool) -> std::io::Result<Option<OwnedFd>> {
    let how = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut folder = open(root, how, Mode::empty())?;
    for part in path.split('/').filter(|part| !part.is_empty()) {
        let step = || openat(&folder, part, how | OFlags::NOFOLLOW, Mode::empty());
        let mut next = step();
        if make && matches!(next, Err(Errno::NOENT)) {
            match mkdirat(&folder, part, Mode::from_raw_mode(0o777)) {
                Ok(()) | Err(Errno::EXIST) => next = step(),
                Err(error) => return Err(error.into()),
            }
        }
        let next = match next {
            Ok(next) => next,
            Err(Errno::NOTDIR | Errno::LOOP | Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        folder = next;
    }
    Ok(Some(folder))
}

fn stat((folder, name): At<'_>) -> std::io::Result<Option<Stat>> {
    match statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(found) => Ok(Some(found)),
        Err(Errno::NOENT | Errno::NOTDIR) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn kind(found: &Stat) -> FileType {
    FileType::from_raw_mode(found.st_mode)
}

/// What the file system knows a file by, whatever its name.
// The fields have another type on every system.
#[allow(clippy::cast_sign_loss, clippy::unnecessary_cast)]
fn number(found: &Stat) -> (u64, u64) {
    (found.st_dev as u64, found.st_ino as u64)
}

#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::unnecessary_cast
)]
pub(crate) fn stamp_of(at: At<'_>) -> std::io::Result<Stamp> {
    Ok(stat(at)?.map(|found| {
        // exFAT numbers an empty file anew when it is renamed.
        let number = if found.st_size == 0 {
            (0, 0)
        } else {
            number(&found)
        };
        (
            found.st_size as u64,
            (found.st_mtime as i64, found.st_mtime_nsec as i64),
            kind(&found).is_dir(),
            number,
        )
    }))
}

/// Of a file in Ferry's own folder.
pub(crate) fn stamp(path: &Path) -> Stamp {
    stamp_of(plain(path)).ok().flatten()
}

/// Whether two paths are one file under two spellings.
pub(crate) fn is_one(root: &Path, a: &str, b: &str) -> bool {
    let known = |path: &str| {
        let spot = Spot::find(root, path).ok()??;
        stat(spot.at()).ok()?.map(|found| number(&found))
    };
    known(a).is_some_and(|it| known(b) == Some(it))
}

/// Fills in what git remembers of a file, so that it need not read it again
/// to know that nothing changed.
#[allow(
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation,
    clippy::unnecessary_cast
)]
fn remember(found: &Stat, entry: &mut IndexEntry) {
    entry.ctime = IndexTime::new(found.st_ctime as i32, found.st_ctime_nsec as u32);
    entry.mtime = IndexTime::new(found.st_mtime as i32, found.st_mtime_nsec as u32);
    entry.dev = found.st_rdev as u32;
    entry.ino = found.st_ino as u32;
    entry.uid = found.st_uid as u32;
    entry.gid = found.st_gid as u32;
    entry.file_size = found.st_size as u32;
}

/// Something in the working copy that can be committed.
pub(crate) struct Candidate {
    pub(crate) content: Content,
    pub(crate) is_executable: bool,
    found: Stat,
}

impl Candidate {
    /// `None`: nothing is there, or what is no file and no link.
    pub(crate) fn at(at: At<'_>) -> std::io::Result<Option<Self>> {
        let Some(content) = content(at)? else {
            return Ok(None);
        };
        // Of the very file that is read.
        let found = match &content {
            Content::File(file, _) => rustix::fs::fstat(file)?,
            Content::Link(_) => stat(at)?.ok_or(Io::NotFound)?,
        };
        Ok(Some(Self {
            content,
            is_executable: found.st_mode & 0o100 != 0,
            found,
        }))
    }

    /// What git remembers of it, once it was read. Nothing when it was
    /// written to meanwhile: then git reads it again.
    pub(crate) fn remember(&self, entry: &mut IndexEntry) {
        let same = match &self.content {
            Content::File(file, _) => rustix::fs::fstat(file).is_ok_and(|now| {
                (now.st_size, now.st_mtime, now.st_mtime_nsec)
                    == (
                        self.found.st_size,
                        self.found.st_mtime,
                        self.found.st_mtime_nsec,
                    )
            }),
            Content::Link(_) => true,
        };
        if same {
            remember(&self.found, entry);
        }
    }
}

/// A file that is there to be read.
pub(crate) enum Content {
    /// Open, and how long it is.
    File(fs::File, u64),
    /// Where it points.
    Link(Vec<u8>),
}

/// Opens a file, or reads a link. `None`: nothing is there, or neither.
#[allow(clippy::cast_sign_loss)]
pub(crate) fn content((folder, name): At<'_>) -> std::io::Result<Option<Content>> {
    let Some(found) = stat((folder, name))? else {
        return Ok(None);
    };
    match kind(&found) {
        FileType::Symlink => Ok(Some(Content::Link(
            readlinkat(folder, name, Vec::new())?.into_bytes(),
        ))),
        FileType::RegularFile => {
            // Should a pipe be there by now, this does not wait for it.
            let how = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
            let file = fs::File::from(openat(folder, name, how, Mode::empty())?);
            Ok(Some(Content::File(file, found.st_size as u64)))
        }
        _ => Ok(None),
    }
}

/// What a file holds, or where a link points, and whether it is a file.
pub(crate) fn read(at: At<'_>) -> std::io::Result<(Vec<u8>, bool)> {
    match content(at)? {
        Some(Content::Link(to)) => Ok((to, false)),
        Some(Content::File(mut file, _)) => {
            let mut text = Vec::new();
            file.read_to_end(&mut text)?;
            Ok((text, true))
        }
        None => Err(Io::NotFound.into()),
    }
}

/// What came of a rename that a plain one cannot do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renamed {
    Yes,
    /// Something is where nothing should be, or nothing where something
    /// should.
    No,
    /// The file system knows no such rename: exFAT knows neither,
    /// Android's shared storage no exchange. Nothing was done.
    Unknown,
}

fn rename_with(from: At<'_>, to: At<'_>, how: RenameFlags) -> std::io::Result<Renamed> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
    match rustix::fs::renameat_with(from.0, from.1, to.0, to.1, how) {
        Ok(()) => return Ok(Renamed::Yes),
        Err(Errno::EXIST | Errno::NOENT) => return Ok(Renamed::No),
        // Compared, not matched: Linux has one number for the last two.
        Err(error)
            if [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&error) => {}
        Err(error) => return Err(error.into()),
    }
    Ok(Renamed::Unknown)
}

/// Makes two files change places.
pub(crate) fn exchange(a: At<'_>, b: At<'_>) -> std::io::Result<Renamed> {
    #[cfg(test)]
    if crate::place::testing::NO_EXCHANGE.with(std::cell::Cell::get) {
        return Ok(Renamed::Unknown);
    }
    rename_with(a, b, RenameFlags::EXCHANGE)
}

/// Renames to where nothing is. `false`: something is.
pub(crate) fn rename_new(from: At<'_>, to: At<'_>) -> std::io::Result<bool> {
    match rename_with(from, to, RenameFlags::NOREPLACE)? {
        Renamed::Yes => Ok(true),
        Renamed::No => Ok(false),
        Renamed::Unknown if stat(to)?.is_some() => Ok(false),
        Renamed::Unknown => rename_over(from, to).map(|()| true),
    }
}

/// Renames, over what is there.
pub(crate) fn rename_over(from: At<'_>, to: At<'_>) -> std::io::Result<()> {
    Ok(renameat(from.0, from.1, to.0, to.1)?)
}

/// What is in a folder: the names, and which are folders. A name that is no
/// text comes changed, and is then found nowhere.
pub(crate) fn names_in(root: &Path, path: &str) -> std::io::Result<Vec<(String, bool)>> {
    let folder = folder_at(root, path, false)?.ok_or(Io::NotFound)?;
    let mut names = Vec::new();
    for entry in rustix::fs::Dir::read_from(&folder)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == "." || name == ".." {
            continue;
        }
        let is_dir = match entry.file_type() {
            FileType::Unknown => {
                stat((folder.as_fd(), Path::new(name)))?.is_some_and(|found| kind(&found).is_dir())
            }
            kind => kind.is_dir(),
        };
        names.push((name.to_string_lossy().into_owned(), is_dir));
    }
    Ok(names)
}

/// A path and a name in it.
pub(crate) fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}/{name}")
    }
}

/// Whether something other than folders is below a folder. One that cannot
/// be read is taken to hold something.
pub(crate) fn holds_files(root: &Path, path: &str) -> bool {
    names_in(root, path).map_or(true, |names| {
        names
            .iter()
            .any(|(name, is_dir)| !is_dir || holds_files(root, &join(path, name)))
    })
}

/// Removes a folder that holds nothing but empty folders.
pub(crate) fn remove_empty_folders(root: &Path, path: &str) {
    for (name, is_dir) in names_in(root, path).unwrap_or_default() {
        if is_dir {
            remove_empty_folders(root, &join(path, &name));
        }
    }
    if let Ok(Some(spot)) = Spot::find(root, path) {
        let _ = spot.remove_folder();
    }
}
