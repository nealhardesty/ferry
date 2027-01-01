//! The socket: where it is, who may use it.
//!
//! Three things keep everyone else out, each enough alone: the folder is
//! 0700, the socket is 0600, and each end asks the system which user is at
//! the other. The last is asked by the caller as well, so that nobody can
//! stand in for the daemon and be told a password.
//!
//! This is the one file of the crate that knows a Unix system. A named pipe
//! of Windows would be another file with the same functions (SPEC §28.12).

use std::io::{Error, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tokio::net::{UnixListener, UnixStream};

/// The longest path a socket is given. macOS allows 103 bytes, Linux 107.
const LONGEST: usize = 100;

/// The number of the user this process runs as.
#[must_use]
pub fn this_user() -> u32 {
    rustix::process::geteuid().as_raw()
}

/// A short, stable name for a data folder (FNV-1a, 64 bits), to keep two
/// apart in a folder they share. Not security.
fn tag(data_dir: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data_dir.to_string_lossy().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Where the socket of the daemon for `data_dir` goes, its folder made and
/// checked: in the system's folder for such things (`XDG_RUNTIME_DIR`)
/// where there is one of this user's, otherwise in the data folder, and in
/// `/tmp` when that has too long a path for a socket.
///
/// Only the daemon works this out. It writes the answer beside its lock, so
/// that a command finds it whatever its own environment says.
///
/// # Errors
///
/// When no folder can be had that is this user's alone.
pub fn place(data_dir: &Path, runtime_dir: Option<&Path>) -> Result<PathBuf, Error> {
    let fits = |path: &Path| path.as_os_str().len() <= LONGEST;
    let runtime = runtime_dir
        .filter(|dir| dir.is_absolute())
        .filter(|dir| std::fs::metadata(dir).is_ok_and(|meta| meta.uid() == this_user()))
        .map(|dir| dir.join("ferry").join(format!("{}.sock", tag(data_dir))))
        .filter(|path| fits(path));
    let path = runtime
        .or_else(|| Some(data_dir.join("run/daemon.sock")).filter(|path| fits(path)))
        .unwrap_or_else(|| {
            PathBuf::from(format!("/tmp/ferry-{}/{}.sock", this_user(), tag(data_dir)))
        });
    if let Some(folder) = path.parent() {
        private_folder(folder)?;
    }
    Ok(path)
}

/// Makes `folder` if it is not there, and makes sure it is a folder, this
/// user's, and nobody else's to look into.
fn private_folder(folder: &Path) -> Result<(), Error> {
    match std::fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    // Of the name itself: a link to somewhere else is refused.
    let found = std::fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != this_user() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            format!("{} is not a folder of this user", folder.display()),
        ));
    }
    if found.mode() & 0o077 != 0 {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// The daemon's end.
#[derive(Debug)]
pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
    user: u32,
}

impl Listener {
    /// Listens at `path`, for connections of `user` only. A socket left
    /// there by a daemon that was killed is replaced: call this only while
    /// holding the lock on the data folder.
    ///
    /// # Errors
    ///
    /// When something that is not a socket is in the way, or the system
    /// refuses.
    pub fn bind(path: &Path, user: u32) -> Result<Self, Error> {
        match std::fs::symlink_metadata(path) {
            Ok(found) if found.file_type().is_socket() => std::fs::remove_file(path)?,
            Ok(_) => {
                return Err(Error::new(
                    ErrorKind::AlreadyExists,
                    format!("{} is in the way and is not a socket", path.display()),
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let socket = UnixListener::bind(path)?;
        // Between these two lines the folder alone keeps others out.
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            socket,
            path: path.to_owned(),
            user,
        })
    }

    /// Waits for a connection. `None` for one of another user, which is
    /// closed without a word.
    ///
    /// # Errors
    ///
    /// Whatever the system says; the next call may well succeed.
    pub async fn accept(&self) -> Result<Option<UnixStream>, Error> {
        let (stream, _) = self.socket.accept().await?;
        let ours = stream.peer_cred().is_ok_and(|peer| peer.uid() == self.user);
        Ok(ours.then_some(stream))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The calling end: connects, and makes sure that the other end is this
/// user's.
///
/// # Errors
///
/// `PermissionDenied` when it is somebody else's; otherwise whatever the
/// system says, which for a daemon that is not there is `NotFound` or
/// `ConnectionRefused`.
pub async fn connect(path: &Path) -> Result<UnixStream, Error> {
    let stream = UnixStream::connect(path).await?;
    if stream.peer_cred()?.uid() == this_user() {
        Ok(stream)
    } else {
        Err(Error::new(
            ErrorKind::PermissionDenied,
            "another user is at the other end of the daemon's socket",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_socket_goes_where_the_system_says_then_beside_the_data_then_in_tmp() {
        // Not under the test's own folder: that is a long path on a Mac.
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let (data, runtime) = (dir.path().join("data"), dir.path().join("rt"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&runtime).unwrap();
        let there = place(&data, Some(&runtime)).unwrap();
        assert!(there.starts_with(runtime.join("ferry")));
        assert_ne!(there, place(dir.path(), Some(&runtime)).unwrap());
        assert_eq!(mode(there.parent().unwrap()), 0o700);

        for none in [
            None,
            Some(Path::new("rt")),
            Some(Path::new("/nowhere/at/all")),
        ] {
            assert_eq!(place(&data, none).unwrap(), data.join("run/daemon.sock"));
        }
        assert_eq!(mode(&data.join("run")), 0o700);

        let long = data.join("x".repeat(90));
        std::fs::create_dir(&long).unwrap();
        let short = place(&long, None).unwrap();
        assert!(short.starts_with(format!("/tmp/ferry-{}", this_user())));
    }

    #[test]
    fn a_folder_that_others_can_enter_is_closed_and_a_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).unwrap();
        private_folder(&open).unwrap();
        assert_eq!(mode(&open), 0o700);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&open, &link).unwrap();
        assert_eq!(
            private_folder(&link).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }

    #[tokio::test]
    async fn the_socket_is_the_owners_alone_and_goes_with_the_listener() {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("s");
        // One left behind by a process that was killed.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        let listener = Listener::bind(&path, this_user()).unwrap();
        assert_eq!(mode(&path), 0o600);
        let (near, far) = tokio::join!(connect(&path), listener.accept());
        assert!(near.is_ok() && far.unwrap().is_some());
        drop(listener);
        assert!(!path.exists());

        std::fs::write(&path, "a file of somebody's").unwrap();
        assert!(Listener::bind(&path, this_user()).is_err());
        assert!(path.exists(), "what is not a socket is left alone");
    }

    #[tokio::test]
    async fn another_user_is_turned_away() {
        use tokio::io::AsyncReadExt;
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let path = dir.path().join("s");
        // A test cannot become another user, so the listener expects one.
        let listener = Listener::bind(&path, this_user().wrapping_add(1)).unwrap();
        let (near, far) = tokio::join!(connect(&path), listener.accept());
        assert!(far.unwrap().is_none());
        // Closed before it was looked at, perhaps: an error, and as good.
        if let Ok(mut near) = near {
            let mut said = Vec::new();
            near.read_to_end(&mut said).await.unwrap();
            assert!(said.is_empty(), "not a word is said");
        }
    }
}
