//! The error the apps see (ARCHITECTURE §5.1).
//!
//! Inside the crate every failure is a [`ferry_store::Error`]: the stores
//! speak it, and it already carries a kind, a finer reason, a path and a
//! retryable flag. At the public surface it becomes an [`OpsError`], a plain
//! record that crosses the binding unchanged. Apps turn the kind and code
//! into words (SPEC §22.4); they never parse the message.

use std::fmt;

use ferry_db::LocationId;
use ferry_store::{Error, ErrorKind, RelPath};

/// The result of every public call in this crate.
pub type OpsResult<T> = std::result::Result<T, OpsError>;

/// A failure, as a plain record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpsError {
    /// The kind (ARCHITECTURE §5.1). Decides what the app does.
    pub kind: ErrorKind,
    /// A stable code: the kind's code, then the reason's after a dot when
    /// there is one. `conflict.already_exists`, `not_found`,
    /// `unsupported.too_large`.
    pub code: String,
    /// The path the failure is about, relative to its location.
    pub path: Option<String>,
    /// The location the failure is about, when the call spans two.
    pub location: Option<LocationId>,
    /// Whether doing the same thing again might work.
    pub retryable: bool,
    /// Text for the log and the Details disclosure. Never shown alone.
    pub message: String,
}

impl OpsError {
    /// An error of `kind` with a message.
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: kind.code().to_owned(),
            path: None,
            location: None,
            retryable: kind.retryable_by_default(),
            message: message.into(),
        }
    }

    /// The same error with a finer code after the kind's.
    #[must_use]
    pub fn with_detail(mut self, detail: &str) -> Self {
        self.code = format!("{}.{detail}", self.kind.code());
        self
    }

    /// The same error naming a path.
    #[must_use]
    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// The same error naming a location.
    #[must_use]
    pub fn in_location(mut self, location: LocationId) -> Self {
        self.location = Some(location);
        self
    }

    /// Whether this is the user or the system cancelling: no error is shown.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.kind == ErrorKind::Cancelled
    }

    /// Whether the app shows this as waiting, not failed (SPEC §16.3).
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.kind.is_waiting()
    }
}

impl fmt::Display for OpsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, " ({path})")?;
        }
        Ok(())
    }
}

impl std::error::Error for OpsError {}

impl From<Error> for OpsError {
    fn from(error: Error) -> Self {
        Self::from(&error)
    }
}

impl From<&Error> for OpsError {
    fn from(error: &Error) -> Self {
        let code = match error.reason() {
            Some(reason) => format!("{}.{}", error.code(), reason.code()),
            None => error.code().to_owned(),
        };
        Self {
            kind: error.kind(),
            code,
            path: error.path().map(|path| path.as_str().to_owned()),
            location: None,
            retryable: error.is_retryable(),
            message: error.message().to_owned(),
        }
    }
}

impl From<ferry_db::Error> for OpsError {
    fn from(error: ferry_db::Error) -> Self {
        Self::from(db_error(error))
    }
}

/// A database failure as a store error. A missing row is `NotFound`; the
/// rest are bugs or a broken disk, and are `Internal`.
pub(crate) fn db_error(error: ferry_db::Error) -> Error {
    if error.is_not_found() {
        Error::not_found(error.to_string())
    } else {
        Error::internal(error.to_string())
    }
}

/// Shorthand for database calls made from code that speaks store errors.
pub(crate) trait DbResultExt<T> {
    fn store_err(self) -> ferry_store::Result<T>;
}

impl<T> DbResultExt<T> for ferry_db::Result<T> {
    fn store_err(self) -> ferry_store::Result<T> {
        self.map_err(db_error)
    }
}

/// Parses a path that came across the binding as text.
pub(crate) fn rel(path: &str) -> ferry_store::Result<RelPath> {
    RelPath::new(path)
}

/// Whether a failure stops the whole job, or only the item it happened on.
///
/// A store that cannot be reached, a rejected sign-in, a locked vault and a
/// full disk will fail every remaining item the same way, so the job stops
/// and can be resumed. A missing file, a refused name, a permission error or
/// a failed check concerns one item: it is reported and the job goes on.
pub(crate) fn stops_the_job(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Auth
            | ErrorKind::Unreachable
            | ErrorKind::Quota
            | ErrorKind::Locked
            | ErrorKind::Cancelled
            | ErrorKind::Internal
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferry_store::Reason;

    #[test]
    fn a_store_error_keeps_its_kind_reason_and_path() {
        let path = RelPath::new("a/b.txt").unwrap();
        let error = Error::conflict("taken")
            .with_reason(Reason::AlreadyExists)
            .with_path(&path);
        let ops = OpsError::from(error);
        assert_eq!(ops.kind, ErrorKind::Conflict);
        assert_eq!(ops.code, "conflict.already_exists");
        assert_eq!(ops.path.as_deref(), Some("a/b.txt"));
        assert!(!ops.retryable);
        assert!(ops.to_string().contains("a/b.txt"));
    }

    #[test]
    fn waiting_is_kept_apart_from_failed() {
        assert!(OpsError::from(Error::unreachable("down")).is_waiting());
        assert!(OpsError::from(Error::locked("vault")).is_waiting());
        assert!(!OpsError::from(Error::permission("no")).is_waiting());
        assert!(stops_the_job(&Error::unreachable("down")));
        assert!(!stops_the_job(&Error::not_found("gone")));
    }
}
