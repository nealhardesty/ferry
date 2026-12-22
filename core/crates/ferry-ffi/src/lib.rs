//! The boundary: the only crate the apps link.
//!
//! `ferry-ffi` owns the runtime and exposes the whole core as a few dozen
//! coarse calls ("list this folder", "plan this sync", "run this plan"),
//! with progress reported as one stream of typed events. UniFFI generates
//! its Swift and Kotlin forms; the command-line tool uses the same calls
//! directly (ARCHITECTURE §9).
//!
//! # Rules of the boundary
//!
//! * Every call is asynchronous. The interface thread is never blocked.
//! * Records are plain values. Nothing on the app side holds a pointer into
//!   core state except opaque handles.
//! * File content does not cross the boundary: the core reads and writes
//!   files by path. The exception is small reads under 1 MB, for the editor
//!   and previews.
//! * Long lists are paged. Errors arrive as one typed error.
//! * Secrets cross only at the moment of use and are never returned to the
//!   app once stored, apart from share passwords.
//! * The app and the core are always built from the same commit, so the
//!   boundary carries no version negotiation.
//!
//! The core cannot reach the Keychain, picked folders, system transfer
//! sessions or network state by itself. The app supplies each as an object
//! the core calls back into (ARCHITECTURE §9.3).
//!
//! # How to add to the boundary
//!
//! The five patterns every call follows are each shown once, in the module
//! that owns them. Copy the pattern; do not invent a sixth.
//!
//! | Pattern | Where | In one line |
//! |---|---|---|
//! | An async call | [`Core`] | `#[uniffi::export] async fn`, with the work moved onto the core's runtime by [`runtime::run`] |
//! | The typed error | [`FerryError`] | One variant per kind of ARCHITECTURE §5.1; every exported call returns `Result<_, FerryError>` |
//! | The event stream | [`events`] | The app hands over one [`EventListener`]; the core calls it from its own threads |
//! | A cancellable run | [`job`] | Return an object with `cancel()` and an async `wait()`; build it on [`job::Job`] |
//! | A service the app provides | [`services`] | An `#[async_trait]` trait exported with `#[uniffi::export(foreign)]` |
//!
//! # Unsafe code
//!
//! The workspace forbids `unsafe`. This crate alone relaxes that, and only
//! for what the UniFFI macros generate (ARCHITECTURE §4.1): no `unsafe` is
//! written by hand here, and `tests/boundary_rules.rs` fails if any appears.

// The UniFFI macros expand to `extern "C"` functions in every module that
// exports something, so the allowance has to be crate-wide.
#![allow(unsafe_code)]
// Tests may unwrap; code a user can reach may not (SPEC §22.4).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod build_info;
mod core;
mod diagnostics;
mod error;
pub mod events;
pub mod job;
pub mod runtime;
pub mod services;

pub use crate::build_info::{BuildInfo, build_info};
pub use crate::core::{Core, CoreConfig, DeviceEnvironment, NetworkKind};
pub use crate::diagnostics::{
    SelfTestCheck, SelfTestOptions, SelfTestReport, SelfTestRun, SelfTestStep,
};
pub use crate::error::{ErrorDetail, ErrorKind, FerryError};
pub use crate::events::{Event, EventListener, EventSubscription};
pub use crate::services::{PlatformEntry, PlatformStore, SecretStore, Services};

// The crates below are the core. They are named here so the dependency
// graph in ARCHITECTURE §4 is real from the first commit, before any of
// them has an API this crate calls.
use ferry_db as _;
use ferry_engine as _;
use ferry_git as _;
use ferry_ops as _;
use ferry_serve as _;
use ferry_store as _;
use ferry_vault as _;

uniffi::setup_scaffolding!();
