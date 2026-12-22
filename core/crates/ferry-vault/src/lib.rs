//! Cryptomator vault format 8, as a location that wraps another location.
//!
//! A vault on SMB, Drive, S3 or the device all work the same way, because a
//! vault is itself a store whose files happen to be encrypted inside
//! another store. "Decrypt to the local file system" is then an ordinary
//! mirror sync (SPEC §10).
//!
//! # Rules this crate keeps
//!
//! * Written from the published specification. Cryptomator's own libraries
//!   are AGPL and are never linked; `oxcrypt` is a test-only second opinion.
//! * Ferry writes no cipher of its own. Every primitive comes from a
//!   maintained RustCrypto crate.
//! * Keys exist only in this process's memory, in buffers that are wiped
//!   when released. They never cross to the app and are never logged.
//! * Anything unrecognised is refused with a clear message: an older
//!   format, the newer UVF format, a vault managed by Cryptomator Hub.
//! * **This implementation is unaudited**, and the apps say so wherever a
//!   vault is created.
//!
//! Reading arrives in phase 1; writing and creating in phase 3, behind a
//! round-trip gate with the official apps (ROADMAP §2).

pub mod format;
mod store;

pub use format::{CipherCombo, CreateOptions, ScryptParams, VaultConfig};
pub use store::{MAX_NAME_BYTES, Undecryptable, VaultKind, VaultOptions, VaultStore};
