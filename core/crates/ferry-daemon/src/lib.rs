//! The process that has the data folder open (ARCHITECTURE §15).
//!
//! * [`lock`]: one process at a time, whether it is a daemon or a command.
//!
//! Nothing in the core knows that it runs in a daemon.

// The lints are relaxed for tests only: a test may unwrap.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod lock;

/// The time now, in Unix milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}
