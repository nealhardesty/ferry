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
}

/// A fixed table of stores. For the command-line tool and for tests.
#[derive(Default)]
pub struct StoreMap {
    stores: RwLock<HashMap<LocationId, Entry>>,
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
