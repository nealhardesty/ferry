//! A cloud service for tests: [`FakeCloud`] does to a real folder what
//! iCloud Drive does to one, on command, and remembers what it was asked.
//!
//! It keeps a file's content "in the cloud" (in memory) and leaves the
//! stand-in `.<name>.icloud` in its place, brings it back when a read is
//! coordinated, holds conflicting versions back, and can be told to be
//! offline or not to know yet what a stand-in is. It is the reference a
//! platform's implementation of [`CloudFiles`] is written against.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;

use crate::backend::device::cloud::{
    CloudContent, CloudFiles, CloudIntent, CloudItem, CloudVersion, stand_in_for, stand_in_name,
};
use crate::entry::Timestamp;
use crate::error::{Error, Result};

/// See the [module documentation](self). Clones share one service.
#[derive(Clone, Debug, Default)]
pub struct FakeCloud {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    /// Content that is in the cloud and not on the device, by real path.
    away: HashMap<PathBuf, Away>,
    /// Versions held back as conflicts, by real path.
    versions: HashMap<PathBuf, Vec<(CloudVersion, Vec<u8>)>>,
    /// Items the service does not yet describe.
    unknown: HashSet<PathBuf>,
    /// Items with changes that have not gone up.
    not_uploaded: HashSet<PathBuf>,
    offline: bool,
    items_fail: bool,
    log: Vec<String>,
    downloads: Vec<PathBuf>,
    open: usize,
}

#[derive(Debug, Clone)]
struct Away {
    bytes: Vec<u8>,
    modified: SystemTime,
}

/// One coordinated access, until dropped.
struct Access {
    state: Arc<Mutex<State>>,
    line: String,
    /// A move that was coordinated: from where, to where.
    moving: Option<(PathBuf, PathBuf)>,
}

impl Drop for Access {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.open = state.open.saturating_sub(1);
        // Content in the cloud follows its stand-in, into another folder
        // too, as the real service's does.
        if let Some((from, to)) = self.moving.take()
            && !stand_in_path(&from).exists()
            && stand_in_path(&to).exists()
            && let Some(away) = state.away.remove(&from)
        {
            state.away.insert(to, away);
        }
        let line = format!("end {}", self.line);
        state.log.push(line);
    }
}

fn millis(time: SystemTime) -> Timestamp {
    let since = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis();
    Timestamp::from_millis(i64::try_from(since).unwrap_or(i64::MAX))
}

fn system_time(time: Timestamp) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(time.as_millis()).unwrap_or(0))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn stand_in_path(path: &Path) -> PathBuf {
    path.with_file_name(stand_in_name(&name_of(path)))
}

fn write_with_time(path: &Path, bytes: &[u8], modified: SystemTime) -> Result<()> {
    std::fs::write(path, bytes).map_err(Error::from_io)?;
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(modified))
        .map_err(Error::from_io)
}

impl FakeCloud {
    /// A service that has everything on the device.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a file's content off the device, as the system does when it
    /// wants the space: the stand-in is left in its place.
    ///
    /// # Errors
    ///
    /// When there is no such file: a test's mistake.
    pub fn evict_now(&self, path: &Path) -> std::io::Result<()> {
        let bytes = std::fs::read(path)?;
        let modified = std::fs::metadata(path)?.modified()?;
        std::fs::remove_file(path)?;
        std::fs::write(stand_in_path(path), b"stand-in")?;
        self.state()
            .away
            .insert(path.to_owned(), Away { bytes, modified });
        Ok(())
    }

    /// Puts a file in the cloud that was never on this device: another
    /// device made it.
    ///
    /// # Errors
    ///
    /// When the stand-in cannot be written.
    pub fn arrive(&self, path: &Path, bytes: &[u8], modified: Timestamp) -> std::io::Result<()> {
        std::fs::write(stand_in_path(path), b"stand-in")?;
        self.state().away.insert(
            path.to_owned(),
            Away {
                bytes: bytes.to_vec(),
                modified: system_time(modified),
            },
        );
        Ok(())
    }

    /// The network is gone, or back: nothing can be downloaded without it.
    pub fn set_offline(&self, offline: bool) {
        self.state().offline = offline;
    }

    /// The service cannot say what is in a folder, or can again.
    pub fn set_items_fail(&self, fail: bool) {
        self.state().items_fail = fail;
    }

    /// The service has a stand-in for `path` and does not yet say what it
    /// is (`known` false), or has caught up.
    pub fn set_known(&self, path: &Path, known: bool) {
        let mut state = self.state();
        if known {
            state.unknown.remove(path);
        } else {
            state.unknown.insert(path.to_owned());
        }
    }

    /// `path` has changes that have not gone up, or they have.
    pub fn set_uploaded(&self, path: &Path, uploaded: bool) {
        let mut state = self.state();
        if uploaded {
            state.not_uploaded.remove(path);
        } else {
            state.not_uploaded.insert(path.to_owned());
        }
    }

    /// Another device wrote `path` too, and the service kept this version
    /// back.
    pub fn add_version(
        &self,
        path: &Path,
        id: &str,
        bytes: &[u8],
        device: Option<&str>,
        modified: Timestamp,
    ) {
        self.state()
            .versions
            .entry(path.to_owned())
            .or_default()
            .push((
                CloudVersion {
                    id: id.to_owned(),
                    modified: Some(modified),
                    device: device.map(str::to_owned),
                },
                bytes.to_vec(),
            ));
    }

    /// Everything asked of the service, in order: `read a.txt`,
    /// `end read a.txt`, `download a.txt`, `move a.txt -> b.txt`.
    #[must_use]
    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    /// Forgets the log.
    pub fn clear_log(&self) {
        self.state().log.clear();
    }

    /// The files whose content was brought down, in order.
    #[must_use]
    pub fn downloads(&self) -> Vec<PathBuf> {
        self.state().downloads.clone()
    }

    /// How many coordinated accesses are open now.
    #[must_use]
    pub fn open_accesses(&self) -> usize {
        self.state().open
    }

    /// Whether `path`'s content is in the cloud only.
    #[must_use]
    pub fn is_away(&self, path: &Path) -> bool {
        self.state().away.contains_key(path)
    }

    fn bring_down(state: &mut State, path: &Path) -> Result<()> {
        let Some(away) = state.away.get(path).cloned() else {
            return Ok(());
        };
        if !stand_in_path(path).exists() {
            // The store removed the stand-in (it replaced or deleted the
            // file): there is nothing in the cloud by that name any more.
            state.away.remove(path);
            return Ok(());
        }
        if state.offline {
            return Err(Error::unreachable(
                "the file is in the cloud and there is no network",
            ));
        }
        write_with_time(path, &away.bytes, away.modified)?;
        // The stand-in may have been moved or removed by the store.
        let _gone = std::fs::remove_file(stand_in_path(path));
        state.away.remove(path);
        state.downloads.push(path.to_owned());
        state.log.push(format!("download {}", name_of(path)));
        Ok(())
    }

    /// The store renamed or removed stand-ins behind the service's back:
    /// the content follows its stand-in, as the real service's does.
    fn follow_stand_ins(state: &mut State, folder: &Path) {
        let present: HashSet<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                stand_in_for(&name).map(|real| folder.join(real))
            })
            .collect();
        let gone: Vec<PathBuf> = state
            .away
            .keys()
            .filter(|path| path.parent() == Some(folder) && !present.contains(*path))
            .cloned()
            .collect();
        let new: Vec<PathBuf> = present
            .iter()
            .filter(|path| !state.away.contains_key(*path))
            .cloned()
            .collect();
        // One gone and one new: a rename. Gone with none new: a delete.
        match (gone.as_slice(), new.as_slice()) {
            ([from], [to]) => {
                if let Some(away) = state.away.remove(from) {
                    state.away.insert(to.clone(), away);
                }
            }
            _ => {
                for path in gone {
                    state.away.remove(&path);
                }
            }
        }
    }
}

#[async_trait]
impl CloudFiles for FakeCloud {
    async fn items(&self, folder: &Path) -> Result<Vec<CloudItem>> {
        let mut state = self.state();
        state.log.push(format!("items {}", name_of(folder)));
        if state.items_fail {
            return Err(Error::unreachable("the service cannot say what is here"));
        }
        Self::follow_stand_ins(&mut state, folder);
        let mut items = Vec::new();
        for entry in std::fs::read_dir(folder).map_err(Error::from_io)? {
            let entry = entry.map_err(Error::from_io)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().map_err(Error::from_io)?;
            let item = match stand_in_for(&name) {
                Some(real) if meta.is_file() => {
                    let path = folder.join(real);
                    if state.unknown.contains(&path) {
                        continue;
                    }
                    let Some(away) = state.away.get(&path) else {
                        continue;
                    };
                    CloudItem {
                        name: real.to_owned(),
                        size: Some(away.bytes.len() as u64),
                        modified: Some(millis(away.modified)),
                        content: CloudContent::NotDownloaded,
                        uploaded: true,
                        ..CloudItem::default()
                    }
                }
                _ => {
                    let path = folder.join(&name);
                    CloudItem {
                        is_folder: meta.is_dir(),
                        size: meta.is_file().then_some(meta.len()),
                        modified: meta.modified().ok().map(millis),
                        content: CloudContent::Here,
                        uploaded: !state.not_uploaded.contains(&path),
                        conflicts: state
                            .versions
                            .get(&path)
                            .map(|held| held.iter().map(|(version, _)| version.clone()).collect())
                            .unwrap_or_default(),
                        name,
                        ..CloudItem::default()
                    }
                }
            };
            items.push(item);
        }
        Ok(items)
    }

    async fn item(&self, path: &Path) -> Result<Option<CloudItem>> {
        let Some(folder) = path.parent() else {
            return Ok(None);
        };
        let name = name_of(path);
        Ok(self
            .items(folder)
            .await?
            .into_iter()
            .find(|item| item.name == name))
    }

    async fn begin(
        &self,
        intent: CloudIntent,
        path: &Path,
        other: Option<&Path>,
    ) -> Result<Box<dyn Send + Sync>> {
        let mut state = self.state();
        let line = match (intent, other) {
            (CloudIntent::Read, _) => format!("read {}", name_of(path)),
            (CloudIntent::Write, _) => format!("write {}", name_of(path)),
            (CloudIntent::Delete, _) => format!("delete {}", name_of(path)),
            (_, Some(to)) => format!("move {} -> {}", name_of(path), name_of(to)),
            (_, None) => format!("move {}", name_of(path)),
        };
        if intent == CloudIntent::Read {
            Self::bring_down(&mut state, path)?;
        }
        state.log.push(line.clone());
        state.open += 1;
        Ok(Box::new(Access {
            state: Arc::clone(&self.state),
            line,
            moving: match (intent, other) {
                (CloudIntent::Move, Some(to)) => Some((path.to_owned(), to.to_owned())),
                _ => None,
            },
        }))
    }

    async fn start_download(&self, path: &Path) -> Result<()> {
        let mut state = self.state();
        if !state.away.contains_key(path) && !path.exists() {
            return Err(Error::not_found("nothing by that name is in the cloud"));
        }
        Self::bring_down(&mut state, path)
    }

    async fn evict(&self, path: &Path) -> Result<()> {
        if self.state().not_uploaded.contains(path) {
            return Err(Error::conflict(
                "it has changes that have not been uploaded",
            ));
        }
        if !path.is_file() {
            return Err(Error::not_found("no file by that name is on the device"));
        }
        self.evict_now(path)
            .map_err(|error| Error::unreachable(error.to_string()))?;
        self.state().log.push(format!("evict {}", name_of(path)));
        Ok(())
    }

    async fn keep_version(&self, path: &Path, version: &str, save_as: &Path) -> Result<()> {
        let mut state = self.state();
        state.log.push(format!(
            "keep {} of {} as {}",
            version,
            name_of(path),
            name_of(save_as)
        ));
        if state.offline {
            return Err(Error::unreachable("the version is in the cloud"));
        }
        let held = state.versions.entry(path.to_owned()).or_default();
        let Some(at) = held.iter().position(|(held, _)| held.id == version) else {
            return Err(Error::not_found("that version has gone"));
        };
        let (kept, bytes) = held.remove(at);
        let modified = kept.modified.map_or_else(SystemTime::now, system_time);
        write_with_time(save_as, &bytes, modified)
    }
}
