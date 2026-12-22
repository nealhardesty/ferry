//! What the apps provide (ARCHITECTURE §9.3).
//!
//! The core cannot reach the Keychain, picked folders, system transfer
//! sessions or network state by itself. The app supplies each as an object
//! the core calls back into. Each service is a trait here, implemented in
//! Swift and in Kotlin; the command-line tool and the tests implement the
//! same traits in Rust.
//!
//! # The pattern
//!
//! ```ignore
//! #[uniffi::export(foreign)]          // outside
//! #[async_trait::async_trait]         // inside
//! pub trait Thing: Send + Sync {
//!     async fn act(&self, name: String) -> Result<String, FerryError>;
//! }
//! ```
//!
//! * Arguments are owned values: a foreign implementation cannot borrow.
//! * Every method returns `Result<_, FerryError>`. A Swift implementation
//!   `throws`; if it throws anything that is not a `FerryError`, the core
//!   sees `Internal` with code `app.service.unexpected` instead of a crash.
//! * Methods are `async`: the core awaits the app's `async` implementation
//!   without holding a thread.
//!
//! Present today: the secret store, and the proof that a whole store can be
//! written by the app ([`PlatformStore`]). Folder access, system transfers
//! and the announcer arrive with the work that needs them. The environment
//! is not a trait: the app pushes it (see
//! [`Core::report_environment`](crate::Core::report_environment)).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::FerryError;

/// Secrets by name, in the Keychain or Keystore (SPEC §14.2).
///
/// Names are chosen by the core and are stable: `connection.<id>.password`.
/// Values are opaque text. A secret crosses the boundary only at the moment
/// of use and is never logged.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait SecretStore: Send + Sync {
    /// The secret called `name`, or `None` when there is none.
    async fn get(&self, name: String) -> Result<Option<String>, FerryError>;
    /// Stores `value` as `name`, replacing what was there.
    async fn set(&self, name: String, value: String) -> Result<(), FerryError>;
    /// Removes `name`. Removing what is not there is not an error.
    async fn delete(&self, name: String) -> Result<(), FerryError>;
}

/// One entry in a folder of an app-provided store.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlatformEntry {
    /// The name within its folder.
    pub name: String,
    /// Whether it is a folder.
    pub is_folder: bool,
    /// Size in bytes, when the store knows it.
    pub size: Option<u64>,
    /// Modified time in milliseconds since 1970, when the store knows it.
    pub modified_ms: Option<i64>,
}

/// A whole store implemented by the app, presented to the core through the
/// storage interface: iCloud Drive today (ARCHITECTURE §7.2).
///
/// This trait is the proof that the shape works, with the one operation
/// needed to show it. It grows to the full set of ARCHITECTURE §6.1 when
/// the iCloud Drive backend is built (ROADMAP §2, phase 2).
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait PlatformStore: Send + Sync {
    /// The store's stable identifier, such as `icloud`.
    fn id(&self) -> String;
    /// The entries of the folder at `path`. The root is the empty string;
    /// parts are separated by `/`.
    async fn list(&self, path: String) -> Result<Vec<PlatformEntry>, FerryError>;
}

/// Everything the app hands the core when it starts it.
#[derive(Clone, uniffi::Record)]
pub struct Services {
    /// Secrets, in the Keychain or Keystore.
    pub secrets: Arc<dyn SecretStore>,
    /// Stores the app implements itself. May be empty.
    pub platform_stores: Vec<Arc<dyn PlatformStore>>,
}

impl fmt::Debug for Services {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stores: Vec<String> = self.platform_stores.iter().map(|s| s.id()).collect();
        f.debug_struct("Services")
            .field("platform_stores", &stores)
            .finish_non_exhaustive()
    }
}

impl Services {
    /// Services that keep everything in memory and provide no stores: for
    /// tests, and for the command-line tool until it has a keyring.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            secrets: Arc::new(MemorySecretStore::default()),
            platform_stores: Vec::new(),
        }
    }
}

/// A secret store that forgets everything when the process ends.
#[derive(Default)]
pub struct MemorySecretStore {
    secrets: Mutex<BTreeMap<String, String>>,
}

impl fmt::Debug for MemorySecretStore {
    /// Never prints a value.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self
            .secrets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        write!(f, "MemorySecretStore({count} secrets)")
    }
}

#[async_trait::async_trait]
impl SecretStore for MemorySecretStore {
    async fn get(&self, name: String) -> Result<Option<String>, FerryError> {
        let secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(secrets.get(&name).cloned())
    }

    async fn set(&self, name: String, value: String) -> Result<(), FerryError> {
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        secrets.insert(name, value);
        Ok(())
    }

    async fn delete(&self, name: String) -> Result<(), FerryError> {
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        secrets.remove(&name);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime;

    #[test]
    fn the_memory_store_keeps_replaces_and_forgets() {
        let store = MemorySecretStore::default();
        let result = runtime::block_on(async {
            assert_eq!(store.get("a".into()).await?, None);
            store.set("a".into(), "one".into()).await?;
            store.set("a".into(), "two".into()).await?;
            assert_eq!(store.get("a".into()).await?.as_deref(), Some("two"));
            store.delete("a".into()).await?;
            store.delete("a".into()).await?;
            store.get("a".into()).await
        });
        assert_eq!(result, Ok(None));
    }

    #[test]
    fn debug_output_never_shows_a_secret() {
        let store = MemorySecretStore::default();
        let set = runtime::block_on(store.set("name".into(), "hunter2".into()));
        assert!(set.is_ok());
        let shown = format!("{store:?} {:?}", Services::in_memory());
        assert!(!shown.contains("hunter2"));
    }
}
