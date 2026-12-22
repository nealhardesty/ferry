//! The SQLite database: schema, migrations and typed queries.
//!
//! One file, `ferry.db`, in write-ahead mode, in the app's private
//! Application Support folder. Only the app opens it; extensions never do
//! (ARCHITECTURE §8).
//!
//! # Rules this crate keeps
//!
//! * Schema changes are numbered, forward-only migrations run at start-up.
//!   The file is copied aside before each migration.
//! * **Secrets are never stored here.** A `secret_ref` column holds the
//!   name of a Keychain or Keystore item, and nothing more (SPEC §14).
//! * The schema number is its own integer. It is not the app version
//!   (SPEC §24).
//! * Retention is enforced here: run items for the last 50 runs of a sync,
//!   resolved conflicts for 30 days, the listing cache for 30 days since
//!   last use, the server log capped at 1,000 rows.
//!
//! Nothing is implemented yet: phase 1 starts with the tables the engine
//! needs (`sync`, `sync_pair`, `snapshot_entry`, `run`, `run_item`,
//! `conflict`, `trash_entry`, `exclusion`).
