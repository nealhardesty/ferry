//! The format layer's own error type.
//!
//! The format layer does no I/O, so it cannot fail the way a store fails.
//! It fails in exactly five ways, and each maps to one kind of
//! ARCHITECTURE §5.1 when the store layer converts it.

use std::borrow::Cow;
use std::fmt;

/// The result of every format operation.
pub type FormatResult<T> = Result<T, FormatError>;

/// Why a format operation failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FormatErrorKind {
    /// The password does not unwrap the master keys (SPEC §10.3 step 3).
    /// Becomes `Auth`.
    WrongPassword,
    /// Data failed verification or is malformed: a bad tag, a truncated
    /// header, a name that does not decrypt. Becomes `Corrupt`.
    Corrupt,
    /// Well-formed, but not something this implementation reads: another
    /// vault format, a Hub-managed vault, an unknown cipher. Becomes
    /// `Unsupported`.
    Unsupported,
    /// A cleartext name or folder ID the format cannot hold. Becomes
    /// `Unsupported`.
    InvalidName,
    /// The system's random number generator failed. Becomes `Internal`.
    Random,
}

/// A failure in the format layer.
///
/// The message is for the log. It says which part failed and never carries
/// key material, a password, file contents or a cleartext name
/// (SPEC §14.4).
#[derive(Clone, PartialEq, Eq)]
pub struct FormatError {
    kind: FormatErrorKind,
    what: Cow<'static, str>,
}

impl FormatError {
    pub(crate) fn new(kind: FormatErrorKind, what: impl Into<Cow<'static, str>>) -> Self {
        Self {
            kind,
            what: what.into(),
        }
    }

    pub(crate) fn wrong_password() -> Self {
        Self::new(
            FormatErrorKind::WrongPassword,
            "the password does not unlock this vault",
        )
    }

    pub(crate) fn corrupt(what: impl Into<Cow<'static, str>>) -> Self {
        Self::new(FormatErrorKind::Corrupt, what)
    }

    /// A `Corrupt` failure found by the store layer, which sees the files
    /// the format layer only describes.
    pub(crate) fn corrupt_public(what: &'static str) -> Self {
        Self::corrupt(what)
    }

    pub(crate) fn unsupported(what: impl Into<Cow<'static, str>>) -> Self {
        Self::new(FormatErrorKind::Unsupported, what)
    }

    pub(crate) fn invalid_name(what: impl Into<Cow<'static, str>>) -> Self {
        Self::new(FormatErrorKind::InvalidName, what)
    }

    pub(crate) fn random() -> Self {
        Self::new(
            FormatErrorKind::Random,
            "the system random number generator failed",
        )
    }

    /// Why it failed.
    #[must_use]
    pub fn kind(&self) -> FormatErrorKind {
        self.kind
    }

    /// Which part failed, for the log.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.what
    }
}

impl fmt::Debug for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormatError")
            .field("kind", &self.kind)
            .field("what", &self.what)
            .finish()
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            FormatErrorKind::WrongPassword => "wrong password",
            FormatErrorKind::Corrupt => "corrupt",
            FormatErrorKind::Unsupported => "unsupported",
            FormatErrorKind::InvalidName => "invalid name",
            FormatErrorKind::Random => "random source",
        };
        write!(f, "vault: {kind}: {}", self.what)
    }
}

impl std::error::Error for FormatError {}
