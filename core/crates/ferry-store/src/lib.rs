//! The storage interface and every backend behind it.
//!
//! Everything else in Ferry (the sync engine, the browser, the server, the
//! vault layer) reaches files through the one interface defined here and
//! through nothing else. A *connection* is a server or account; a *location*
//! is a connection plus a root path (ARCHITECTURE §6).
//!
//! # What belongs here
//!
//! * The `Store` interface: `list`, `walk`, `stat`, `read`, `write`,
//!   `create_dir`, `delete`, `rename`, `copy`, `set_modified`, `changes`,
//!   `usage`, `probe`, and the `Entry` record they all return.
//! * The abilities each store declares. The engine chooses its method from
//!   these flags and never from a store's name.
//! * The four layers that wrap every backend, outermost first: name rules,
//!   concurrency limit, retry, timeout.
//! * The backends: device folders, SMB, S3, Google Drive (phase 1), WebDAV
//!   (phase 3), and the in-memory simulated store the tests are built on
//!   (ARCHITECTURE §13).
//!
//! # What does not
//!
//! * Sync decisions. Those are `ferry-engine`.
//! * iCloud Drive. It is written in Swift inside the app and presented to
//!   the core through this interface (ARCHITECTURE §7.2).
//! * Secrets. A backend is handed a credential at the moment of use and
//!   never stores or logs it (SPEC §14).
//!
//! Nothing is implemented yet: phase 1 starts with the simulated store.
