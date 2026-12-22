//! Test support for every crate that touches a store.
//!
//! * [`conformance`] is the suite a backend must pass (ARCHITECTURE §7.7).
//! * The simulated store itself is [`backend::sim`](crate::backend::sim).
//!
//! This module is always compiled: nothing in it runs unless called, the
//! linker drops it from a release build that does not, and it lets
//! Diagnostics offer "test this location" on a real device one day.

pub mod conformance;
