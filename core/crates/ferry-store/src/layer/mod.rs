//! The four layers that wrap every backend (ARCHITECTURE §6.4).
//!
//! From the outside in:
//!
//! 1. [`Names`]: rejects names the store cannot hold (SPEC §6.5). Ferry
//!    never rewrites a name to make it fit.
//! 2. [`Limit`]: a cap on parallel requests per connection, 4 by default
//!    and 2 for Google Drive.
//! 3. [`Retry`]: repeats safe operations on transient errors, with
//!    backoff. A write is repeated only when its body can be produced
//!    again.
//! 4. [`Timeout`]: fails a request after 30 seconds without progress, 60
//!    for hosts reached over Tailscale.
//!
//! The order matters. A name is refused before it costs a slot or a round
//! trip. The limit is outside the retries, so a request that is backing
//! off still holds its slot and a struggling server is not handed more
//! work. The timeout is innermost, so each attempt gets its own allowance
//! and a timeout is something the retry layer sees and repeats.
//!
//! Each layer is itself a [`Store`], written once and tested against the
//! simulated store, so a new backend gets all four for nothing:
//!
//! ```
//! use ferry_store::backend::sim::SimStore;
//! use ferry_store::layer::{self, LayerConfig};
//! use ferry_store::Store;
//! use std::sync::Arc;
//!
//! let backend: Arc<dyn Store> = Arc::new(SimStore::new());
//! // One config per connection: locations that share it share its slots.
//! let config = LayerConfig::default();
//! let photos = layer::stack(Arc::clone(&backend), &config);
//! let documents = layer::stack(backend, &config);
//! # let _ = (photos, documents);
//! ```
//!
//! [`Subtree`] is not one of the four: it presents one folder of a store
//! as a store, and goes outside the stack (SPEC §6.21). Nor is [`Watch`]:
//! it changes nothing, and tells a [`Watcher`] how each request ended, which
//! is how a connection's state follows real use (SPEC §8.10).

mod limit;
mod names;
mod retry;
mod subtree;
mod timeout;
mod watch;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use crate::ability::NameRules;
use crate::store::Store;

pub use limit::{ConcurrencyLimit, Limit, STALL};
pub use names::Names;
pub use retry::{Retry, RetryPolicy};
pub use subtree::Subtree;
pub use timeout::Timeout;
#[cfg(feature = "ssh")]
pub(crate) use timeout::still_moving;
pub use watch::{Watch, Watcher};

/// How the four layers are set for one connection (ARCHITECTURE §6.4).
///
/// Cloning a config shares its [`ConcurrencyLimit`]: every location stacked
/// from clones of one config draws on the same slots, which is what "per
/// connection" means.
#[derive(Clone, Debug)]
pub struct LayerConfig {
    /// The name rules to enforce. `None` takes them from the store's
    /// declared abilities.
    pub names: Option<NameRules>,
    /// The cap on parallel requests.
    pub concurrency: ConcurrencyLimit,
    /// When and how often to try again.
    pub retry: RetryPolicy,
    /// How long a request may go without progress.
    pub timeout: Duration,
}

impl LayerConfig {
    /// ARCHITECTURE §6.4: four parallel requests.
    pub const DEFAULT_CONCURRENCY: usize = 4;
    /// ARCHITECTURE §6.4: two parallel requests for Google Drive.
    pub const DRIVE_CONCURRENCY: usize = 2;
    /// ARCHITECTURE §6.4: thirty seconds without progress.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
    /// ARCHITECTURE §6.4: sixty seconds for hosts reached over Tailscale.
    pub const TAILSCALE_TIMEOUT: Duration = Duration::from_secs(60);

    /// The settings for Google Drive: two parallel requests.
    #[must_use]
    pub fn drive() -> Self {
        Self::default().with_concurrency(Self::DRIVE_CONCURRENCY)
    }

    /// The settings for a host reached over Tailscale: a 60-second
    /// timeout.
    #[must_use]
    pub fn tailscale() -> Self {
        Self::default().with_timeout(Self::TAILSCALE_TIMEOUT)
    }

    /// These settings with a fresh limit of `permits` parallel requests.
    #[must_use]
    pub fn with_concurrency(mut self, permits: usize) -> Self {
        self.concurrency = ConcurrencyLimit::new(permits);
        self
    }

    /// These settings with a different timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// These settings with a different retry policy.
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// These settings with name rules that override the store's own.
    #[must_use]
    pub fn with_names(mut self, names: NameRules) -> Self {
        self.names = Some(names);
        self
    }
}

impl Default for LayerConfig {
    fn default() -> Self {
        Self {
            names: None,
            concurrency: ConcurrencyLimit::new(Self::DEFAULT_CONCURRENCY),
            retry: RetryPolicy::default(),
            timeout: Self::DEFAULT_TIMEOUT,
        }
    }
}

/// Wraps a backend in the four layers, in the order of ARCHITECTURE §6.4.
#[must_use]
pub fn stack(backend: Arc<dyn Store>, config: &LayerConfig) -> Arc<dyn Store> {
    let timed = Arc::new(Timeout::new(backend, config.timeout));
    let retried = Arc::new(Retry::new(timed, config.retry.clone()));
    let limited = Arc::new(Limit::new(retried, config.concurrency.clone()));
    Arc::new(Names::new(limited, config.names))
}
