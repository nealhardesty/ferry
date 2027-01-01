//! SMB failures as Ferry's error kinds (ARCHITECTURE §5.1).
//!
//! The mapping is a table, in two steps: the server's NTSTATUS code first,
//! because it is the most exact thing known, and the client library's own
//! classification for everything that never reached a server (a refused
//! connection, a timeout, a failed signature). The split between
//! `Unreachable` and the rest is what keeps "waiting" apart from "failed"
//! (SPEC §16.3), so every row here has a test.

use smb2::ErrorKind as SmbKind;

use crate::ability::NameRules;
use crate::error::{Error, ErrorKind, NameViolation, Reason};
use crate::path::RelPath;

/// NTSTATUS codes this backend maps itself. Named here, rather than taken
/// from the client library, so that the table does not change meaning when
/// the library adds or renames one.
pub(super) mod status {
    pub(crate) const INVALID_PARAMETER: u32 = 0xC000_000D;
    pub(crate) const NO_SUCH_DEVICE: u32 = 0xC000_000E;
    pub(crate) const NO_SUCH_FILE: u32 = 0xC000_000F;
    pub(crate) const INVALID_DEVICE_REQUEST: u32 = 0xC000_0010;
    pub(crate) const ACCESS_DENIED: u32 = 0xC000_0022;
    pub(crate) const OBJECT_NAME_INVALID: u32 = 0xC000_0033;
    pub(crate) const OBJECT_NAME_NOT_FOUND: u32 = 0xC000_0034;
    pub(crate) const OBJECT_NAME_COLLISION: u32 = 0xC000_0035;
    pub(crate) const OBJECT_PATH_INVALID: u32 = 0xC000_0039;
    pub(crate) const OBJECT_PATH_NOT_FOUND: u32 = 0xC000_003A;
    pub(crate) const OBJECT_PATH_SYNTAX_BAD: u32 = 0xC000_003B;
    pub(crate) const SHARING_VIOLATION: u32 = 0xC000_0043;
    pub(crate) const QUOTA_EXCEEDED: u32 = 0xC000_0044;
    pub(crate) const FILE_LOCK_CONFLICT: u32 = 0xC000_0054;
    pub(crate) const DELETE_PENDING: u32 = 0xC000_0056;
    pub(crate) const LOGON_FAILURE: u32 = 0xC000_006D;
    pub(crate) const ACCOUNT_RESTRICTION: u32 = 0xC000_006E;
    pub(crate) const INVALID_LOGON_HOURS: u32 = 0xC000_006F;
    pub(crate) const INVALID_WORKSTATION: u32 = 0xC000_0070;
    pub(crate) const PASSWORD_EXPIRED: u32 = 0xC000_0071;
    pub(crate) const ACCOUNT_DISABLED: u32 = 0xC000_0072;
    pub(crate) const DISK_FULL: u32 = 0xC000_007F;
    pub(crate) const INSUFFICIENT_RESOURCES: u32 = 0xC000_009A;
    pub(crate) const MEDIA_WRITE_PROTECTED: u32 = 0xC000_00A2;
    pub(crate) const IO_TIMEOUT: u32 = 0xC000_00B5;
    pub(crate) const FILE_IS_A_DIRECTORY: u32 = 0xC000_00BA;
    pub(crate) const NOT_SUPPORTED: u32 = 0xC000_00BB;
    pub(crate) const BAD_NETWORK_PATH: u32 = 0xC000_00BE;
    pub(crate) const NETWORK_NAME_DELETED: u32 = 0xC000_00C9;
    pub(crate) const NETWORK_ACCESS_DENIED: u32 = 0xC000_00CA;
    pub(crate) const BAD_NETWORK_NAME: u32 = 0xC000_00CC;
    pub(crate) const REQUEST_NOT_ACCEPTED: u32 = 0xC000_00D0;
    pub(crate) const NOT_SAME_DEVICE: u32 = 0xC000_00D4;
    pub(crate) const DIRECTORY_NOT_EMPTY: u32 = 0xC000_0101;
    pub(crate) const NOT_A_DIRECTORY: u32 = 0xC000_0103;
    pub(crate) const NAME_TOO_LONG: u32 = 0xC000_0106;
    pub(crate) const CANCELLED: u32 = 0xC000_0120;
    pub(crate) const CANNOT_DELETE: u32 = 0xC000_0121;
    pub(crate) const FILE_DELETED: u32 = 0xC000_0123;
    pub(crate) const FILE_CLOSED: u32 = 0xC000_0128;
    pub(crate) const ACCOUNT_EXPIRED: u32 = 0xC000_0193;
    pub(crate) const USER_SESSION_DELETED: u32 = 0xC000_0203;
    pub(crate) const INSUFF_SERVER_RESOURCES: u32 = 0xC000_0205;
    pub(crate) const CONNECTION_DISCONNECTED: u32 = 0xC000_020C;
    pub(crate) const CONNECTION_RESET: u32 = 0xC000_020D;
    pub(crate) const PASSWORD_MUST_CHANGE: u32 = 0xC000_0224;
    pub(crate) const ACCOUNT_LOCKED_OUT: u32 = 0xC000_0234;
    pub(crate) const PATH_NOT_COVERED: u32 = 0xC000_0257;
    pub(crate) const VOLUME_DISMOUNTED: u32 = 0xC000_026E;
    pub(crate) const NETWORK_SESSION_EXPIRED: u32 = 0xC000_035C;
    pub(crate) const FILE_SYSTEM_LIMITATION: u32 = 0xC000_0427;
    pub(crate) const NOT_IMPLEMENTED: u32 = 0xC000_0002;
}

/// What one failure means to Ferry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Verdict {
    pub(super) kind: ErrorKind,
    pub(super) reason: Option<Reason>,
    /// `None` keeps the kind's default.
    pub(super) retryable: Option<bool>,
}

const fn verdict(kind: ErrorKind) -> Verdict {
    Verdict {
        kind,
        reason: None,
        retryable: None,
    }
}

const fn because(kind: ErrorKind, reason: Reason) -> Verdict {
    Verdict {
        kind,
        reason: Some(reason),
        retryable: None,
    }
}

const fn retrying(mut v: Verdict, retryable: bool) -> Verdict {
    v.retryable = Some(retryable);
    v
}

/// The verdict for a server's NTSTATUS code, where the code decides.
pub(super) fn for_status(code: u32) -> Option<Verdict> {
    use ErrorKind as K;
    use status as s;
    Some(match code {
        // The sign-in itself was refused.
        s::LOGON_FAILURE
        | s::ACCOUNT_RESTRICTION
        | s::INVALID_LOGON_HOURS
        | s::INVALID_WORKSTATION
        | s::PASSWORD_EXPIRED
        | s::ACCOUNT_DISABLED
        | s::ACCOUNT_EXPIRED
        | s::PASSWORD_MUST_CHANGE
        | s::ACCOUNT_LOCKED_OUT => verdict(K::Auth),

        // Signed in, and refused this.
        s::ACCESS_DENIED
        | s::NETWORK_ACCESS_DENIED
        | s::CANNOT_DELETE
        | s::MEDIA_WRITE_PROTECTED => verdict(K::Permission),

        // Nothing there. A missing share is a missing path too.
        s::NO_SUCH_FILE
        | s::NO_SUCH_DEVICE
        | s::OBJECT_NAME_NOT_FOUND
        | s::OBJECT_PATH_NOT_FOUND
        | s::OBJECT_PATH_INVALID
        | s::BAD_NETWORK_NAME
        | s::FILE_DELETED => verdict(K::NotFound),

        s::OBJECT_NAME_COLLISION => because(K::Conflict, Reason::AlreadyExists),
        s::FILE_IS_A_DIRECTORY => because(K::Conflict, Reason::IsAFolder),
        s::NOT_A_DIRECTORY => because(K::Conflict, Reason::NotAFolder),
        s::DIRECTORY_NOT_EMPTY => because(K::Conflict, Reason::FolderNotEmpty),

        // Someone else has the file open, or it is on its way out. That
        // passes by itself, so it is worth another try.
        s::SHARING_VIOLATION | s::FILE_LOCK_CONFLICT | s::DELETE_PENDING => {
            retrying(verdict(K::Conflict), true)
        }

        // Full does not empty itself; busy does.
        s::DISK_FULL | s::QUOTA_EXCEEDED => retrying(verdict(K::Quota), false),
        s::INSUFFICIENT_RESOURCES | s::INSUFF_SERVER_RESOURCES | s::REQUEST_NOT_ACCEPTED => {
            verdict(K::Quota)
        }

        // The session or the share went away under us.
        s::NETWORK_NAME_DELETED
        | s::USER_SESSION_DELETED
        | s::NETWORK_SESSION_EXPIRED
        | s::BAD_NETWORK_PATH
        | s::CONNECTION_DISCONNECTED
        | s::CONNECTION_RESET
        | s::VOLUME_DISMOUNTED
        | s::FILE_CLOSED => verdict(K::Unreachable),
        s::IO_TIMEOUT => because(K::Unreachable, Reason::Timeout),

        s::OBJECT_NAME_INVALID => because(
            K::Unsupported,
            Reason::Name(NameViolation::ForbiddenCharacter),
        ),
        s::NAME_TOO_LONG => because(K::Unsupported, Reason::Name(NameViolation::NameTooLong)),
        s::OBJECT_PATH_SYNTAX_BAD => because(K::Unsupported, Reason::InvalidPath),
        s::NOT_SAME_DEVICE => because(K::Unsupported, Reason::AnotherDisk),
        s::NOT_SUPPORTED
        | s::NOT_IMPLEMENTED
        | s::INVALID_DEVICE_REQUEST
        | s::INVALID_PARAMETER
        | s::FILE_SYSTEM_LIMITATION
        | s::PATH_NOT_COVERED => verdict(K::Unsupported),

        s::CANCELLED => verdict(K::Cancelled),
        _ => return None,
    })
}

/// The verdict for the client library's own classification, used when no
/// status code decided.
pub(super) fn for_kind(kind: SmbKind) -> Verdict {
    use ErrorKind as K;
    match kind {
        // A named account answered with a guest session is a wrong
        // password on a server that maps failed sign-ins to guest.
        SmbKind::AuthRequired | SmbKind::GuestSessionRefused | SmbKind::SigningRequired => {
            verdict(K::Auth)
        }
        SmbKind::AccessDenied => verdict(K::Permission),
        SmbKind::NotFound => verdict(K::NotFound),
        SmbKind::AlreadyExists => because(K::Conflict, Reason::AlreadyExists),
        SmbKind::IsADirectory => because(K::Conflict, Reason::IsAFolder),
        SmbKind::NotADirectory => because(K::Conflict, Reason::NotAFolder),
        SmbKind::SharingViolation => retrying(verdict(K::Conflict), true),
        SmbKind::ResumeRefused | SmbKind::FileChanged => verdict(K::Conflict),
        SmbKind::DiskFull => retrying(verdict(K::Quota), false),
        SmbKind::ConnectionLost
        | SmbKind::SessionExpired
        | SmbKind::HostLookupFailed
        | SmbKind::DfsTargetUnreachable
        | SmbKind::Io => verdict(K::Unreachable),
        SmbKind::TimedOut => because(K::Unreachable, Reason::Timeout),
        SmbKind::Cancelled => verdict(K::Cancelled),
        // A response that fails its signature, or a negotiation the server
        // will not confirm, is data that failed verification: reported,
        // never retried silently.
        SmbKind::InvalidData | SmbKind::SignatureInvalid | SmbKind::NegotiateValidationFailed => {
            verdict(K::Corrupt)
        }
        SmbKind::InvalidName => because(
            K::Unsupported,
            Reason::Name(NameViolation::ForbiddenCharacter),
        ),
        SmbKind::Unsupported
        | SmbKind::DfsReferral
        | SmbKind::DfsTargetNotAllowed
        | SmbKind::TooLarge => verdict(K::Unsupported),
        _ => verdict(K::Internal),
    }
}

/// The verdict for a failure of the client library.
pub(super) fn judge(error: &smb2::Error) -> Verdict {
    if let Some(found) = error.status().and_then(|status| for_status(status.0)) {
        return found;
    }
    if let smb2::Error::Io(io) = error {
        // A socket error is a network error, except for the few kinds that
        // say otherwise.
        return match io.kind() {
            std::io::ErrorKind::TimedOut => because(ErrorKind::Unreachable, Reason::Timeout),
            std::io::ErrorKind::PermissionDenied => verdict(ErrorKind::Permission),
            _ => verdict(ErrorKind::Unreachable),
        };
    }
    // "Nothing on the wire for so long" is a deadline that passed, whatever
    // the library files it under.
    if matches!(error, smb2::Error::ServerUnresponsive { .. }) {
        return because(ErrorKind::Unreachable, Reason::Timeout);
    }
    for_kind(error.kind())
}

/// Whether a failure means the share is closed while the connection
/// lives on: the share was removed from the server, or the server closed
/// the tree. Opening the share again is the cure, and what that answers
/// (`NotFound` for a share that is gone) is the truth.
pub(super) fn ends_the_share(error: &smb2::Error) -> bool {
    error.status().map(|status| status.0) == Some(status::NETWORK_NAME_DELETED)
}

/// Whether the connection is finished after this failure, so that the next
/// call must dial again.
pub(super) fn ends_the_connection(error: &smb2::Error) -> bool {
    if let Some(status) = error.status() {
        return matches!(
            status.0,
            status::USER_SESSION_DELETED
                | status::NETWORK_SESSION_EXPIRED
                | status::CONNECTION_DISCONNECTED
                | status::CONNECTION_RESET
        );
    }
    matches!(
        error.kind(),
        SmbKind::ConnectionLost
            | SmbKind::TimedOut
            | SmbKind::SessionExpired
            | SmbKind::Io
            | SmbKind::SignatureInvalid
            | SmbKind::NegotiateValidationFailed
    )
}

/// Whether a connect failed only because the link could not be encrypted.
pub(super) fn is_no_encryption(error: &smb2::Error) -> bool {
    matches!(
        error,
        smb2::Error::EncryptionRequired | smb2::Error::EncryptionUnavailable { .. }
    )
}

/// Whether a failure is the network's, so that another address is worth
/// trying.
#[cfg(test)]
pub(super) fn is_unreachable(error: &smb2::Error) -> bool {
    judge(error).kind == ErrorKind::Unreachable
}

/// A failure of the client library as a Ferry error. The message is the
/// library's own text, which names status codes and addresses and never a
/// credential.
pub(super) fn map(error: smb2::Error) -> Error {
    let found = judge(&error);
    build(found, error.to_string()).with_source(error)
}

/// As [`map`], with the path the call was about. Where the server refused
/// the name itself, the reason says which rule the name breaks, as far as
/// that can be told from the name.
pub(super) fn map_at(error: smb2::Error, path: &RelPath) -> Error {
    let mut found = judge(&error);
    if found.reason == Some(Reason::Name(NameViolation::ForbiddenCharacter))
        && let Err(violation) = NameRules::portable().check_path(path)
    {
        found.reason = Some(Reason::Name(violation));
    }
    build(found, error.to_string())
        .with_source(error)
        .with_path(path)
}

fn build(found: Verdict, message: String) -> Error {
    let mut mapped = Error::new(found.kind, message);
    if let Some(reason) = found.reason {
        mapped = mapped.with_reason(reason);
    }
    if let Some(retryable) = found.retryable {
        mapped = mapped.with_retryable(retryable);
    }
    mapped
}
