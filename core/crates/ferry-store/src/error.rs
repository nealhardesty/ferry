//! The one error type every store returns (ARCHITECTURE §5.1).

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::path::RelPath;

/// The result of every storage operation.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What went wrong, as the apps see it (ARCHITECTURE §5.1).
///
/// The kind decides what the engine does next and which words the app shows
/// (SPEC §22.4: library error text never stands alone). The split between
/// [`Unreachable`](Self::Unreachable)/[`Locked`](Self::Locked) and the rest
/// is what keeps "waiting" apart from "failed" (SPEC §16.3), so a backend
/// that maps a timeout to the wrong kind breaks a promise. Each backend's
/// mapping is tested by the conformance suite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// Credentials rejected or expired.
    Auth,
    /// Host not found, refused, or timed out.
    Unreachable,
    /// The path does not exist.
    NotFound,
    /// The store or the system refused access.
    Permission,
    /// A precondition failed: the item is not what the caller expected.
    Conflict,
    /// The store cannot do this.
    Unsupported,
    /// Data failed verification.
    Corrupt,
    /// The store is full or rate-limited.
    Quota,
    /// A vault is locked or the app is locked.
    Locked,
    /// The user or the system cancelled.
    Cancelled,
    /// A bug.
    Internal,
}

impl ErrorKind {
    /// Every kind, for tests and tables.
    pub const ALL: [Self; 11] = [
        Self::Auth,
        Self::Unreachable,
        Self::NotFound,
        Self::Permission,
        Self::Conflict,
        Self::Unsupported,
        Self::Corrupt,
        Self::Quota,
        Self::Locked,
        Self::Cancelled,
        Self::Internal,
    ];

    /// The stable code for this kind. Part of the public surface
    /// (SPEC §24.3): it appears in logs, in the command-line tool's output
    /// and across the binding, and never changes.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Unreachable => "unreachable",
            Self::NotFound => "not_found",
            Self::Permission => "permission",
            Self::Conflict => "conflict",
            Self::Unsupported => "unsupported",
            Self::Corrupt => "corrupt",
            Self::Quota => "quota",
            Self::Locked => "locked",
            Self::Cancelled => "cancelled",
            Self::Internal => "internal",
        }
    }

    /// The kind with this stable code.
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    /// Whether repeating the same request might succeed without anyone
    /// doing anything: the default for [`Error::is_retryable`].
    #[must_use]
    pub const fn retryable_by_default(self) -> bool {
        matches!(self, Self::Unreachable | Self::Quota)
    }

    /// Whether the app shows this as *waiting* rather than *failed*
    /// (SPEC §16.3).
    #[must_use]
    pub const fn is_waiting(self) -> bool {
        matches!(self, Self::Unreachable | Self::Locked)
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// A finer reason inside a kind, where callers branch on it.
///
/// The kind is always enough to handle an error correctly. The reason lets
/// the engine and the apps say *which* conflict or *why* unsupported without
/// parsing a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Reason {
    /// `Conflict`: a folder was needed and something else is there.
    NotAFolder,
    /// `Conflict`: a file was needed and a folder is there.
    IsAFolder,
    /// `Conflict`: the folder to delete still has entries.
    FolderNotEmpty,
    /// `Conflict`: the destination already exists.
    AlreadyExists,
    /// `Conflict`: the version being replaced is not the one expected.
    VersionMismatch,
    /// `Corrupt`: fewer or more bytes arrived than were promised.
    SizeMismatch,
    /// `Unsupported`: the store cannot hold this name (SPEC §6.5).
    Name(NameViolation),
    /// `Unsupported`: the text is not a well-formed relative path.
    InvalidPath,
    /// `Unsupported`: the store lacks the ability this call needs.
    MissingAbility,
    /// `Unsupported`: links are reported, never followed (SPEC §6.3).
    IsALink,
    /// `Unsupported`: a rename to a place on another disk of the same
    /// device or computer. Nothing was moved. The way there is a copy and
    /// then a delete, which is for the caller: it takes as long as the
    /// files are large, and can be cut off half-way.
    AnotherDisk,
    /// `Unreachable`: no progress within the allowed time.
    Timeout,
    /// `Unsupported`: a write could not be repeated because its bytes can
    /// only be produced once.
    NotRestartable,
    /// Raised on purpose by the simulated store's failure injection.
    Injected,
    /// `Corrupt`: a disk of this computer could not read or write, or was
    /// taken out meanwhile. Nothing is known about the data itself.
    DiskError,
    /// `Permission`: the server's certificate is not one this device
    /// trusts and is not the one pinned for the connection (SPEC §8.7).
    /// Waiting will not fix it; the user looks at the fingerprint and
    /// accepts it, or does not.
    UntrustedCertificate,
    /// `Corrupt`: the entry is listed as damaged ([`Entry::damaged`]), so
    /// it has nothing that can be read, copied, moved or packed. It can
    /// still be deleted.
    ///
    /// [`Entry::damaged`]: crate::Entry::damaged
    Damaged,
    /// `Unreachable`: the host is reached only over Tailscale, and the
    /// device reports that Tailscale is not connected (SPEC §8.8). Said
    /// at once, without trying: the answer would be a timeout.
    TailscaleOff,
    /// `Unreachable`: a device folder that came from a backup and has to
    /// be picked on this device first (SPEC §13).
    FolderNotPicked,
    /// `Unsupported`: the top of a connection to all of a server's shares
    /// holds shares and nothing else (SPEC §8.11). A share cannot be made,
    /// renamed or deleted there, and a file cannot be put there: folders
    /// and files go inside a share.
    ShareLevel,
    /// `Permission`: the server does not let this account list its
    /// shares (SPEC §8.11). A share can still be used by naming it.
    SharesNotListed,
    /// `Auth`: nobody has accepted this computer's key yet (SPEC §8.12).
    /// Nothing was sent to it.
    HostKeyUnknown,
    /// `Auth`: the computer shows another key than the accepted one
    /// (SPEC §8.12). Nothing about the person was sent, and nothing is
    /// until the person has looked at it.
    HostKeyChanged,
    /// `Auth`: the computer takes no password, or no key, whichever the
    /// connection has.
    SignInMethod,
    /// `Auth`: the computer asks for more than one thing to sign in.
    SignInMore,
    /// `Unsupported`: the computer gives this account no shell.
    NoShell,
    /// `Unsupported`: the computer gives this account no files.
    NoFiles,
    /// `Unsupported`: the computer no longer gives its files in the way the
    /// connection knows, and another way may show other folders (SPEC
    /// §8.12). Nothing is read or changed until a person accepts it.
    FilesAnotherWay,
    /// `Unreachable`: the computer's file server is offered and did not
    /// start. Another way is not taken by itself.
    FilesFailed,
    /// `Unsupported`: no way of encrypting that both sides know.
    NoCommonEncryption,
}

impl Reason {
    /// A stable code for the reason, in the same spirit as
    /// [`ErrorKind::code`].
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotAFolder => "not_a_folder",
            Self::IsAFolder => "is_a_folder",
            Self::FolderNotEmpty => "folder_not_empty",
            Self::AlreadyExists => "already_exists",
            Self::VersionMismatch => "version_mismatch",
            Self::SizeMismatch => "size_mismatch",
            Self::Name(violation) => violation.code(),
            Self::InvalidPath => "invalid_path",
            Self::MissingAbility => "missing_ability",
            Self::IsALink => "is_a_link",
            Self::AnotherDisk => "another_disk",
            Self::Damaged => "damaged",
            Self::Timeout => "timeout",
            Self::NotRestartable => "not_restartable",
            Self::Injected => "injected",
            Self::DiskError => "disk_error",
            Self::UntrustedCertificate => "untrusted_certificate",
            Self::TailscaleOff => "tailscale_off",
            Self::FolderNotPicked => "folder_not_picked",
            Self::ShareLevel => "share_level",
            Self::SharesNotListed => "shares_not_listed",
            Self::HostKeyUnknown => "host_key_unknown",
            Self::HostKeyChanged => "host_key_changed",
            Self::SignInMethod => "sign_in_method",
            Self::SignInMore => "sign_in_more",
            Self::NoShell => "no_shell",
            Self::NoFiles => "no_files",
            Self::FilesAnotherWay => "files_another_way",
            Self::FilesFailed => "files_failed",
            Self::NoCommonEncryption => "no_common_encryption",
        }
    }
}

/// Why a store cannot hold a name (SPEC §6.5). Ferry never rewrites a name
/// to make it fit; the file is skipped and reported with one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NameViolation {
    /// One of `\ / : * ? " < > |`.
    ForbiddenCharacter,
    /// A control character.
    ControlCharacter,
    /// The name ends with a dot.
    TrailingDot,
    /// The name ends with a space.
    TrailingSpace,
    /// A reserved Windows device name such as `CON` or `LPT1`.
    ReservedName,
    /// One name is longer than the store allows.
    NameTooLong,
    /// The whole path is longer than the store allows.
    PathTooLong,
}

impl NameViolation {
    /// A stable code for the violation.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ForbiddenCharacter => "name_forbidden_character",
            Self::ControlCharacter => "name_control_character",
            Self::TrailingDot => "name_trailing_dot",
            Self::TrailingSpace => "name_trailing_space",
            Self::ReservedName => "name_reserved",
            Self::NameTooLong => "name_too_long",
            Self::PathTooLong => "path_too_long",
        }
    }
}

/// A storage failure: a kind, a stable code, whether trying again may help,
/// and optional detail (ARCHITECTURE §5.1).
///
/// The message is for the log. It names what happened in plain words and
/// never carries a credential, a token or file contents (ARCHITECTURE §5.3).
/// Apps choose their wording from [`Error::kind`] and [`Error::reason`].
///
/// Cloning is cheap; the underlying cause is shared.
#[derive(Clone)]
pub struct Error {
    kind: ErrorKind,
    reason: Option<Reason>,
    retryable: bool,
    retry_after: Option<Duration>,
    path: Option<RelPath>,
    message: Arc<str>,
    source: Option<Arc<dyn std::error::Error + Send + Sync + 'static>>,
}

macro_rules! constructors {
    ($($(#[$doc:meta])* $name:ident => $kind:ident;)*) => {
        $(
            $(#[$doc])*
            #[must_use]
            pub fn $name(message: impl Into<String>) -> Self {
                Self::new(ErrorKind::$kind, message)
            }
        )*
    };
}

impl Error {
    /// An error of `kind`. Retryable when the kind usually is
    /// ([`ErrorKind::retryable_by_default`]).
    #[must_use]
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            reason: None,
            retryable: kind.retryable_by_default(),
            retry_after: None,
            path: None,
            message: Arc::from(message.into()),
            source: None,
        }
    }

    constructors! {
        /// Credentials rejected or expired.
        auth => Auth;
        /// Host not found, refused, or timed out. Retryable.
        unreachable => Unreachable;
        /// The path does not exist.
        not_found => NotFound;
        /// The store or the system refused access.
        permission => Permission;
        /// A precondition failed.
        conflict => Conflict;
        /// The store cannot do this.
        unsupported => Unsupported;
        /// Data failed verification.
        corrupt => Corrupt;
        /// The store is full or rate-limited. Retryable.
        quota => Quota;
        /// A vault or the app is locked.
        locked => Locked;
        /// A bug.
        internal => Internal;
    }

    /// The user or the system cancelled.
    #[must_use]
    pub fn cancelled() -> Self {
        Self::new(ErrorKind::Cancelled, "cancelled")
    }

    /// "No such path", with the path attached.
    #[must_use]
    pub fn not_found_at(path: &RelPath) -> Self {
        Self::not_found("no such file or folder").with_path(path)
    }

    /// The store lacks the ability an operation needs.
    #[must_use]
    pub fn missing_ability(what: &str) -> Self {
        Self::unsupported(format!("this store cannot {what}")).with_reason(Reason::MissingAbility)
    }

    /// No progress within `after`. `Unreachable`, so it is retried and then
    /// shown as waiting, not failed (ARCHITECTURE §6.4).
    #[must_use]
    pub fn timeout(after: Duration) -> Self {
        Self::unreachable(format!("no progress for {} ms", after.as_millis()))
            .with_reason(Reason::Timeout)
    }

    /// Attaches the path the failure is about.
    #[must_use]
    pub fn with_path(mut self, path: &RelPath) -> Self {
        self.path = Some(path.clone());
        self
    }

    /// Attaches the path unless a more specific one is already there.
    #[must_use]
    pub fn or_path(mut self, path: &RelPath) -> Self {
        if self.path.is_none() {
            self.path = Some(path.clone());
        }
        self
    }

    /// Attaches a finer reason.
    #[must_use]
    pub fn with_reason(mut self, reason: Reason) -> Self {
        self.reason = Some(reason);
        self
    }

    /// Overrides whether trying again may help.
    #[must_use]
    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    /// Records how long the store asked the caller to wait (a rate limit's
    /// `Retry-After`). The retry layer waits at least this long.
    #[must_use]
    pub fn with_retry_after(mut self, wait: Duration) -> Self {
        self.retry_after = Some(wait);
        self
    }

    /// Attaches the underlying cause, for the log.
    #[must_use]
    pub fn with_source(mut self, source: impl std::error::Error + Send + Sync + 'static) -> Self {
        self.source = Some(Arc::new(source));
        self
    }

    /// A failure of a disk, where the disk is a server's: it did not answer.
    pub(crate) fn of_a_server(mut self) -> Self {
        self.kind = ErrorKind::Unreachable;
        self.reason = None;
        self.retryable = true;
        self
    }

    /// What went wrong.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The stable code of the kind ([`ErrorKind::code`]).
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.kind.code()
    }

    /// The finer reason, when there is one.
    #[must_use]
    pub fn reason(&self) -> Option<Reason> {
        self.reason
    }

    /// Whether repeating the same request might succeed.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        self.retryable
    }

    /// How long the store asked the caller to wait before trying again.
    #[must_use]
    pub fn retry_after(&self) -> Option<Duration> {
        self.retry_after
    }

    /// The path the failure is about, relative to the location root.
    #[must_use]
    pub fn path(&self) -> Option<&RelPath> {
        self.path.as_ref()
    }

    /// The message, for the log only.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Whether a rename failed because the place is on another disk
    /// ([`Reason::AnotherDisk`]).
    #[must_use]
    pub fn is_another_disk(&self) -> bool {
        self.reason == Some(Reason::AnotherDisk)
    }

    /// Whether this is a missing path.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        self.kind == ErrorKind::NotFound
    }

    /// Maps a local file-system failure to a kind.
    ///
    /// Used by the device-folder backend and available to any backend that
    /// touches local files. The mapping is part of the contract and is
    /// tested: a full disk must be `Quota`, a missing path `NotFound`.
    #[must_use]
    pub fn from_io(error: std::io::Error) -> Self {
        use std::io::ErrorKind as Io;
        let (kind, reason) = match error.kind() {
            Io::NotFound => (ErrorKind::NotFound, None),
            Io::PermissionDenied | Io::ReadOnlyFilesystem => (ErrorKind::Permission, None),
            Io::AlreadyExists => (ErrorKind::Conflict, Some(Reason::AlreadyExists)),
            Io::DirectoryNotEmpty => (ErrorKind::Conflict, Some(Reason::FolderNotEmpty)),
            Io::NotADirectory => (ErrorKind::Conflict, Some(Reason::NotAFolder)),
            Io::IsADirectory => (ErrorKind::Conflict, Some(Reason::IsAFolder)),
            Io::StorageFull | Io::QuotaExceeded | Io::FileTooLarge => (ErrorKind::Quota, None),
            Io::InvalidFilename => (
                ErrorKind::Unsupported,
                Some(Reason::Name(NameViolation::NameTooLong)),
            ),
            Io::CrossesDevices => (ErrorKind::Unsupported, Some(Reason::AnotherDisk)),
            Io::InvalidInput | Io::Unsupported => (ErrorKind::Unsupported, None),
            Io::TimedOut => (ErrorKind::Unreachable, Some(Reason::Timeout)),
            Io::ConnectionRefused
            | Io::ConnectionReset
            | Io::ConnectionAborted
            | Io::NotConnected
            | Io::HostUnreachable
            | Io::NetworkUnreachable
            | Io::NetworkDown
            | Io::BrokenPipe
            | Io::StaleNetworkFileHandle => (ErrorKind::Unreachable, None),
            Io::Interrupted | Io::WouldBlock | Io::ResourceBusy => (ErrorKind::Unreachable, None),
            Io::UnexpectedEof | Io::InvalidData => (ErrorKind::Corrupt, None),
            _ => unnamed(&error),
        };
        let mut mapped = Self::new(kind, error.to_string());
        // A full disk does not empty itself: do not spin on it.
        if kind == ErrorKind::Quota {
            mapped.retryable = false;
        }
        mapped.reason = reason;
        mapped.with_source(error)
    }
}

/// What the failures mean that the standard library has no name for.
#[cfg(unix)]
fn unnamed(error: &std::io::Error) -> (ErrorKind, Option<Reason>) {
    use rustix::io::Errno;
    match error.raw_os_error().map(Errno::from_raw_os_error) {
        // The server of a network drive does not answer. Linux says "host is
        // down" for a share whose line was cut.
        Some(Errno::HOSTDOWN) => (ErrorKind::Unreachable, None),
        #[cfg(any(target_os = "linux", target_os = "android"))]
        Some(Errno::REMOTEIO | Errno::NOLINK | Errno::NONET | Errno::COMM) => {
            (ErrorKind::Unreachable, None)
        }
        // A disk that fails, or was pulled out. A network drive says the
        // first of them too, which only who knows the folder can tell:
        // `DeviceStore` does.
        Some(Errno::IO | Errno::NXIO | Errno::NODEV) => {
            (ErrorKind::Corrupt, Some(Reason::DiskError))
        }
        _ => (ErrorKind::Internal, None),
    }
}

#[cfg(not(unix))]
fn unnamed(_error: &std::io::Error) -> (ErrorKind, Option<Reason>) {
    (ErrorKind::Internal, None)
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Error");
        s.field("kind", &self.kind);
        if let Some(reason) = self.reason {
            s.field("reason", &reason);
        }
        s.field("retryable", &self.retryable);
        if let Some(wait) = self.retry_after {
            s.field("retry_after", &wait);
        }
        if let Some(path) = &self.path {
            s.field("path", path);
        }
        s.field("message", &self.message);
        s.finish()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind.code())?;
        if let Some(reason) = self.reason {
            write!(f, "/{}", reason.code())?;
        }
        write!(f, ": {}", self.message)?;
        if let Some(path) = &self.path {
            write!(f, " ({path:?})")?;
        }
        Ok(())
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_deref()
            .map(|source| source as &(dyn std::error::Error + 'static))
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::from_io(error)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::HashSet;
    use std::error::Error as _;
    use std::io;

    use super::*;

    #[test]
    fn codes_are_unique_stable_and_round_trip() {
        let codes: HashSet<_> = ErrorKind::ALL.iter().map(|kind| kind.code()).collect();
        assert_eq!(codes.len(), ErrorKind::ALL.len());
        for kind in ErrorKind::ALL {
            assert_eq!(ErrorKind::from_code(kind.code()), Some(kind));
        }
        assert_eq!(ErrorKind::from_code("nope"), None);
        // Spelled out: these strings are public surface (SPEC §24.3).
        assert_eq!(
            ErrorKind::ALL.map(ErrorKind::code),
            [
                "auth",
                "unreachable",
                "not_found",
                "permission",
                "conflict",
                "unsupported",
                "corrupt",
                "quota",
                "locked",
                "cancelled",
                "internal"
            ]
        );
    }

    #[test]
    fn only_unreachable_and_quota_retry_by_default() {
        for kind in ErrorKind::ALL {
            let expected = matches!(kind, ErrorKind::Unreachable | ErrorKind::Quota);
            assert_eq!(Error::new(kind, "x").is_retryable(), expected, "{kind}");
        }
        assert!(Error::conflict("x").with_retryable(true).is_retryable());
        assert!(!Error::unreachable("x").with_retryable(false).is_retryable());
    }

    #[test]
    fn waiting_is_unreachable_or_locked() {
        for kind in ErrorKind::ALL {
            let expected = matches!(kind, ErrorKind::Unreachable | ErrorKind::Locked);
            assert_eq!(kind.is_waiting(), expected, "{kind}");
        }
    }

    /// SPEC §6.13: a server that is gone is waited for, and a disk that
    /// fails is neither that nor a mistake of Ferry's.
    #[cfg(unix)]
    #[test]
    fn what_the_system_says_of_a_lost_server_or_disk_has_a_true_name() {
        use rustix::io::Errno;
        let of = |errno: Errno| {
            let error = Error::from_io(io::Error::from(errno));
            (error.kind(), error.reason(), error.is_retryable())
        };
        for errno in [
            Errno::HOSTDOWN,
            Errno::HOSTUNREACH,
            Errno::NETDOWN,
            Errno::NETUNREACH,
            Errno::NOTCONN,
            Errno::CONNRESET,
            Errno::CONNABORTED,
            Errno::CONNREFUSED,
            Errno::PIPE,
            Errno::STALE,
        ] {
            let expected = (ErrorKind::Unreachable, None, true);
            assert_eq!(of(errno), expected, "{errno}");
        }
        let timeout = (ErrorKind::Unreachable, Some(Reason::Timeout), true);
        assert_eq!(of(Errno::TIMEDOUT), timeout);
        for errno in [Errno::IO, Errno::NXIO, Errno::NODEV] {
            let expected = (ErrorKind::Corrupt, Some(Reason::DiskError), false);
            assert_eq!(of(errno), expected, "{errno}");
        }
        assert_eq!(of(Errno::NOSYS).0, ErrorKind::Unsupported);
    }

    #[test]
    fn a_timeout_is_unreachable_and_retryable() {
        let err = Error::timeout(Duration::from_secs(30));
        assert_eq!(err.kind(), ErrorKind::Unreachable);
        assert_eq!(err.reason(), Some(Reason::Timeout));
        assert!(err.is_retryable());
    }

    #[test]
    fn detail_is_carried_and_displayed() {
        let path = RelPath::new("a/b").unwrap();
        let err = Error::conflict("changed underneath")
            .with_path(&path)
            .with_reason(Reason::VersionMismatch)
            .with_retry_after(Duration::from_secs(2));
        assert_eq!(err.path(), Some(&path));
        assert_eq!(err.retry_after(), Some(Duration::from_secs(2)));
        assert_eq!(
            err.to_string(),
            "conflict/version_mismatch: changed underneath (\"a/b\")"
        );
        let other = RelPath::new("c").unwrap();
        assert_eq!(err.clone().or_path(&other).path(), Some(&path));
        assert_eq!(Error::cancelled().or_path(&other).path(), Some(&other));
    }

    #[test]
    fn io_errors_map_to_the_right_kinds() {
        let cases = [
            (io::ErrorKind::NotFound, ErrorKind::NotFound, None),
            (io::ErrorKind::PermissionDenied, ErrorKind::Permission, None),
            (
                io::ErrorKind::ReadOnlyFilesystem,
                ErrorKind::Permission,
                None,
            ),
            (
                io::ErrorKind::AlreadyExists,
                ErrorKind::Conflict,
                Some(Reason::AlreadyExists),
            ),
            (
                io::ErrorKind::DirectoryNotEmpty,
                ErrorKind::Conflict,
                Some(Reason::FolderNotEmpty),
            ),
            (
                io::ErrorKind::NotADirectory,
                ErrorKind::Conflict,
                Some(Reason::NotAFolder),
            ),
            (
                io::ErrorKind::IsADirectory,
                ErrorKind::Conflict,
                Some(Reason::IsAFolder),
            ),
            (io::ErrorKind::StorageFull, ErrorKind::Quota, None),
            (io::ErrorKind::QuotaExceeded, ErrorKind::Quota, None),
            (
                io::ErrorKind::TimedOut,
                ErrorKind::Unreachable,
                Some(Reason::Timeout),
            ),
            (
                io::ErrorKind::ConnectionRefused,
                ErrorKind::Unreachable,
                None,
            ),
            (io::ErrorKind::UnexpectedEof, ErrorKind::Corrupt, None),
            (io::ErrorKind::Other, ErrorKind::Internal, None),
        ];
        for (from, kind, reason) in cases {
            let err = Error::from(io::Error::new(from, "x"));
            assert_eq!(err.kind(), kind, "{from:?}");
            assert_eq!(err.reason(), reason, "{from:?}");
            assert!(err.source().is_some());
        }
        assert!(
            !Error::from(io::Error::from(io::ErrorKind::StorageFull)).is_retryable(),
            "a full disk is not retried"
        );
        assert!(Error::from(io::Error::from(io::ErrorKind::TimedOut)).is_retryable());
    }

    #[test]
    fn every_reason_has_a_distinct_code() {
        let reasons = [
            Reason::NotAFolder,
            Reason::IsAFolder,
            Reason::FolderNotEmpty,
            Reason::AlreadyExists,
            Reason::VersionMismatch,
            Reason::SizeMismatch,
            Reason::InvalidPath,
            Reason::MissingAbility,
            Reason::IsALink,
            Reason::AnotherDisk,
            Reason::Timeout,
            Reason::NotRestartable,
            Reason::Injected,
            Reason::UntrustedCertificate,
            Reason::Damaged,
            Reason::TailscaleOff,
            Reason::FolderNotPicked,
            Reason::Name(NameViolation::ForbiddenCharacter),
            Reason::Name(NameViolation::ControlCharacter),
            Reason::Name(NameViolation::TrailingDot),
            Reason::Name(NameViolation::TrailingSpace),
            Reason::Name(NameViolation::ReservedName),
            Reason::Name(NameViolation::NameTooLong),
            Reason::Name(NameViolation::PathTooLong),
        ];
        let codes: HashSet<_> = reasons.iter().map(|reason| reason.code()).collect();
        assert_eq!(codes.len(), reasons.len());
    }
}
