//! One process at a time has the data folder open (SPEC §28.2).
//!
//! The lock is the system's, on `ferry.lock` in the data folder, so it goes
//! with the process that holds it, however that process ends. What is *in*
//! the file only says who that is, for a message and for finding the
//! daemon's socket: it is never what decides, and it may be left over from
//! a process that was killed.
//!
//! The file is never deleted. Two processes that each made one would both
//! hold a lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The lock's file in the data folder.
pub const LOCK_FILE: &str = "ferry.lock";

/// Who holds the lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    /// Its process.
    pub pid: u32,
    /// What it is doing: `ferry sync run`, `ferry daemon`. The command's
    /// name alone, never its arguments.
    pub what: String,
    /// Since when, in Unix milliseconds.
    pub since_ms: i64,
    /// Which build it is.
    pub version: String,
    /// Where it listens, when it is a daemon that is ready.
    pub socket: Option<PathBuf>,
}

/// The lock, held until this is dropped or the process ends.
#[derive(Debug)]
pub struct DataLock {
    file: File,
    holder: Holder,
}

/// What came of asking for the lock.
#[derive(Debug)]
pub enum Tried {
    /// It is this process's now.
    Ours(DataLock),
    /// Another process has it. `None` when it has not yet said who it is.
    Theirs(Option<Holder>),
}

fn open(data_dir: &Path, make: bool) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(make)
        .truncate(false)
        .mode(0o600)
        .open(data_dir.join(LOCK_FILE))
}

fn read(file: &mut File) -> Option<Holder> {
    let mut text = String::new();
    file.take(64 * 1024).read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// Asks for the lock on `data_dir` and does not wait for it. `what` and
/// `version` are for whoever finds it taken.
///
/// # Errors
///
/// When the file cannot be made or the file system cannot lock. Then
/// nothing may be opened: a lock that is not certain is no lock.
pub fn try_lock(data_dir: &Path, what: &str, version: &str) -> std::io::Result<Tried> {
    let mut file = open(data_dir, true)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(Tried::Theirs(read(&mut file))),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let mut lock = DataLock {
        file,
        holder: Holder {
            pid: std::process::id(),
            what: what.to_owned(),
            since_ms: crate::now_ms(),
            version: version.to_owned(),
            socket: None,
        },
    };
    lock.write();
    Ok(Tried::Ours(lock))
}

/// Who holds the lock on `data_dir`, without asking for it for longer than
/// it takes to look. `None` when nobody does.
///
/// # Errors
///
/// As [`try_lock`]; a folder with no lock file yet is not an error.
pub fn holder(data_dir: &Path) -> std::io::Result<Option<Option<Holder>>> {
    let mut file = match open(data_dir, false) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // Shared, so that two who only look never find each other.
    match file.try_lock_shared() {
        Ok(()) => Ok(None),
        Err(TryLockError::WouldBlock) => Ok(Some(read(&mut file))),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

impl DataLock {
    /// Says where the daemon listens, once it does.
    pub fn set_socket(&mut self, socket: &Path) {
        self.holder.socket = Some(socket.to_owned());
        self.write();
    }

    /// Since when it is held, in Unix milliseconds.
    #[must_use]
    pub const fn since_ms(&self) -> i64 {
        self.holder.since_ms
    }

    /// Writes who holds it. In place, because the lock is on this very
    /// file. That it cannot be written (a full disk) costs a worse message
    /// and nothing else.
    fn write(&mut self) {
        let text = serde_json::to_string(&self.holder).unwrap_or_default();
        let _ = self
            .file
            .set_len(0)
            .and_then(|()| self.file.rewind())
            .and_then(|()| self.file.write_all(text.as_bytes()));
    }
}

impl Drop for DataLock {
    /// Nobody holds it: nobody is named. Closing the file lets go.
    fn drop(&mut self) {
        let _ = self.file.set_len(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_and_the_next_is_told_who() {
        let dir = tempfile::tempdir().unwrap();
        assert!(holder(dir.path()).unwrap().is_none());
        let Tried::Ours(mut lock) = try_lock(dir.path(), "ferry ls", "1").unwrap() else {
            panic!("nobody had it");
        };
        let Tried::Theirs(Some(found)) = try_lock(dir.path(), "ferry rm", "1").unwrap() else {
            panic!("two holders");
        };
        assert_eq!(
            (found.pid, found.what.as_str()),
            (std::process::id(), "ferry ls")
        );
        assert_eq!(found.socket, None);
        lock.set_socket(Path::new("/s"));
        let found = holder(dir.path()).unwrap().unwrap().unwrap();
        assert_eq!(found.socket.as_deref(), Some(Path::new("/s")));
        drop(lock);
        assert!(holder(dir.path()).unwrap().is_none());
        assert!(matches!(
            try_lock(dir.path(), "ferry rm", "1").unwrap(),
            Tried::Ours(_)
        ));
    }

    #[test]
    fn the_file_is_private_and_what_is_left_in_it_decides_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LOCK_FILE);
        drop(try_lock(dir.path(), "a", "1").unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        for left in ["{\"pid\":1", "nonsense", ""] {
            std::fs::write(&path, left).unwrap();
            assert!(holder(dir.path()).unwrap().is_none());
            assert!(matches!(
                try_lock(dir.path(), "a", "1").unwrap(),
                Tried::Ours(_)
            ));
        }
    }
}
