//! What can go wrong when the app asks the server for something.

use ferry_store::ErrorKind;

/// A failure of a call into this crate.
///
/// The apps see it as one of the kinds of ARCHITECTURE §5.1
/// ([`ServeError::kind`]); they never parse the text (SPEC §22.4).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServeError {
    /// The store refused or could not be reached while the file was looked
    /// up.
    #[error("the store failed: {0}")]
    Store(#[from] ferry_store::Error),
    /// The path is a folder, a link or something else that has no content
    /// to play.
    #[error("not a file")]
    NotAFile,
    /// The loopback address could not be listened on.
    #[error("cannot listen on the loopback address: {0}")]
    Bind(#[source] std::io::Error),
    /// The operating system's random source failed, so no token was made.
    #[error("no random bytes for a token")]
    Random,
    /// The call was made outside the core's Tokio runtime, where nothing
    /// can listen. A mistake in the caller, reported instead of a panic.
    #[error("called outside the Tokio runtime")]
    NoRuntime,
    /// No such registration: it was revoked, it expired, or it never
    /// existed.
    #[error("no such registration")]
    UnknownRegistration,
}

impl ServeError {
    /// The kind the apps are shown (ARCHITECTURE §5.1).
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Store(error) => error.kind(),
            Self::NotAFile => ErrorKind::Unsupported,
            Self::UnknownRegistration => ErrorKind::NotFound,
            Self::Bind(_) | Self::Random | Self::NoRuntime => ErrorKind::Internal,
        }
    }
}
