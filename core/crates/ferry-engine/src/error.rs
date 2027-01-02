//! The engine's error.

use ferry_store::ErrorKind;

/// A result with the engine's error.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why an engine call failed.
///
/// A run that cannot proceed is not an error: it ends as *waiting* or
/// *stopped by a guard* and says so in its report (SPEC §5.5). This type
/// is for calls that could not be carried out at all.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The database refused or failed.
    #[error("database: {0}")]
    Db(#[from] ferry_db::Error),
    /// A store failed.
    #[error("store: {0}")]
    Store(#[from] ferry_store::Error),
    /// The request cannot be honoured as asked. The text is for the log;
    /// the code is for the apps (SPEC §22.4).
    #[error("{message}")]
    Invalid {
        /// A stable code.
        code: &'static str,
        /// What was wrong, in plain words.
        message: String,
    },
    /// A background task was cancelled or panicked.
    #[error("a background task did not finish: {0}")]
    Task(String),
}

/// The code a run, a pair or an item keeps of a store's failure: its kind,
/// or the reason where no kind has the right words: a failing disk, and a
/// computer whose files come in another way now, which a person accepts
/// (SPEC §8.12).
pub(crate) fn code_of(error: &ferry_store::Error) -> &'static str {
    use ferry_store::Reason;
    match error.reason() {
        Some(reason @ (Reason::DiskError | Reason::FilesAnotherWay)) => reason.code(),
        _ => error.code(),
    }
}

impl Error {
    pub(crate) fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::Invalid {
            code,
            message: message.into(),
        }
    }

    /// The kind, in the vocabulary of ARCHITECTURE §5.1.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Store(error) => error.kind(),
            // `locked.skipping_unreadable`: a side is in a vault that is
            // not open in a way the call can use (SPEC §10.4).
            Self::Invalid { code, .. } if code.starts_with("locked") => ErrorKind::Locked,
            Self::Invalid { .. } => ErrorKind::Unsupported,
            Self::Db(ferry_db::Error::NotFound { .. }) => ErrorKind::NotFound,
            Self::Db(_) | Self::Task(_) => ErrorKind::Internal,
        }
    }

    /// A stable code for the failure.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Store(error) => code_of(error),
            Self::Invalid { code, .. } => code,
            Self::Db(_) => "database",
            Self::Task(_) => "internal",
        }
    }
}
