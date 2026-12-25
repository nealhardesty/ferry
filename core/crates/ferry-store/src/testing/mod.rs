//! Test support for every crate that touches a store.
//!
//! * [`conformance`] is the suite a backend must pass (ARCHITECTURE §7.7).
//! * The simulated store itself is [`backend::sim`](crate::backend::sim).
//! * [`cloud`] is a cloud service over a real folder, for the device
//!   folders a service like iCloud Drive keeps (SPEC §8.2).
//!
//! This module is always compiled: nothing in it runs unless called, the
//! linker drops it from a release build that does not, and it lets
//! Diagnostics offer "test this location" on a real device one day.

pub mod cloud;
pub mod conformance;
