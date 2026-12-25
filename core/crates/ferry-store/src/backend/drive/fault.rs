//! From Drive's failures to Ferry's error kinds (ARCHITECTURE §5.1).
//!
//! Drive answers a failed request with a status and a JSON body naming a
//! *reason*. The status alone is not enough: 403 is used for a missing
//! permission, for a full account and for "slow down" alike, and the three
//! need three different reactions. The table here is the whole mapping and
//! is tested row by row.

use std::time::Duration;

use serde::Deserialize;

use crate::backend::net;
use crate::error::{Error, ErrorKind, Reason};

#[derive(Debug, Default, Deserialize)]
struct Envelope {
    error: Option<Body>,
}

#[derive(Debug, Default, Deserialize)]
struct Body {
    #[serde(default)]
    message: String,
    #[serde(default)]
    errors: Vec<Detail>,
    /// The newer form of the answer names the cause here instead.
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Detail {
    #[serde(default)]
    reason: String,
}

/// What Drive said went wrong, reduced to what the mapping needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Fault {
    pub(crate) status: u16,
    /// Drive's reason, such as `userRateLimitExceeded`. Empty when the
    /// body named none.
    pub(crate) reason: String,
    pub(crate) message: String,
    /// The `Retry-After` header, in seconds.
    pub(crate) retry_after: Option<Duration>,
}

impl Fault {
    /// Reads a failed answer.
    pub(crate) fn parse(status: u16, retry_after: Option<&str>, body: &[u8]) -> Self {
        let parsed = serde_json::from_slice::<Envelope>(body)
            .ok()
            .and_then(|envelope| envelope.error)
            .unwrap_or_default();
        let reason = parsed
            .errors
            .into_iter()
            .map(|detail| detail.reason)
            .find(|reason| !reason.is_empty())
            .or(parsed.status)
            .unwrap_or_default();
        let retry_after = retry_after
            .and_then(|seconds| seconds.trim().parse::<u64>().ok())
            .map(|seconds| Duration::from_secs(seconds.min(3_600)));
        Self {
            status,
            reason,
            message: parsed.message,
            retry_after,
        }
    }

    /// The error this failure is, by ARCHITECTURE §5.1.
    pub(crate) fn into_error(self) -> Error {
        let (kind, retryable) = self.classify();
        let text = if self.message.is_empty() {
            format!("Drive answered {}", self.status)
        } else if self.reason.is_empty() {
            format!("Drive answered {}: {}", self.status, self.message)
        } else {
            format!(
                "Drive answered {} ({}): {}",
                self.status, self.reason, self.message
            )
        };
        let mut error = Error::new(kind, text).with_retryable(retryable);
        if self.status == 412 {
            error = error.with_reason(Reason::VersionMismatch);
        }
        if let Some(wait) = self.retry_after {
            error = error.with_retry_after(wait);
        }
        error
    }

    /// The kind, and whether trying again can help.
    fn classify(&self) -> (ErrorKind, bool) {
        use ErrorKind as K;
        match (self.status, self.reason.as_str()) {
            // "Slow down": the request was fine and will be fine later.
            (
                403 | 429,
                "userRateLimitExceeded"
                | "rateLimitExceeded"
                | "sharingRateLimitExceeded"
                | "RESOURCE_EXHAUSTED",
            )
            | (429, _) => (K::Quota, true),
            // Out of something that waiting a few seconds will not refill:
            // the account's space, the project's daily allowance, a limit
            // on the number of items.
            (
                403,
                "storageQuotaExceeded"
                | "dailyLimitExceeded"
                | "quotaExceeded"
                | "teamDriveFileLimitExceeded"
                | "activeItemCreationLimitExceeded"
                | "numChildrenInNonRootLimitExceeded"
                | "myDriveHierarchyDepthLimitExceeded"
                | "teamDriveHierarchyTooDeep",
            ) => (K::Quota, false),
            // A Google document has no bytes (SPEC §6.5).
            (403, "fileNotDownloadable" | "fileNotExportable") => (K::Unsupported, false),
            // The token is good for something, but not for this: the scope
            // was not granted. Only signing in again changes that.
            (403, "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT") => {
                (K::Auth, false)
            }
            (401, _) => (K::Auth, false),
            (403, _) => (K::Permission, false),
            (404, _) => (K::NotFound, false),
            (409 | 412, _) => (K::Conflict, false),
            // The server gave up waiting, or fell over. Not a verdict on
            // the request: waiting, not failed (SPEC §16.3).
            (408, _) | (500..=599, _) => (K::Unreachable, true),
            // Anything else in the 400s is a request Ferry built wrongly.
            _ => (K::Internal, false),
        }
    }
}

/// The error for a request that never got an answer.
///
/// The address is removed first: an upload session's address is itself the
/// permission to upload, and nothing of the kind may reach a log
/// (ARCHITECTURE §5.3).
pub(crate) fn transport(error: reqwest::Error) -> Error {
    // Read the way every HTTP backend reads it (ARCHITECTURE §5.1): not
    // reaching Google is `Unreachable`, a certificate nobody trusts is
    // `Permission`, and a failure of the body being sent is that failure.
    net::from_reqwest(&error.without_url())
}

/// The error for an answer that was not what Drive's documentation says.
pub(crate) fn unexpected(what: &str) -> Error {
    Error::internal(format!(
        "Drive answered in a form Ferry does not know: {what}"
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    fn body(code: u16, reason: &str) -> String {
        format!(
            r#"{{"error":{{"code":{code},"message":"m","errors":[{{"domain":"d","reason":"{reason}","message":"m"}}]}}}}"#
        )
    }

    #[test]
    fn every_row_of_the_table() {
        use ErrorKind as K;
        let rows: &[(u16, &str, K, bool)] = &[
            (400, "badRequest", K::Internal, false),
            (400, "invalidSharingRequest", K::Internal, false),
            (401, "authError", K::Auth, false),
            (403, "userRateLimitExceeded", K::Quota, true),
            (403, "rateLimitExceeded", K::Quota, true),
            (403, "sharingRateLimitExceeded", K::Quota, true),
            (403, "dailyLimitExceeded", K::Quota, false),
            (403, "storageQuotaExceeded", K::Quota, false),
            (403, "activeItemCreationLimitExceeded", K::Quota, false),
            (403, "numChildrenInNonRootLimitExceeded", K::Quota, false),
            (403, "myDriveHierarchyDepthLimitExceeded", K::Quota, false),
            (403, "insufficientFilePermissions", K::Permission, false),
            (403, "appNotAuthorizedToFile", K::Permission, false),
            (403, "domainPolicy", K::Permission, false),
            (403, "cannotDownloadAbusiveFile", K::Permission, false),
            (403, "accessNotConfigured", K::Permission, false),
            (403, "insufficientPermissions", K::Auth, false),
            (403, "fileNotDownloadable", K::Unsupported, false),
            (403, "", K::Permission, false),
            (404, "notFound", K::NotFound, false),
            (408, "", K::Unreachable, true),
            (409, "conflict", K::Conflict, false),
            (412, "conditionNotMet", K::Conflict, false),
            (429, "rateLimitExceeded", K::Quota, true),
            (429, "", K::Quota, true),
            (500, "backendError", K::Unreachable, true),
            (502, "", K::Unreachable, true),
            (503, "backendError", K::Unreachable, true),
            (504, "", K::Unreachable, true),
        ];
        for (status, reason, kind, retryable) in rows {
            let error = Fault::parse(*status, None, body(*status, reason).as_bytes()).into_error();
            assert_eq!(error.kind(), *kind, "{status} {reason}");
            assert_eq!(error.is_retryable(), *retryable, "{status} {reason}");
        }
    }

    #[test]
    fn a_real_rate_limit_answer() {
        let json = br#"{
          "error": {
            "errors": [
              {"domain": "usageLimits", "reason": "userRateLimitExceeded",
               "message": "User Rate Limit Exceeded"}
            ],
            "code": 403,
            "message": "User Rate Limit Exceeded"
          }
        }"#;
        let fault = Fault::parse(403, Some("7"), json);
        assert_eq!(fault.reason, "userRateLimitExceeded");
        let error = fault.into_error();
        assert_eq!(error.kind(), ErrorKind::Quota);
        assert!(error.is_retryable());
        assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));
        assert!(error.message().contains("userRateLimitExceeded"));
    }

    #[test]
    fn answers_that_are_not_json_still_map_by_status() {
        let error = Fault::parse(503, None, b"<html>Service Unavailable</html>").into_error();
        assert_eq!(error.kind(), ErrorKind::Unreachable);
        let error = Fault::parse(404, None, b"").into_error();
        assert_eq!(error.kind(), ErrorKind::NotFound);
        // The newer error form, with no `errors` list.
        let error = Fault::parse(
            429,
            Some(" 2 "),
            br#"{"error":{"code":429,"message":"Quota exceeded","status":"RESOURCE_EXHAUSTED"}}"#,
        )
        .into_error();
        assert_eq!(error.kind(), ErrorKind::Quota);
        assert_eq!(error.retry_after(), Some(Duration::from_secs(2)));
        // A date in Retry-After is ignored rather than guessed at.
        let fault = Fault::parse(429, Some("Wed, 21 Oct 2026 07:28:00 GMT"), b"");
        assert_eq!(fault.retry_after, None);
    }

    #[test]
    fn a_failed_precondition_says_so() {
        let error = Fault::parse(412, None, b"").into_error();
        assert_eq!(error.reason(), Some(Reason::VersionMismatch));
    }
}
