//! The sync engine (SPEC §5–§7, ARCHITECTURE §5).
//!
//! A sync keeps a hub folder and its targets alike. This crate is the part
//! that decides what to do and does it:
//!
//! * [`plan`] is the planner: a pure function from two listings, the
//!   snapshot and the sync's settings to a list of actions (SPEC §6.1–6.17).
//!   It reads no clock, no store and no database, so it can be tested
//!   exhaustively.
//! * [`engine`] carries a plan out (SPEC §6.6), keeps the journal that
//!   makes interruption safe, and runs the lifecycle of a run: conditions,
//!   scan, plan, guards and approval, apply, finish (SPEC §5.5).
//! * [`filter`], [`names`] and [`trigger`] are the pure pieces beside
//!   them: what is left out, what a conflict copy is called, and when a
//!   sync is due.
//!
//! The nine promises of SPEC §7 are the contract. The scenario tests in
//! `tests/scenarios.rs` check them after every run of every generated
//! history.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod engine;
pub mod error;
pub mod event;
pub mod filter;
pub mod names;
pub mod plan;
pub mod schedule;
pub mod trigger;

pub use engine::{
    Approval, BeforeFinished, Clock, ConflictChoice, CopiesReport, CreatedSync, Engine,
    EngineConfig, ExcludeReport, Handoff, HandoffClaim, HiddenNames, LeftOut, MergedEntry, Overlap,
    PairOutcome, PairPreview, PairReport, PathReport, Presence, Resumed, RunHandle, RunOptions,
    RunReport, SKIPPING_UNREADABLE, Settled, SkipRow, Stores, SyncWithSkips, SystemClock,
    move_file, overlap_of_paths,
};
pub use error::{Error, Result};
pub use event::{Event, FOLDERS_PER_EVENT};

use bytes as _;
use serde as _;
use serde_json as _;
use thiserror as _;
