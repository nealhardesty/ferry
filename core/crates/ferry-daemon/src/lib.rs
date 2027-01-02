//! The process that has the data folder open (ARCHITECTURE §15).
//!
//! * [`lock`]: one process at a time, whether it is a daemon or a command.
//! * [`server`]: the daemon's end of the socket. It carries out commands
//!   by handing each to [`server::Commands`], which the tool implements
//!   with the same functions that run without a daemon.
//! * [`call`]: one such command's output, questions and input.
//! * [`state`]: how every sync is, made from the core's events.
//! * [`by_itself`]: runs the syncs when they are due, with nobody there.
//! * [`folders`]: being told of changes in this computer's folders.
//! * [`system`]: what differs by system.
//!
//! Nothing in the core knows that it runs in a daemon.

// The lints are relaxed for tests only: a test may unwrap.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod by_itself;
pub mod call;
pub mod folders;
pub mod lock;
mod outbox;
pub mod server;
pub mod service;
pub mod state;
pub mod system;
pub mod tools;

/// The time now, in Unix milliseconds.
#[must_use]
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}
