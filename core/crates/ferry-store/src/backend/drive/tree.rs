//! What the store remembers between requests: which folder a path is, and
//! which path an ID is (ARCHITECTURE §7.5: paths are resolved through a
//! cached tree).
//!
//! Drive knows files by ID and Ferry asks by path. Resolving a path costs
//! one request per folder on the way down, so folders are remembered. Only
//! *folders* are trusted from memory, and only for a while
//! ([`DriveConfig::folder_cache`](super::DriveConfig::folder_cache)): the
//! last step of a path, the file itself, is always asked for afresh, because
//! the engine re-reads a file's details just before replacing it and must
//! see the truth (SPEC §6.6 step 5).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::OwnedMutexGuard;
use tokio::time::Instant;

use crate::path::RelPath;

#[derive(Debug)]
struct Folder {
    id: String,
    seen: Instant,
}

/// The remembered part of one location's tree.
#[derive(Debug)]
pub(crate) struct Tree {
    ttl: Duration,
    /// Folder path to folder ID.
    folders: HashMap<RelPath, Folder>,
    /// Item ID to the path it was last seen at, files included: the change
    /// feed names parents by ID, and says where a renamed item *is*, never
    /// where it was.
    paths: HashMap<String, RelPath>,
}

impl Tree {
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            folders: HashMap::new(),
            paths: HashMap::new(),
        }
    }

    /// The ID of the folder at `path`, if it was seen recently enough.
    pub(crate) fn folder(&self, path: &RelPath) -> Option<String> {
        let folder = self.folders.get(path)?;
        (folder.seen.elapsed() <= self.ttl).then(|| folder.id.clone())
    }

    /// Remembers that the folder at `path` is `id`.
    pub(crate) fn note_folder(&mut self, path: &RelPath, id: &str) {
        if !self.ttl.is_zero() {
            self.folders.insert(
                path.clone(),
                Folder {
                    id: id.to_owned(),
                    seen: Instant::now(),
                },
            );
        }
        self.note_path(id, path);
    }

    /// Remembers that the item `id` is at `path`.
    pub(crate) fn note_path(&mut self, id: &str, path: &RelPath) {
        if self.paths.get(id) != Some(path) {
            self.paths.insert(id.to_owned(), path.clone());
        }
    }

    /// Where the item `id` was last seen.
    pub(crate) fn path_of(&self, id: &str) -> Option<RelPath> {
        self.paths.get(id).cloned()
    }

    /// Forgets `path` and everything below it: it was renamed, moved or
    /// deleted, and whatever was known beneath it is known no longer.
    pub(crate) fn forget(&mut self, path: &RelPath) {
        if path.is_root() {
            self.folders.clear();
            self.paths.clear();
            return;
        }
        self.folders.retain(|known, _| !known.starts_with(path));
        self.paths.retain(|_, known| !known.starts_with(path));
    }
}

/// One lock per path, so that two writes to one new path in this process
/// do not both find it absent and both create it. Drive would keep both
/// (SPEC §8.5: it allows duplicate names).
#[derive(Debug, Default)]
pub(crate) struct PathLocks {
    held: Mutex<HashMap<RelPath, Arc<tokio::sync::Mutex<()>>>>,
}

/// Holds a path. Dropping it lets the next writer in.
#[derive(Debug)]
pub(crate) struct PathGuard<'a> {
    locks: &'a PathLocks,
    path: RelPath,
    guard: Option<OwnedMutexGuard<()>>,
}

impl PathLocks {
    /// Waits for `path` to be free and holds it.
    pub(crate) async fn hold(&self, path: &RelPath) -> PathGuard<'_> {
        let lock = Arc::clone(
            self.held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(path.clone())
                .or_default(),
        );
        let guard = lock.lock_owned().await;
        PathGuard {
            locks: self,
            path: path.clone(),
            guard: Some(guard),
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

impl Drop for PathGuard<'_> {
    fn drop(&mut self) {
        let mut held = self
            .locks
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // Release first, then drop the entry unless someone is waiting on
        // it (they hold a clone of the Arc).
        self.guard = None;
        if held
            .get(&self.path)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            held.remove(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn p(path: &str) -> RelPath {
        RelPath::new(path).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn folders_are_remembered_for_a_while() {
        let mut tree = Tree::new(Duration::from_secs(60));
        tree.note_folder(&p("a/b"), "id-b");
        assert_eq!(tree.folder(&p("a/b")).as_deref(), Some("id-b"));
        assert_eq!(tree.folder(&p("a")), None);
        assert_eq!(tree.path_of("id-b"), Some(p("a/b")));
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(tree.folder(&p("a/b")), None, "too old to trust");
        // Where an ID was last seen does not age: it is a hint for the
        // change feed, not an answer anyone acts on.
        assert_eq!(tree.path_of("id-b"), Some(p("a/b")));
    }

    #[tokio::test(start_paused = true)]
    async fn no_ttl_means_no_folder_memory() {
        let mut tree = Tree::new(Duration::ZERO);
        tree.note_folder(&p("a"), "id-a");
        assert_eq!(tree.folder(&p("a")), None);
        assert_eq!(tree.path_of("id-a"), Some(p("a")));
    }

    #[tokio::test]
    async fn forgetting_takes_the_subtree_and_nothing_else() {
        let mut tree = Tree::new(Duration::from_secs(60));
        tree.note_folder(&p("a"), "a");
        tree.note_folder(&p("a/b"), "b");
        tree.note_folder(&p("ab"), "ab");
        tree.note_path("f", &p("a/b/file"));
        tree.forget(&p("a"));
        assert_eq!(tree.folder(&p("a")), None);
        assert_eq!(tree.folder(&p("a/b")), None);
        assert_eq!(tree.path_of("f"), None);
        assert_eq!(tree.folder(&p("ab")).as_deref(), Some("ab"));
        tree.forget(&RelPath::root());
        assert_eq!(tree.folder(&p("ab")), None);
    }

    #[tokio::test]
    async fn one_writer_per_path_and_no_leftovers() {
        let locks = Arc::new(PathLocks::default());
        let first = locks.hold(&p("x")).await;
        let other = locks.hold(&p("y")).await;
        assert_eq!(locks.len(), 2);
        let waiting = {
            let locks = Arc::clone(&locks);
            tokio::spawn(async move {
                let _held = locks.hold(&p("x")).await;
            })
        };
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished(), "the second writer waits");
        drop(first);
        waiting.await.unwrap();
        drop(other);
        assert_eq!(locks.len(), 0, "no lock outlives its holders");
    }
}
