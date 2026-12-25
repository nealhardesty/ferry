//! The one error the apps see (ARCHITECTURE §5.1).
//!
//! Every exported call returns `Result<_, FerryError>`. The variant is the
//! *kind*, which is what the apps act on and turn into words (SPEC §22.4:
//! library error text never stands alone). The [`ErrorDetail`] inside
//! carries a stable code for Details and for the log, whether a retry can
//! help, and the path when there is one. Apps never parse messages.

use std::fmt;

/// The kinds of failure, as a plain value for tables and `switch`es.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Credentials rejected or expired.
    Auth,
    /// Host not found, refused, or timed out. Waiting, not failed.
    Unreachable,
    /// Path does not exist.
    NotFound,
    /// The store or the system refused access.
    Permission,
    /// A precondition failed: the file changed underneath.
    Conflict,
    /// The store cannot do this.
    Unsupported,
    /// Data failed verification.
    Corrupt,
    /// Store is full or rate-limited.
    Quota,
    /// A vault is locked or the app is locked. Waiting, not failed.
    Locked,
    /// The user or the system cancelled. No error is shown.
    Cancelled,
    /// A bug.
    Internal,
}

impl ErrorKind {
    /// Whether trying again later can succeed without anyone doing anything
    /// else first. This is the default for the kind; a backend that knows
    /// better sets [`ErrorDetail::retryable`] itself.
    #[must_use]
    pub const fn retryable_by_default(self) -> bool {
        matches!(self, Self::Unreachable | Self::Quota | Self::Conflict)
    }

    /// Whether this kind means "waiting", not "failed" (SPEC §16.3).
    #[must_use]
    pub const fn is_waiting(self) -> bool {
        matches!(self, Self::Unreachable | Self::Locked)
    }
}

/// What every [`FerryError`] carries beside its kind.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct ErrorDetail {
    /// A stable, dotted code such as `core.folder.unwritable`. Shown under
    /// Details and written to the log. Never translated, never reworded.
    pub code: String,
    /// Whether trying again later can succeed.
    pub retryable: bool,
    /// The path the failure is about, when there is one.
    pub path: Option<String>,
    /// Text from the library or the system, for Details and the log only.
    /// Never shown alone, and never holding a secret.
    pub message: Option<String>,
}

/// A failure the apps can see: one variant per kind of ARCHITECTURE §5.1.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum FerryError {
    /// Credentials rejected or expired.
    Auth {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// Host not found, refused, or timed out.
    Unreachable {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// Path does not exist.
    NotFound {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// The store or the system refused access.
    Permission {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// A precondition failed: the file changed underneath.
    Conflict {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// The store cannot do this.
    Unsupported {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// Data failed verification.
    Corrupt {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// Store is full or rate-limited.
    Quota {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// A vault is locked or the app is locked.
    Locked {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// The user or the system cancelled.
    Cancelled {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
    /// A bug.
    Internal {
        /// Code, retryable flag, path and library text.
        detail: ErrorDetail,
    },
}

impl FerryError {
    /// An error of `kind` with a stable `code`, retryable as the kind
    /// usually is.
    #[must_use]
    pub fn new(kind: ErrorKind, code: &str) -> Self {
        let detail = ErrorDetail {
            code: code.to_owned(),
            retryable: kind.retryable_by_default(),
            path: None,
            message: None,
        };
        match kind {
            ErrorKind::Auth => Self::Auth { detail },
            ErrorKind::Unreachable => Self::Unreachable { detail },
            ErrorKind::NotFound => Self::NotFound { detail },
            ErrorKind::Permission => Self::Permission { detail },
            ErrorKind::Conflict => Self::Conflict { detail },
            ErrorKind::Unsupported => Self::Unsupported { detail },
            ErrorKind::Corrupt => Self::Corrupt { detail },
            ErrorKind::Quota => Self::Quota { detail },
            ErrorKind::Locked => Self::Locked { detail },
            ErrorKind::Cancelled => Self::Cancelled { detail },
            ErrorKind::Internal => Self::Internal { detail },
        }
    }

    /// The user or the system cancelled.
    #[must_use]
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "core.cancelled")
    }

    /// A bug, with a code saying where.
    #[must_use]
    pub fn internal(code: &str, message: impl fmt::Display) -> Self {
        Self::new(ErrorKind::Internal, code).with_message(message)
    }

    /// An I/O failure on a path in the app's own folders, sorted into the
    /// right kind.
    #[must_use]
    pub fn from_io(code: &str, path: &std::path::Path, error: &std::io::Error) -> Self {
        use std::io::ErrorKind as Io;
        let kind = match error.kind() {
            Io::NotFound => ErrorKind::NotFound,
            Io::PermissionDenied | Io::ReadOnlyFilesystem => ErrorKind::Permission,
            Io::StorageFull | Io::QuotaExceeded => ErrorKind::Quota,
            Io::TimedOut => ErrorKind::Unreachable,
            Io::Unsupported => ErrorKind::Unsupported,
            _ => ErrorKind::Internal,
        };
        Self::new(kind, code)
            .with_path(path.to_string_lossy())
            .with_message(error)
    }

    /// The same error, about `path`.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.detail_mut().path = Some(path.into());
        self
    }

    /// The same error, carrying library or system text for Details.
    #[must_use]
    pub fn with_message(mut self, message: impl fmt::Display) -> Self {
        self.detail_mut().message = Some(message.to_string());
        self
    }

    /// The same error, with the retryable flag set by someone who knows.
    #[must_use]
    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.detail_mut().retryable = retryable;
        self
    }

    fn detail_mut(&mut self) -> &mut ErrorDetail {
        match self {
            Self::Auth { detail }
            | Self::Unreachable { detail }
            | Self::NotFound { detail }
            | Self::Permission { detail }
            | Self::Conflict { detail }
            | Self::Unsupported { detail }
            | Self::Corrupt { detail }
            | Self::Quota { detail }
            | Self::Locked { detail }
            | Self::Cancelled { detail }
            | Self::Internal { detail } => detail,
        }
    }
}

// Exported too, so Swift and Kotlin read `error.kind()`, `error.detail()`
// without a `switch` over eleven variants.
#[uniffi::export]
impl FerryError {
    /// The kind, as a plain value.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Auth { .. } => ErrorKind::Auth,
            Self::Unreachable { .. } => ErrorKind::Unreachable,
            Self::NotFound { .. } => ErrorKind::NotFound,
            Self::Permission { .. } => ErrorKind::Permission,
            Self::Conflict { .. } => ErrorKind::Conflict,
            Self::Unsupported { .. } => ErrorKind::Unsupported,
            Self::Corrupt { .. } => ErrorKind::Corrupt,
            Self::Quota { .. } => ErrorKind::Quota,
            Self::Locked { .. } => ErrorKind::Locked,
            Self::Cancelled { .. } => ErrorKind::Cancelled,
            Self::Internal { .. } => ErrorKind::Internal,
        }
    }

    /// Code, retryable flag, path and library text.
    #[must_use]
    pub fn detail(&self) -> ErrorDetail {
        match self {
            Self::Auth { detail }
            | Self::Unreachable { detail }
            | Self::NotFound { detail }
            | Self::Permission { detail }
            | Self::Conflict { detail }
            | Self::Unsupported { detail }
            | Self::Corrupt { detail }
            | Self::Quota { detail }
            | Self::Locked { detail }
            | Self::Cancelled { detail }
            | Self::Internal { detail } => detail.clone(),
        }
    }

    /// Whether this means "waiting", not "failed" (SPEC §16.3).
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.kind().is_waiting()
    }
}

impl fmt::Display for FerryError {
    /// For logs and the command-line tool. The apps turn the kind into
    /// words themselves.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = self.detail();
        write!(f, "{:?} [{}]", self.kind(), detail.code)?;
        if let Some(path) = &detail.path {
            write!(f, " {path}")?;
        }
        if let Some(message) = &detail.message {
            write!(f, ": {message}")?;
        }
        Ok(())
    }
}

impl std::error::Error for FerryError {}

impl serde::Serialize for FerryError {
    /// As one flat object: `kind`, `code`, `retryable`, `waiting`, `path`,
    /// `message`. This is the form the command-line tool prints with
    /// `--json`, and it is part of the public surface (SPEC §24.3).
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let detail = self.detail();
        let mut out = serializer.serialize_struct("FerryError", 6)?;
        out.serialize_field("kind", &self.kind())?;
        out.serialize_field("code", &detail.code)?;
        out.serialize_field("retryable", &detail.retryable)?;
        out.serialize_field("waiting", &self.is_waiting())?;
        out.serialize_field("path", &detail.path)?;
        out.serialize_field("message", &detail.message)?;
        out.end()
    }
}

/// What UniFFI hands back when a service written in Swift or Kotlin fails
/// in a way its signature does not declare: it threw something that is not
/// a `FerryError`, or it crashed. Without this conversion the generated code
/// would panic; with it the caller sees an ordinary internal error.
impl From<uniffi::UnexpectedUniFFICallbackError> for FerryError {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::internal("app.service.unexpected", error.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ErrorKind; 11] = [
        ErrorKind::Auth,
        ErrorKind::Unreachable,
        ErrorKind::NotFound,
        ErrorKind::Permission,
        ErrorKind::Conflict,
        ErrorKind::Unsupported,
        ErrorKind::Corrupt,
        ErrorKind::Quota,
        ErrorKind::Locked,
        ErrorKind::Cancelled,
        ErrorKind::Internal,
    ];

    #[test]
    fn every_kind_round_trips_through_its_variant() {
        for kind in KINDS {
            let error = FerryError::new(kind, "test.code");
            assert_eq!(error.kind(), kind);
            assert_eq!(error.detail().code, "test.code");
            assert_eq!(error.detail().retryable, kind.retryable_by_default());
        }
    }

    #[test]
    fn waiting_is_kept_apart_from_failed() {
        // SPEC §16.3: never a bare failure for something that is only waiting.
        let waiting: Vec<_> = KINDS.into_iter().filter(|k| k.is_waiting()).collect();
        assert_eq!(waiting, [ErrorKind::Unreachable, ErrorKind::Locked]);
    }

    #[test]
    fn builders_fill_in_the_detail() {
        let error = FerryError::new(ErrorKind::Permission, "core.folder.unwritable")
            .with_path("/a/b")
            .with_message("read-only")
            .with_retryable(true);
        let detail = error.detail();
        assert_eq!(detail.path.as_deref(), Some("/a/b"));
        assert_eq!(detail.message.as_deref(), Some("read-only"));
        assert!(detail.retryable);
        assert_eq!(
            error.to_string(),
            "Permission [core.folder.unwritable] /a/b: read-only"
        );
    }

    #[test]
    fn io_errors_are_sorted_into_kinds() {
        let path = std::path::Path::new("/nowhere");
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let odd = std::io::Error::other("odd");
        assert_eq!(
            FerryError::from_io("c", path, &missing).kind(),
            ErrorKind::NotFound
        );
        assert_eq!(
            FerryError::from_io("c", path, &denied).kind(),
            ErrorKind::Permission
        );
        assert_eq!(
            FerryError::from_io("c", path, &odd).kind(),
            ErrorKind::Internal
        );
    }

    #[test]
    fn an_unexpected_failure_in_an_app_service_is_an_internal_error() {
        let error: FerryError = uniffi::UnexpectedUniFFICallbackError::new("boom").into();
        assert_eq!(error.kind(), ErrorKind::Internal);
        assert_eq!(error.detail().message.as_deref(), Some("boom"));
    }
}
