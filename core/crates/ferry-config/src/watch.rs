//! Being told that the setup file changed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::Notify;

use crate::file::behind_links;

/// Told or not, the file is looked at this often: one look at the clock a
/// minute is what an idle daemon may do (SPEC §28.3).
const LOOK: Duration = Duration::from_secs(60);

/// Watches the folder the setup file is in, and the one it is a link into.
/// A hint and no more: whoever waits compares the file afterwards.
pub struct Watch {
    told: Arc<Notify>,
    file: PathBuf,
    watcher: Option<RecommendedWatcher>,
    watched: BTreeSet<PathBuf>,
}

impl Watch {
    /// Begins to watch. A system that cannot is no failure: then the file is
    /// looked at once a minute.
    #[must_use]
    pub fn new(file: &Path) -> Self {
        let told = Arc::new(Notify::new());
        let tell = Arc::clone(&told);
        let watcher = notify::recommended_watcher(move |_| tell.notify_one()).ok();
        let mut watch = Self {
            told,
            file: file.to_owned(),
            watcher,
            watched: BTreeSet::new(),
        };
        watch.look_around();
        watch
    }

    /// The folders can come and go, and a link can be turned.
    fn look_around(&mut self) {
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        let wanted: BTreeSet<PathBuf> = [self.file.clone(), behind_links(&self.file)]
            .iter()
            .filter_map(|file| std::fs::canonicalize(file.parent()?).ok())
            .collect();
        for gone in self.watched.difference(&wanted) {
            let _ = watcher.unwatch(gone);
        }
        let mut watched = BTreeSet::new();
        for folder in wanted {
            if self.watched.contains(&folder)
                || watcher.watch(&folder, RecursiveMode::NonRecursive).is_ok()
            {
                watched.insert(folder);
            }
        }
        self.watched = watched;
    }

    /// Waits until something happened near the file, or a minute has passed.
    pub async fn changed(&mut self) {
        self.look_around();
        let _ = tokio::time::timeout(LOOK, self.told.notified()).await;
    }
}
