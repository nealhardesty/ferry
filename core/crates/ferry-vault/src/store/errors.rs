//! Turning the format layer's failures, and the inner store's, into what a
//! caller of the vault should see (ARCHITECTURE §5.1).

use ferry_store::{Error, ErrorKind, NameViolation, Reason, RelPath};

use crate::format::{FormatError, FormatErrorKind};

/// A format failure as a storage error.
///
/// | Format | Storage |
/// |---|---|
/// | wrong password | `Auth` |
/// | corrupt | `Corrupt` |
/// | unsupported | `Unsupported` |
/// | invalid name | `Unsupported`, invalid path |
/// | random source | `Internal` |
pub(crate) fn from_format(error: &FormatError) -> Error {
    let message = error.message().to_owned();
    match error.kind() {
        FormatErrorKind::WrongPassword => Error::auth(message),
        FormatErrorKind::Corrupt => Error::corrupt(message),
        FormatErrorKind::InvalidName => {
            Error::unsupported(message).with_reason(Reason::InvalidPath)
        }
        FormatErrorKind::Random => Error::internal(message),
        // `Unsupported`, and any kind added later until it is given a row.
        _ => Error::unsupported(message),
    }
}

/// A format failure about the entry at `path`.
pub(crate) fn from_format_at(error: &FormatError, path: &RelPath) -> Error {
    from_format(error).with_path(path)
}

/// An inner-store failure, re-addressed to the cleartext path it happened
/// for. The inner store's own path is an encrypted name, which means
/// nothing to the caller and does not belong in their log.
pub(crate) fn readdress(error: Error, path: &RelPath) -> Error {
    error.with_path(path)
}

pub(crate) fn locked() -> Error {
    Error::locked("the vault is locked")
}

pub(crate) fn not_found(path: &RelPath) -> Error {
    Error::not_found_at(path)
}

pub(crate) fn not_a_folder(path: &RelPath) -> Error {
    Error::conflict("a folder was needed and something else is there")
        .with_reason(Reason::NotAFolder)
        .with_path(path)
}

pub(crate) fn is_a_folder(path: &RelPath) -> Error {
    Error::conflict("a file was needed and a folder is there")
        .with_reason(Reason::IsAFolder)
        .with_path(path)
}

pub(crate) fn is_a_link(path: &RelPath) -> Error {
    Error::unsupported("links in a vault are listed, never followed")
        .with_reason(Reason::IsALink)
        .with_path(path)
}

pub(crate) fn already_exists(path: &RelPath) -> Error {
    Error::conflict("the destination already exists")
        .with_reason(Reason::AlreadyExists)
        .with_path(path)
}

pub(crate) fn not_empty(path: &RelPath) -> Error {
    Error::conflict("the folder still has entries")
        .with_reason(Reason::FolderNotEmpty)
        .with_path(path)
}

pub(crate) fn name_too_long(path: &RelPath) -> Error {
    Error::unsupported("the name is longer than a vault holds")
        .with_reason(Reason::Name(NameViolation::NameTooLong))
        .with_path(path)
}

pub(crate) fn size_mismatch(expected: u64, got: u64) -> Error {
    Error::corrupt(format!("{expected} bytes were promised and {got} arrived"))
        .with_reason(Reason::SizeMismatch)
}

/// Whether an inner write failed because something was already there,
/// which is how a lost race to create shows.
pub(crate) fn is_already_exists(error: &Error) -> bool {
    error.kind() == ErrorKind::Conflict && error.reason() == Some(Reason::AlreadyExists)
}
