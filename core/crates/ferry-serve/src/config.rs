//! The loopback player's settings.

use std::time::Duration;

/// How the loopback player behaves. [`PlayerConfig::default`] is what the
/// apps use; tests shorten the times.
///
/// None of this is a user setting (SPEC §18): the player has no switch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerConfig {
    /// A registration nobody has used or renewed for this long is gone.
    /// Every request for the file, and every chunk of a response in
    /// progress, counts as use. Default: 15 minutes.
    pub idle_lifetime: Duration,
    /// A registration is gone this long after it was made, used or not.
    /// Default: 12 hours.
    pub max_lifetime: Duration,
    /// The most registrations alive at once. One more drops the one that
    /// has gone unused longest. Default: 64.
    pub max_registrations: usize,
    /// The listener closes once there has been no registration for this
    /// long. Default: 30 seconds.
    pub stop_after_idle: Duration,
    /// The most connections served at once (SPEC §12.3). Further ones wait
    /// to be accepted. Default: 32.
    pub max_connections: usize,
    /// A connection that takes longer than this to send a request's
    /// headers is closed. It also bounds how long an idle connection is
    /// kept. Default: 15 seconds.
    pub header_read_timeout: Duration,
    /// The size of a cached block, and the unit the store is read in for
    /// small requests. Default: 256 KiB.
    pub block_size: usize,
    /// The most file content kept in memory, across every file. Zero turns
    /// the cache off. Default: 8 MiB.
    pub cache_bytes: usize,
    /// How long a file's size and modified time are trusted before the
    /// store is asked again. Default: 30 seconds.
    pub stat_ttl: Duration,
    /// How many times a response whose store read fails part-way with a
    /// retryable error is resumed from the byte it reached, before the
    /// connection is cut. Default: 2.
    pub resume_attempts: u32,
    /// The wait before each such resumption. Default: 250 ms.
    pub resume_backoff: Duration,
    /// How long responses in progress are given to finish when the
    /// listener stops. Default: 1 second.
    pub shutdown_grace: Duration,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            idle_lifetime: Duration::from_secs(15 * 60),
            max_lifetime: Duration::from_secs(12 * 60 * 60),
            max_registrations: 64,
            stop_after_idle: Duration::from_secs(30),
            max_connections: 32,
            header_read_timeout: Duration::from_secs(15),
            block_size: 256 * 1024,
            cache_bytes: 8 * 1024 * 1024,
            stat_ttl: Duration::from_secs(30),
            resume_attempts: 2,
            resume_backoff: Duration::from_millis(250),
            shutdown_grace: Duration::from_secs(1),
        }
    }
}
