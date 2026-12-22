//! Tests that span crates.
//!
//! * `tests/architecture.rs` checks the workspace against the rules in
//!   ARCHITECTURE §4: which crate may depend on which.
//! * `tests/scenarios/` arrives in phase 1: the long randomised sync runs
//!   that assert the engine's nine promises (SPEC §7), run by
//!   `make test-scenarios` and reproducible with `SEED=`.
//! * `tests/stores/` arrives in phase 1: integration tests against the
//!   containers started by `make stores-up`, run by `make test-stores`.
//!
//! This crate has no code of its own.
