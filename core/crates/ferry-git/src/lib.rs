//! Git working copies, the one-button Sync, and the GitHub client
//! (SPEC §11).
//!
//! A repository is a device location with a row in the `repo` table, so
//! Browse, the editor and other apps can all use it like any folder.
//!
//! # Rules this crate keeps
//!
//! * **Nothing is ever force-pushed.** If the remote has moved, local
//!   commits are rebased on top; if that conflicts, the rebase is undone
//!   and the one safe exit is offered: push to a new branch.
//! * HTTPS only in version 1.0. SSH needs two more C libraries
//!   cross-compiled for both platforms and follows later.
//! * Credentials are asked for through libgit2's callback and answered from
//!   the platform's secret store at that moment.
//!
//! Arrives in phase 5. The first task of that phase is building libgit2
//! with TLS for both platforms, before any feature work (ROADMAP §3, V-13).

// Named so the dependency graph in ARCHITECTURE §4 is real from the first
// commit, before there is an API to call.
use ferry_db as _;
