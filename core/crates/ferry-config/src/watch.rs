//! Being told that the setup file changed.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use notify::event::{AccessKind, AccessMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::Notify;

use crate::file::behind_links;

/// Told or not, the file is looked at this often: one look at the clock a
/// minute is what an idle daemon may do (SPEC §28.3).
const LOOK: Duration = Duration::from_secs(60);

/// Watches the folder the setup file is in, and the one it is a link into.
/// A hint and no more: whoever waits compares the file afterwards.
///
/// The system is asked on a thread of its own: it may take long to answer,
/// and nobody waits for that.
pub struct Watch {
    told: Arc<Notify>,
    /// Asks for another look at the folders. The thread ends with it.
    look: Sender<()>,
}

impl Watch {
    /// Begins to watch. A system that cannot is no failure: then the file is
    /// looked at once a minute.
    #[must_use]
    pub fn new(file: &Path) -> Self {
        let told = Arc::new(Notify::new());
        let (look, looks) = channel();
        let (file, tell) = (file.to_owned(), Arc::clone(&told));
        // Without the thread there are no hints.
        let _ = std::thread::Builder::new()
            .name("setup-watch".to_owned())
            .spawn(move || {
                let names = Arc::new(Mutex::new(BTreeSet::new()));
                let (hint, wanted) = (Arc::clone(&tell), Arc::clone(&names));
                let Ok(mut watcher) = notify::recommended_watcher(move |event| {
                    let wanted = wanted.lock().unwrap_or_else(PoisonError::into_inner);
                    if matters(&event, &wanted) {
                        hint.notify_one();
                    }
                }) else {
                    return;
                };
                let mut watched = BTreeSet::new();
                while looks.recv().is_ok() {
                    *names.lock().unwrap_or_else(PoisonError::into_inner) =
                        [&file, &behind_links(&file)]
                            .iter()
                            .filter_map(|file| file.file_name().map(OsString::from))
                            .collect();
                    if look_around(&mut watcher, &file, &mut watched) {
                        // It may have changed before it was watched.
                        tell.notify_one();
                    }
                }
            });
        Self { told, look }
    }

    /// Waits until something happened near the file, or a minute has passed.
    pub async fn changed(&mut self) {
        let _ = self.look.send(());
        let _ = tokio::time::timeout(LOOK, self.told.notified()).await;
    }
}

/// Whether an event may mean that the file changed. Linux tells of a file
/// that was only opened, too: whoever looked at the file because of that
/// would be told again, without an end. And other files may be beside it, a
/// whole data folder of them.
fn matters(event: &notify::Result<Event>, names: &BTreeSet<OsString>) -> bool {
    let Ok(event) = event else {
        return true;
    };
    let only_read = matches!(event.kind, EventKind::Access(access)
        if access != AccessKind::Close(AccessMode::Write));
    let ours = |path: &PathBuf| path.file_name().is_some_and(|name| names.contains(name));
    !only_read && (event.need_rescan() || event.paths.is_empty() || event.paths.iter().any(ours))
}

/// Watches the folders that matter now: they can come and go, and a link can
/// be turned. Whether there is a new one among them.
fn look_around(
    watcher: &mut RecommendedWatcher,
    file: &Path,
    watched: &mut BTreeSet<PathBuf>,
) -> bool {
    let wanted: BTreeSet<PathBuf> = [file.to_owned(), behind_links(file)]
        .iter()
        .filter_map(|file| std::fs::canonicalize(file.parent()?).ok())
        .collect();
    for gone in watched.difference(&wanted) {
        let _ = watcher.unwatch(gone);
    }
    watched.retain(|folder| wanted.contains(folder));
    let mut new = false;
    for folder in wanted {
        if !watched.contains(&folder) && watcher.watch(&folder, RecursiveMode::NonRecursive).is_ok()
        {
            watched.insert(folder);
            new = true;
        }
    }
    new
}
