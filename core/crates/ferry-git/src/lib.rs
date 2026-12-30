//! Git working copies, the one-button Sync, and the GitHub client
//! (SPEC §11).
//!
//! A repository is a folder on the device. This crate knows the folder and
//! its remote; which location it is, whose token it uses and when it syncs
//! by itself are `ferry-ffi`'s, with the database.
//!
//! # Rules this crate keeps
//!
//! * **Nothing is ever force-pushed.** No refspec here begins with `+`
//!   but the one that updates what Ferry knows of the remote. If the
//!   remote has moved, local commits are put on top of it; if that
//!   conflicts, nothing has been touched, and the one safe exit is
//!   offered: push to a new branch.
//! * **Nothing committed or edited is ever lost.** A file is replaced only
//!   by a rename, after it was seen to hold what a commit holds. A move of
//!   the working copy writes down where it is going first, so one that was
//!   cut off is finished by the next call ([`Repo`]).
//! * **HTTPS only.** libgit2 is built without TLS and without SSH; its
//!   HTTP is carried by the client the other stores use (`transport`).
//! * **A token is in memory while it is used and nowhere else**: not in an
//!   address, not in `.git/config`, not in an error.
//!
//! Every function that is not `async` blocks. Call it from a blocking
//! thread.

// Tests may unwrap; code a user can reach may not (SPEC §22.4).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod address;
mod branches;
mod discard;
mod error;
pub mod github;
mod given_back;
mod history;
#[cfg(all(test, unix))]
mod local_tests;
mod net;
mod place;
mod repo;
mod setup;
mod spot;
mod status;
mod sync;
mod transport;

pub use address::{Address, ParsedAddress};
pub use branches::Branch;
pub use discard::{DiscardPreview, Discarded};
pub use error::{Error, Kind, Result};
pub use given_back::GivenBack;
pub use history::{
    Commit, DiffFile, FileDiff, FileDiffState, History, Hunk, Line, LineKind, Scope,
};
pub use net::{
    CloneOptions, Credentials, Net, Phase, Progress, Watcher, clone, mark_of, sweep_clones, unmark,
};
pub use repo::{Changing, Found, Identity, Lock, Repo, UNMARKED, find, inspect};
pub use status::{Change, ChangeKind, Mark, Situation, Status};
pub use sync::{Conflict, Message, Outcome, PullMode, Report, SyncRequest};
