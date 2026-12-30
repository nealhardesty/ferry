//! What this crate is given by whoever owns it.
//!
//! `ferry-ops` never opens a connection, never unlocks a vault and never
//! learns what kind of store it is talking to. `ferry-ffi` hands it a
//! [`Stores`] that turns a location's row ID into a ready
//! [`Store`](ferry_store::Store), layers and all (ARCHITECTURE §6.4).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use ferry_db::LocationId;
use ferry_store::{Error, RelPath, Result, Store, Timestamp, async_trait};

/// Opens the store behind a location.
///
/// Implemented by `ferry-ffi`, which knows about connections, credentials
/// and vaults. An implementation returns the same shared store for the same
/// location, so the concurrency limit of its connection holds across jobs.
#[async_trait]
pub trait Stores: Send + Sync + 'static {
    /// The store for a location, wrapped in its layers.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that does not exist; `Locked` for a vault
    /// that is locked; `Auth` or `Unreachable` when the connection cannot
    /// be made.
    async fn store(&self, location: LocationId) -> Result<Arc<dyn Store>>;

    /// Where a file of this location is on the device's own file system,
    /// when it is there at all and other code may open it directly.
    ///
    /// Device files open in place (SPEC §17.1): a viewer is handed this path
    /// and nothing is copied. The default is `None`, which makes every open
    /// a download to a working copy.
    fn local_path(&self, location: LocationId, path: &RelPath) -> Option<PathBuf> {
        let _ = (location, path);
        None
    }

    /// Whether the names of this location's files must never be written
    /// to disk in the clear: the inside of a vault (SPEC §10.5).
    ///
    /// A job that reads from or writes to such a location keeps its paths
    /// in memory and stores a row without them, so it cannot be resumed by
    /// a later launch. The default is `false`.
    fn keeps_names_private(&self, location: LocationId) -> bool {
        let _ = location;
        false
    }

    /// Whether reading this location's files uses the network: a server,
    /// or a vault kept on one. What a folder iCloud keeps moves is the
    /// system's to manage, and does not count. The default is `false`.
    fn uses_network(&self, location: LocationId) -> bool {
        let _ = location;
        false
    }

    /// Told that an operation changed what is in a folder, or below it
    /// when `below` is set: before the event goes out, and before the job
    /// that did it is reported finished.
    ///
    /// For an owner that keeps listings of its own (`ferry-ffi` keeps a
    /// vault's in memory, since they may not be written down): it drops
    /// them here, so that a list asked for the moment a job ends is not
    /// answered with what was there before. The default does nothing.
    fn folder_changed(&self, location: LocationId, path: &str, below: bool) {
        let _ = (location, path, below);
    }

    /// Told that an operation renamed or moved an item, with everything
    /// below it. `favourites`: some of them changed with it, so that a list
    /// on screen has to be read again. The default does nothing.
    fn item_moved(&self, from: (LocationId, &str), to: (LocationId, &str), favourites: bool) {
        let _ = (from, to, favourites);
    }

    /// Told that an operation deleted an item, with everything below it.
    /// The default does nothing.
    fn item_deleted(&self, location: LocationId, path: &str, favourites: bool) {
        let _ = (location, path, favourites);
    }
}

/// A fixed table of stores. For the command-line tool and for tests.
#[derive(Default)]
pub struct StoreMap {
    stores: RwLock<HashMap<LocationId, Entry>>,
    private: RwLock<Vec<LocationId>>,
    remote: RwLock<Vec<LocationId>>,
}

struct Entry {
    store: Arc<dyn Store>,
    local_root: Option<PathBuf>,
}

impl StoreMap {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces the store of a location.
    pub fn insert(&self, location: LocationId, store: Arc<dyn Store>) {
        self.put(location, store, None);
    }

    /// Adds a store whose files are also plain files under `root`, so they
    /// open in place.
    pub fn insert_local(&self, location: LocationId, store: Arc<dyn Store>, root: PathBuf) {
        self.put(location, store, Some(root));
    }

    /// Says that a location's file names are never to be stored in the
    /// clear, as the inside of a vault's are (SPEC §10.5).
    pub fn keep_names_private(&self, location: LocationId) {
        self.private
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(location);
    }

    /// Says that a location's files are reached over the network.
    pub fn on_the_network(&self, location: LocationId) {
        self.remote
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push(location);
    }

    /// Forgets a location.
    pub fn remove(&self, location: LocationId) {
        self.stores
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&location);
    }

    fn put(&self, location: LocationId, store: Arc<dyn Store>, local_root: Option<PathBuf>) {
        self.stores
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(location, Entry { store, local_root });
    }
}

impl std::fmt::Debug for StoreMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stores = self.stores.read().unwrap_or_else(PoisonError::into_inner);
        f.debug_struct("StoreMap")
            .field("locations", &stores.len())
            .finish()
    }
}

#[async_trait]
impl Stores for StoreMap {
    async fn store(&self, location: LocationId) -> Result<Arc<dyn Store>> {
        self.stores
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&location)
            .map(|entry| Arc::clone(&entry.store))
            .ok_or_else(|| Error::not_found(format!("no store for location {location}")))
    }

    fn local_path(&self, location: LocationId, path: &RelPath) -> Option<PathBuf> {
        let stores = self.stores.read().unwrap_or_else(PoisonError::into_inner);
        let root = stores.get(&location)?.local_root.as_ref()?;
        let mut local = root.clone();
        for segment in path.segments() {
            local.push(segment);
        }
        Some(local)
    }

    fn uses_network(&self, location: LocationId) -> bool {
        self.remote
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&location)
    }

    fn keeps_names_private(&self, location: LocationId) -> bool {
        self.private
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(&location)
    }
}

/// The time, as the database wants it. `ferry-db` has no clock
/// (ARCHITECTURE §8), so this crate is handed one and tests can hold it
/// still.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system clock.
#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(|| Timestamp::now().as_millis())
}
