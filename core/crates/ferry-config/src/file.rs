//! The setup file on disk, and what this computer remembers about it.

use std::collections::BTreeMap;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::made::Held;
use crate::setup::Kind;

/// More than this is not a setup file.
const LARGEST: u64 = 4 * 1024 * 1024;

/// What is remembered, in the data folder.
const STATE: &str = "setup.json";

/// What is at the setup file's path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OnDisk {
    /// Nothing.
    Nothing,
    /// This text.
    Text(String),
    /// Something that is not a text, or cannot be read: why.
    Unreadable(String),
}

pub(crate) fn load(path: &Path) -> OnDisk {
    match std::fs::metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return OnDisk::Nothing,
        Err(error) => return OnDisk::Unreadable(format!("it cannot be read: {error}")),
        Ok(about) if about.is_dir() => {
            return OnDisk::Unreadable("it is a folder, not a file".to_owned());
        }
        Ok(about) if about.len() > LARGEST => {
            return OnDisk::Unreadable("it is far too large for a setup file".to_owned());
        }
        Ok(_) => {}
    }
    match std::fs::read(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => OnDisk::Nothing,
        Err(error) => OnDisk::Unreadable(format!("it cannot be read: {error}")),
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => OnDisk::Text(text),
            Err(error) => {
                let good = error.utf8_error().valid_up_to();
                let line = error.as_bytes()[..good]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count()
                    + 1;
                OnDisk::Unreadable(format!("line {line} is not text (UTF-8)"))
            }
        },
    }
}

/// The file itself, when `path` is a link to it: a link into a folder of
/// dotfiles stays one.
pub(crate) fn behind_links(path: &Path) -> PathBuf {
    let mut at = path.to_owned();
    for _ in 0..16 {
        match std::fs::read_link(&at) {
            Ok(to) => at = at.parent().unwrap_or(Path::new("/")).join(to),
            Err(_) => break,
        }
    }
    at
}

/// Writes a file whole beside itself and moves it into place. The mode of
/// the one that is there stays; a new one is for its owner only.
pub(crate) fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = folder.join(format!(".{name}.{}.new", std::process::id()));
    let mode = std::fs::metadata(path).map_or(0o600, |about| about.permissions().mode() & 0o777);
    let written = (|| {
        let _ = std::fs::remove_file(&new);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        file.write_all(text.as_bytes())?;
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
        std::fs::rename(&new, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// What this computer remembers about its setup file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    /// The last text that was right, and was made true. `None`: no setup
    /// file has been used on this computer yet.
    #[serde(default)]
    pub applied: Option<String>,
    /// A text that is being made true. Left by a process that ended before
    /// it was done: the next one does it again.
    #[serde(default)]
    pub begun: bool,
    /// What is no longer in the file and is kept aside: kind and ID.
    #[serde(default)]
    pub aside: Vec<(Kind, i64)>,
    /// What of the file could not be made true yet.
    #[serde(default)]
    pub held: Vec<Held>,
    /// For syncs that came with a backup and are not in the file before
    /// their folders are picked: their lines `computers` and `not_on`.
    #[serde(default)]
    pub limits: BTreeMap<String, (Option<Vec<String>>, Vec<String>)>,
}

impl State {
    /// Nothing remembered, or nothing legible, is a computer that has not
    /// used a setup file: then nothing starts without a yes.
    pub(crate) fn load(data_dir: &Path) -> Self {
        std::fs::read(data_dir.join(STATE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        replace(&data_dir.join(STATE), &text)
    }

    pub(crate) fn is_aside(&self, kind: Kind, id: i64) -> bool {
        self.aside.contains(&(kind, id))
    }
}
