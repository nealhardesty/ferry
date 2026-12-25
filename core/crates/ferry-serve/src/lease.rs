//! Whether a registration is still in use, and whether it has been taken
//! back.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::time::Instant;

/// Shared between a registration and every response being sent for it.
///
/// A response marks the lease used with each chunk, so a film playing over
/// one long request does not expire under the player. Revoking the lease
/// stops those responses at their next chunk.
#[derive(Debug)]
pub(crate) struct Lease {
    epoch: Instant,
    last_used_ms: AtomicU64,
    revoked: AtomicBool,
}

impl Lease {
    /// A lease used just now.
    pub(crate) fn new() -> Self {
        Self {
            epoch: Instant::now(),
            last_used_ms: AtomicU64::new(0),
            revoked: AtomicBool::new(false),
        }
    }

    /// Marks the lease used now.
    pub(crate) fn touch(&self) {
        let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_used_ms.fetch_max(now, Ordering::Relaxed);
    }

    /// How long since it was last used.
    pub(crate) fn idle_for(&self) -> Duration {
        let last = Duration::from_millis(self.last_used_ms.load(Ordering::Relaxed));
        self.epoch.elapsed().saturating_sub(last)
    }

    /// Takes the lease back. Responses in progress end at their next chunk.
    pub(crate) fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    /// Whether it has been taken back.
    pub(crate) fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }
}
