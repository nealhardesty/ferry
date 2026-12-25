//! Turning the core's own errors into the one error the apps see
//! (ARCHITECTURE §5.1), and the clock.
//!
//! Every crate below this one has its own error type. Each is mapped here,
//! once, so a call group never decides a kind by itself. The code of a
//! mapped error says where it came from: `store.not_found`,
//! `store.conflict.already_exists`, `db.in-use`.

use std::time::{SystemTime, UNIX_EPOCH};

use ferry_store::RelPath;

use crate::error::{ErrorKind, FerryError};

/// Now, in Unix milliseconds: the form every record carries a time in
/// (ARCHITECTURE §8). `ferry-db` has no clock; this is the one it is given.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// A storage kind as a boundary kind. The two lists are the same list
/// (ARCHITECTURE §5.1); a kind added below and not yet here is a bug, and
/// is reported as one.
pub(crate) fn kind_of(kind: ferry_store::ErrorKind) -> ErrorKind {
    use ferry_store::ErrorKind as Store;
    match kind {
        Store::Auth => ErrorKind::Auth,
        Store::Unreachable => ErrorKind::Unreachable,
        Store::NotFound => ErrorKind::NotFound,
        Store::Permission => ErrorKind::Permission,
        Store::Conflict => ErrorKind::Conflict,
        Store::Unsupported => ErrorKind::Unsupported,
        Store::Corrupt => ErrorKind::Corrupt,
        Store::Quota => ErrorKind::Quota,
        Store::Locked => ErrorKind::Locked,
        Store::Cancelled => ErrorKind::Cancelled,
        _ => ErrorKind::Internal,
    }
}

impl From<ferry_store::Error> for FerryError {
    fn from(error: ferry_store::Error) -> Self {
        let code = match error.reason() {
            Some(reason) => format!("store.{}.{}", error.kind().code(), reason.code()),
            None => format!("store.{}", error.kind().code()),
        };
        let mut out = Self::new(kind_of(error.kind()), &crate::codes::stable(code))
            .with_retryable(error.is_retryable())
            .with_message(error.message());
        if let Some(path) = error.path() {
            out = out.with_path(path.as_str());
        }
        out
    }
}

impl From<ferry_db::Error> for FerryError {
    fn from(error: ferry_db::Error) -> Self {
        use ferry_db::Error as Db;
        let busy = error.is_busy();
        let (kind, code) = match &error {
            Db::NotFound { .. } => (ErrorKind::NotFound, "db.not-found"),
            Db::InUse(_) => (ErrorKind::Conflict, "db.in-use"),
            Db::Duplicate(_) => (ErrorKind::Conflict, "db.duplicate"),
            Db::SchemaTooNew { .. } => (ErrorKind::Unsupported, "db.schema.too-new"),
            Db::NotFerry { .. } => (ErrorKind::Conflict, "db.not-ferry"),
            Db::Migration { .. } => (ErrorKind::Internal, "db.migration"),
            Db::Unreadable { .. } => (ErrorKind::Corrupt, "db.unreadable"),
            Db::Io { source, path, .. } => {
                return Self::from_io("db.io", path, source);
            }
            Db::Invalid(_) => (ErrorKind::Internal, "db.invalid"),
            _ if busy => (ErrorKind::Internal, "db.busy"),
            _ => (ErrorKind::Internal, "db.sqlite"),
        };
        // An in-use or duplicate row does not become free by waiting.
        Self::new(kind, code)
            .with_retryable(busy)
            .with_message(&error)
    }
}

/// A path as the app gave it, as a path inside a location.
///
/// The apps write paths as the documents do (ARCHITECTURE §8): relative to
/// the location's root, `/`-separated, the root being the empty string. A
/// leading or trailing slash is forgiven here, because people type them.
///
/// # Errors
///
/// `Unsupported`, code `store.unsupported.invalid_path`, for a path with
/// `..`, an empty part or a character no store can hold.
pub(crate) fn rel_path(text: &str) -> Result<RelPath, FerryError> {
    let trimmed = text.trim_matches('/');
    RelPath::new(trimmed).map_err(|error| FerryError::from(error).with_path(text))
}

/// The result of a blocking task, with a panic turned into an error.
pub(crate) fn joined<T>(
    result: Result<Result<T, FerryError>, tokio::task::JoinError>,
) -> Result<T, FerryError> {
    match result {
        Ok(result) => result,
        Err(error) if error.is_cancelled() => Err(FerryError::cancelled()),
        Err(error) => Err(FerryError::internal("core.task.panicked", error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storage_error_keeps_its_kind_reason_and_path() {
        let path = RelPath::new("a/b.txt").unwrap();
        let error: FerryError = ferry_store::Error::conflict("taken")
            .with_reason(ferry_store::Reason::AlreadyExists)
            .with_path(&path)
            .into();
        assert_eq!(error.kind(), ErrorKind::Conflict);
        let detail = error.detail();
        assert_eq!(detail.code, "store.conflict.already_exists");
        assert_eq!(detail.path.as_deref(), Some("a/b.txt"));
        assert_eq!(detail.message.as_deref(), Some("taken"));
    }

    #[test]
    fn a_certificate_nobody_trusts_has_one_stable_code() {
        // SPEC §8.7: the app recognises it by code, shows the certificate
        // and offers to trust it. Whatever kind the backend filed it
        // under, and through whichever crate it came, the code is one.
        let from_store: FerryError = ferry_store::Error::permission("not trusted (UnknownIssuer)")
            .with_reason(ferry_store::Reason::UntrustedCertificate)
            .with_retryable(false)
            .into();
        assert_eq!(from_store.kind(), ErrorKind::Permission);
        assert_eq!(from_store.detail().code, "store.tls.untrusted");
        assert!(!from_store.detail().retryable);

        let through_ops: FerryError = ferry_ops::OpsError::from(
            ferry_store::Error::permission("not trusted")
                .with_reason(ferry_store::Reason::UntrustedCertificate),
        )
        .into();
        assert_eq!(through_ops.detail().code, "store.tls.untrusted");

        // And it survives being handed back down as a store's error, which
        // is how a location's store reaches the engine and the queue.
        let again: FerryError = crate::ops::store_error(&from_store).into();
        assert_eq!(again.detail().code, "store.tls.untrusted");
        assert_eq!(again.kind(), ErrorKind::Permission);

        // Any other refusal is not mistaken for it.
        let plain: FerryError = ferry_store::Error::permission("no").into();
        assert_eq!(plain.detail().code, "store.permission");
    }

    #[test]
    fn every_storage_kind_has_its_own_boundary_kind() {
        for kind in ferry_store::ErrorKind::ALL {
            let error: FerryError = ferry_store::Error::new(kind, "x").into();
            assert_eq!(format!("{:?}", error.kind()), format!("{kind:?}"));
            assert_eq!(error.detail().code, format!("store.{}", kind.code()));
        }
    }

    #[test]
    fn waiting_stays_waiting_across_the_conversion() {
        // SPEC §16.3: unreachable and locked are waiting, never failed.
        let unreachable: FerryError = ferry_store::Error::unreachable("no route").into();
        let locked: FerryError = ferry_store::Error::locked("locked").into();
        assert!(unreachable.is_waiting());
        assert!(locked.is_waiting());
    }

    #[test]
    fn database_errors_are_sorted_into_kinds() {
        let db = ferry_db::Db::open_in_memory().unwrap();
        let missing: FerryError = db
            .connection(ferry_db::ConnectionId(99))
            .unwrap_err()
            .into();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        assert_eq!(missing.detail().code, "db.not-found");
        let invalid: FerryError = ferry_db::Error::Invalid("no").into();
        assert_eq!(invalid.kind(), ErrorKind::Internal);
        let in_use: FerryError = ferry_db::Error::InUse("location").into();
        assert_eq!(in_use.kind(), ErrorKind::Conflict);
        assert!(!in_use.detail().retryable);
    }

    #[test]
    fn paths_forgive_slashes_at_the_ends_and_nothing_else() {
        assert!(rel_path("").unwrap().is_root());
        assert!(rel_path("/").unwrap().is_root());
        assert_eq!(rel_path("/a/b/").unwrap().as_str(), "a/b");
        let error = rel_path("a/../b").unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.detail().path.as_deref(), Some("a/../b"));
    }

    #[test]
    fn the_clock_is_in_this_century() {
        assert!(now_ms() > 1_700_000_000_000);
    }
}
