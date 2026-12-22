//! One small web server, used three ways: web shares over HTTPS, WebDAV
//! mounts, and the loopback player that lets the system media players seek
//! inside a file on any store (SPEC §12, SPEC §9.5).
//!
//! # Rules this crate keeps
//!
//! * Nothing reachable from the network can change what is shared. Shares
//!   are managed in the app and nowhere else.
//! * Paths are resolved by the storage interface inside the share's root.
//!   Parent-folder steps are refused and links are not followed.
//! * Shared files are untrusted: in a listing share, HTML and SVG are
//!   served with a sandboxing header.
//! * An upload never replaces a file.
//! * The loopback player listens on the loopback address only, behind a
//!   random token for each session.
//!
//! The loopback player is needed from phase 2. Web shares and WebDAV arrive
//! in phase 6.

// Named so the dependency graph in ARCHITECTURE §4 is real from the first
// commit, before there is an API to call.
use ferry_db as _;
use ferry_store as _;
