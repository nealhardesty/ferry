//! What can go wrong, sorted into the kinds of ARCHITECTURE §5.1.

use std::fmt;

/// A result of this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// The kinds of failure. The same words as everywhere in Ferry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The sign-in was refused.
    Auth,
    /// The server did not answer.
    Unreachable,
    /// It is not there.
    NotFound,
    /// Access was refused.
    Permission,
    /// Something else is in the way.
    Conflict,
    /// Ferry cannot do this.
    Unsupported,
    /// The repository is damaged.
    Corrupt,
    /// Full, or limiting requests.
    Quota,
    /// Canceled.
    Cancelled,
    /// A bug.
    Internal,
}

/// A failure, with a stable code.
#[derive(Debug, Clone)]
pub enum Error {
    /// The network's, as every store reports it: unreachable, or a
    /// certificate nobody trusts.
    Net(ferry_store::Error),
    /// Git's or GitHub's.
    Git {
        /// Its kind.
        kind: Kind,
        /// Its code, such as `git.push.rejected`.
        code: &'static str,
        /// The file it is about.
        path: Option<String>,
        /// Library or server text, for Details only. Never a secret.
        message: Option<String>,
    },
}

impl Error {
    pub(crate) fn new(kind: Kind, code: &'static str) -> Self {
        Self::Git {
            kind,
            code,
            path: None,
            message: None,
        }
    }

    pub(crate) fn at(mut self, on: impl Into<String>) -> Self {
        if let Self::Git { path, .. } = &mut self {
            *path = Some(on.into());
        }
        self
    }

    pub(crate) fn saying(mut self, text: impl fmt::Display) -> Self {
        if let Self::Git { message, .. } = &mut self {
            *message = Some(text.to_string());
        }
        self
    }

    pub(crate) fn cancelled() -> Self {
        Self::new(Kind::Cancelled, "core.cancelled")
    }

    pub(crate) fn internal(text: impl fmt::Display) -> Self {
        Self::new(Kind::Internal, "git.internal").saying(text)
    }

    /// An I/O failure on a file of the working copy.
    pub(crate) fn io(path: &std::path::Path, error: &std::io::Error) -> Self {
        use std::io::ErrorKind as Io;
        let kind = match error.kind() {
            Io::NotFound => Kind::NotFound,
            Io::PermissionDenied | Io::ReadOnlyFilesystem => Kind::Permission,
            Io::StorageFull | Io::QuotaExceeded => Kind::Quota,
            _ => Kind::Internal,
        };
        let code = match kind {
            Kind::NotFound => "store.not_found",
            Kind::Permission => "store.permission",
            Kind::Quota => "store.quota",
            _ => "git.internal",
        };
        Self::new(kind, code)
            .at(path.to_string_lossy())
            .saying(error)
    }

    /// The stable code. `None`: the network's own, which the caller has a
    /// code for.
    #[must_use]
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Net(_) => None,
            Self::Git { code, .. } => Some(code),
        }
    }

    /// Whether it says the user stopped it.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Git {
                kind: Kind::Cancelled,
                ..
            }
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Net(error) => write!(f, "{error}"),
            Self::Git {
                code,
                path,
                message,
                ..
            } => {
                f.write_str(code)?;
                if let Some(path) = path {
                    write!(f, " {path}")?;
                }
                if let Some(message) = message {
                    write!(f, ": {message}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for Error {}

/// How libgit2 begins when a file is no longer as long as a moment before.
/// It has no code for that.
const CHANGED_WHILE_READ: [&str; 3] = [
    "error reading file for hashing",
    "could not read (expected ",
    "file changed before we could read it",
];

impl From<ferry_store::Error> for Error {
    fn from(error: ferry_store::Error) -> Self {
        Self::Net(error)
    }
}

impl From<git2::Error> for Error {
    fn from(error: git2::Error) -> Self {
        use git2::{ErrorClass, ErrorCode};
        let (kind, code) = match error.code() {
            ErrorCode::Locked => (Kind::Conflict, "git.busy"),
            ErrorCode::User => (Kind::Cancelled, "core.cancelled"),
            // Another app saves it at this moment.
            _ if CHANGED_WHILE_READ
                .iter()
                .any(|text| error.message().starts_with(text)) =>
            {
                (Kind::Conflict, "git.busy")
            }
            ErrorCode::NotFound if error.class() == ErrorClass::Os => {
                (Kind::NotFound, "store.not_found")
            }
            _ => match error.class() {
                ErrorClass::NoMemory => (Kind::Quota, "store.quota"),
                ErrorClass::Odb | ErrorClass::Zlib | ErrorClass::Object
                    if error.code() != ErrorCode::NotFound =>
                {
                    (Kind::Corrupt, "git.corrupt")
                }
                ErrorClass::Os if error.message().contains("No space left") => {
                    (Kind::Quota, "store.quota")
                }
                _ => (Kind::Internal, "git.internal"),
            },
        };
        Self::new(kind, code).saying(error.message())
    }
}
