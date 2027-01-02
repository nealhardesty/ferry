//! The file a Ferry configuration is backed up in (SPEC §13).
//!
//! One JSON file with its own integer format number, [`FORMAT`]. With a
//! passphrase the whole file is encrypted in the `age` format, so that the
//! standard `age` tool opens it. This crate owns what the file looks like,
//! how large it may be and how it is encrypted. It knows nothing of the
//! database, of secret stores or of folders: `ferry-ffi` fills a [`Setup`]
//! in and takes one apart.
//!
//! **A file that is read may come from anybody.** [`read`] bounds its size,
//! the work its passphrase may ask for and the length of everything in it,
//! refuses a format it does not know, and checks that what refers to
//! something refers to something that is there. It does not panic on any
//! bytes; property tests try.
//!
//! Secrets are [`Secret`]s: wiped when dropped, and never in a `Debug`
//! output. What `serde_json` holds while it reads one is not wiped.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod check;
mod copies;
mod seal;
mod setup;

use std::fmt;

use serde::Deserialize;
use zeroize::Zeroizing;

pub use check::{MAX_ITEMS, MAX_NAME, MAX_TEXT};
pub use copies::{Stamp, file_name, old_copies};
pub use seal::{Cost, MAX_COST, is_encrypted};
pub use setup::{
    Account, Asked, AskedKind, Connection, DeviceKind, Exclusion, Favorite, Location, MadeBy,
    Repository, Secret, Setup, Share, Sync, SyncTarget, Vault,
};

/// The format this build writes, and the newest it reads. Raised when an
/// older build would misread a file, not when something is added that an
/// older build can pass over.
pub const FORMAT: u32 = 1;

/// What the file says it is, in its field `ferry`.
pub const KIND: &str = "configuration";

/// The largest file that is read, encrypted or not: room for thousands of
/// items, and nothing a phone has trouble holding.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Why a file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadError {
    /// It is larger than [`MAX_BYTES`].
    TooLarge,
    /// It is not a backup of Ferry's configuration.
    NotABackup,
    /// It is encrypted, and no passphrase was given.
    PassphraseNeeded,
    /// It is encrypted, with another passphrase than the one given.
    PassphraseWrong,
    /// Trying its passphrase would take more memory and time than
    /// [`MAX_COST`] allows.
    TooCostly,
    /// A newer Ferry wrote it.
    TooNew {
        /// The format it has.
        format: u64,
    },
    /// Part of it is missing or makes no sense. Names the place, never a
    /// value.
    Damaged(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the file is larger than {MAX_BYTES} bytes"),
            Self::NotABackup => f.write_str("this is not a backup of Ferry's configuration"),
            Self::PassphraseNeeded => f.write_str("the file is encrypted with a passphrase"),
            Self::PassphraseWrong => f.write_str("the passphrase is not the one of this file"),
            Self::TooCostly => {
                f.write_str("trying the passphrase of this file would take too much memory")
            }
            Self::TooNew { format } => write!(
                f,
                "the file has format {format}, and this version of Ferry reads up to {FORMAT}"
            ),
            Self::Damaged(what) => write!(f, "the file is damaged: {what}"),
        }
    }
}

impl std::error::Error for ReadError {}

/// Why a file cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WriteError {
    /// The configuration is larger than a file may be.
    TooLarge,
    /// The passphrase is empty.
    EmptyPassphrase,
    /// The configuration would not be read again, which is a mistake in
    /// Ferry. Names the place.
    Unreadable(String),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the backup would be larger than {MAX_BYTES} bytes"),
            Self::EmptyPassphrase => f.write_str("the passphrase is empty"),
            Self::Unreadable(what) => write!(f, "the backup could not be read again: {what}"),
        }
    }
}

impl std::error::Error for WriteError {}

/// A file that was read.
#[derive(Debug, Clone)]
pub struct Opened {
    /// What it holds.
    pub setup: Setup,
    /// Whether it was encrypted.
    pub encrypted: bool,
}

/// The bytes of a backup file: readable JSON, or the same encrypted when
/// there is a passphrase.
///
/// # Errors
///
/// [`WriteError`]. What this returns can be read by [`read`]: that is
/// checked here, because a backup that turns out to be useless on the day
/// it is needed is worse than none.
pub fn write(
    setup: &Setup,
    passphrase: Option<&str>,
    cost: Cost,
) -> Result<Zeroizing<Vec<u8>>, WriteError> {
    check::check(setup).map_err(WriteError::Unreadable)?;
    let mut text = Zeroizing::new(
        serde_json::to_vec_pretty(setup)
            .map_err(|error| WriteError::Unreadable(place_of(&error)))?,
    );
    text.push(b'\n');
    let bytes = match passphrase {
        None => text,
        Some("") => return Err(WriteError::EmptyPassphrase),
        Some(passphrase) => Zeroizing::new(
            seal::seal(&text, passphrase, cost)
                .map_err(|error| WriteError::Unreadable(error.to_string()))?,
        ),
    };
    if bytes.len() > MAX_BYTES {
        return Err(WriteError::TooLarge);
    }
    Ok(bytes)
}

/// Reads a backup file.
///
/// # Errors
///
/// [`ReadError`]. A passphrase for a file that is not encrypted is not
/// needed and not looked at.
pub fn read(bytes: &[u8], passphrase: Option<&str>) -> Result<Opened, ReadError> {
    if bytes.len() > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    if !is_encrypted(bytes) {
        return Ok(Opened {
            setup: parse(bytes)?,
            encrypted: false,
        });
    }
    let passphrase = passphrase
        .filter(|passphrase| !passphrase.is_empty())
        .ok_or(ReadError::PassphraseNeeded)?;
    let text = seal::open(bytes, passphrase)?;
    Ok(Opened {
        setup: parse(&text)?,
        encrypted: true,
    })
}

/// What is looked at before anything else: a newer format may have any
/// shape beyond these two.
#[derive(Deserialize)]
struct Head {
    ferry: Option<String>,
    format: Option<u64>,
}

fn parse(text: &[u8]) -> Result<Setup, ReadError> {
    let head: Head = serde_json::from_slice(text).map_err(|error| {
        // Cut short, it may well have been one.
        if error.is_eof() && text.trim_ascii_start().starts_with(b"{") {
            ReadError::Damaged(place_of(&error))
        } else {
            ReadError::NotABackup
        }
    })?;
    let format = match (head.ferry.as_deref(), head.format) {
        (Some(KIND), Some(format)) => format,
        _ => return Err(ReadError::NotABackup),
    };
    if format > u64::from(FORMAT) {
        return Err(ReadError::TooNew { format });
    }
    if format == 0 {
        return Err(ReadError::Damaged("there is no format 0".to_owned()));
    }
    let setup: Setup =
        serde_json::from_slice(text).map_err(|error| ReadError::Damaged(place_of(&error)))?;
    check::check(&setup).map_err(ReadError::Damaged)?;
    Ok(setup)
}

/// Where a mistake is. Its text is left out: it can quote the value, which
/// may be a password.
fn place_of(error: &serde_json::Error) -> String {
    format!("line {}, column {}", error.line(), error.column())
}
