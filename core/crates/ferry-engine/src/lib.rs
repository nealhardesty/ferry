//! The sync engine: planning, snapshots, conflicts, trash, the run journal
//! and triggers.
//!
//! This is the product. It does three-way sync: each side is compared with
//! its own record in a saved snapshot, never with the other side, so a
//! deletion on one side can be told from a new file on the other and the
//! two clocks never meet (SPEC §6.1).
//!
//! # The promises
//!
//! The generated tests assert these after every run (SPEC §7). Code that
//! would break one is wrong, whatever else it achieves.
//!
//! 1. Nothing is lost.
//! 2. Two-way converges.
//! 3. A second run does nothing.
//! 4. Interruption is safe.
//! 5. Mirror and add-only never change the hub.
//! 6. Add-only never deletes.
//! 7. Excluded and filtered paths are never touched.
//! 8. A first run never deletes.
//! 9. Guards hold.
//!
//! # Shape
//!
//! Planning is a pure function from two listings, a snapshot and a sync's
//! settings to a plan. It performs no I/O, which is what lets thousands of
//! generated scenarios run in seconds against the simulated store. Applying
//! a plan is the only part that touches a store, and it records each file
//! in the snapshot in the same database transaction that marks the item
//! done (SPEC §6.6).
//!
//! Nothing is implemented yet: phase 1 starts with the planner and its
//! property tests.

// Named so the dependency graph in ARCHITECTURE §4 is real from the first
// commit, before there is an API to call.
use ferry_db as _;
use ferry_store as _;
