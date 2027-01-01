//! What `ferry` and its daemon say to each other (ARCHITECTURE §15.3).
//!
//! Frames with a length in front and JSON inside, over a Unix socket that
//! only its owner can reach. This crate has the messages ([`message`]), the
//! picture of every sync that a screen shows ([`state`]), the framing
//! ([`frame`]), the socket itself ([`socket`]) and the calling side
//! ([`client`]).
//!
//! **No core type is here**, so that the screen, which sees this crate and
//! nothing else of Ferry, can decide nothing. The messages are not part of
//! the public surface (SPEC §28.13): both ends are always the same version,
//! and [`message::ToDaemon::Hello`] is how they find out when they are not.

// The lints are relaxed for tests only: a test may unwrap.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod client;
pub mod frame;
pub mod message;
pub mod socket;
pub mod state;

pub use client::{ConnectError, Connection, connect};
pub use frame::{MAX_FRAME, PIECE, WireError};
pub use message::{Bytes, CallRequest, DaemonInfo, FromDaemon, Hidden, PROTOCOL, ToDaemon};
pub use state::State;
