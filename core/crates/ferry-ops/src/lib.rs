//! File operations done by hand: copy, move, delete, archive, search,
//! thumbnails, and the transfer queue they all run through (SPEC §9).
//!
//! # Rules this crate keeps
//!
//! * Copying across stores streams through the device in 1 MB pieces, so
//!   memory use does not grow with file size.
//! * A move across stores deletes each source file only after its copy is
//!   verified.
//! * Opening a remote file makes a working copy; saving uploads it with a
//!   precondition on the version that was downloaded, so a change made
//!   elsewhere in the meantime is never silently overwritten.
//! * Deleting by hand is permanent after a confirmation. Sync deletions are
//!   different and always go to the sync's trash; those are `ferry-engine`.
//!
//! Arrives in phase 2 with the iPhone and iPad app.

// Named so the dependency graph in ARCHITECTURE §4 is real from the first
// commit, before there is an API to call.
use ferry_db as _;
use ferry_store as _;
