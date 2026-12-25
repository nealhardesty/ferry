//! Reading an S3 failure as one of Ferry's error kinds (ARCHITECTURE §5.1).
//!
//! OpenDAL folds an S3 reply into a dozen kinds of its own, which is too
//! coarse in the one place Ferry cares most: it calls a wrong secret key
//! and a forbidden object both `PermissionDenied`, where Ferry must tell
//! "sign in again" (`Auth`) from "this path is refused" (`Permission`).
//! So the mapping starts from the service's own error code and the HTTP
//! status, both of which OpenDAL keeps in the error's text, and falls back
//! on OpenDAL's kind only when neither is there.
//!
//! A `HEAD` reply has no body and so no code: a 403 to a `HEAD` is
//! ambiguous, and [`Verdict::unsure`] says so. The store then asks a
//! question that does have a body (a one-key listing) and reads the code
//! from that.

use opendal_core::ErrorKind as Dal;

use crate::backend::net;
use crate::error::{Error, ErrorKind, NameViolation, Reason};

/// The two facts in an OpenDAL error's text that the mapping is built on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Facts {
    /// The HTTP status of the reply, when there was a reply.
    pub(super) status: Option<u16>,
    /// The service's error code (`NoSuchKey`, `SlowDown`), when the reply
    /// had a body that carried one.
    pub(super) code: Option<String>,
}

impl Facts {
    /// Reads the facts out of an OpenDAL error's display text, which has
    /// the form `… response: Parts { status: 403, … } … => S3Error { code:
    /// "AccessDenied", … }`.
    pub(super) fn read(text: &str) -> Self {
        let status = text
            .split_once("Parts { status: ")
            .map(|(_, rest)| {
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .and_then(|digits| digits.parse().ok());
        let code = text
            .split_once("S3Error { code: \"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(code, _)| code.to_owned())
            .filter(|code| !code.is_empty());
        Self { status, code }
    }
}

/// A mapped error, and whether the mapping had to guess.
#[derive(Debug)]
pub(super) struct Verdict {
    pub(super) error: Error,
    /// The reply was a refusal with no code to say which kind: the
    /// credentials, or this one path.
    pub(super) unsure: bool,
}

/// What the service's own code means, where the code alone decides.
fn by_code(code: &str) -> Option<Error> {
    let say = |kind: ErrorKind, what: &str| Error::new(kind, format!("{what} ({code})"));
    Some(match code {
        // --- the credentials -------------------------------------------
        "InvalidAccessKeyId"
        | "SignatureDoesNotMatch"
        | "ExpiredToken"
        | "InvalidToken"
        | "TokenRefreshRequired"
        | "InvalidSecurity"
        | "InvalidClientTokenId"
        | "UnrecognizedClientException"
        | "MissingSecurityHeader"
        | "CredentialsNotSupported"
        | "Unauthorized"
        | "RequestExpired" => say(ErrorKind::Auth, "the S3 credentials were rejected"),

        // --- this bucket or path ----------------------------------------
        "AccessDenied" | "AllAccessDisabled" | "AccountProblem" | "NotSignedUp"
        | "InvalidPayer" | "InvalidObjectState" => {
            say(ErrorKind::Permission, "the service refused access")
        }
        // A bucket that is not there is never read as "every file was
        // deleted": it is a refusal to be shown, not a missing path.
        "NoSuchBucket" => say(
            ErrorKind::Permission,
            "the bucket does not exist or is not visible to these credentials",
        ),
        // The device clock is wrong. Signing in again will not help and
        // neither will waiting.
        "RequestTimeTooSkewed" => say(
            ErrorKind::Permission,
            "the service refused the request because the device clock is wrong",
        ),

        // --- not there ----------------------------------------------------
        "NoSuchKey" | "NotFound" | "NoSuchVersion" => say(ErrorKind::NotFound, "no such object"),

        // --- slow down ------------------------------------------------------
        "SlowDown"
        | "TooManyRequests"
        | "RequestLimitExceeded"
        | "Throttling"
        | "ThrottlingException"
        | "RequestThrottled"
        | "ProvisionedThroughputExceededException" => {
            say(ErrorKind::Quota, "the service asked for fewer requests")
        }

        // --- full -------------------------------------------------------------
        "QuotaExceeded"
        | "StorageQuotaExceeded"
        | "XMinioStorageFull"
        | "InsufficientStorage"
        | "EntityTooLarge"
        | "MaxMessageLengthExceeded" => {
            say(ErrorKind::Quota, "the service has no room for this").with_retryable(false)
        }

        // --- a condition that did not hold -------------------------------------
        "PreconditionFailed" => say(ErrorKind::Conflict, "a write condition did not hold"),
        "ConditionalRequestConflict" | "OperationAborted" => say(
            ErrorKind::Conflict,
            "another write to the same object was in progress",
        )
        .with_retryable(true),

        // --- the data ---------------------------------------------------------------
        "BadDigest"
        | "InvalidDigest"
        | "XAmzContentSHA256Mismatch"
        | "XAmzContentChecksumMismatch" => {
            say(ErrorKind::Corrupt, "the service received different bytes")
        }

        // --- the service cannot ------------------------------------------------------
        "KeyTooLongError" => say(ErrorKind::Unsupported, "the key is too long")
            .with_reason(Reason::Name(NameViolation::PathTooLong)),
        "NotImplemented"
        | "MethodNotAllowed"
        | "InvalidArgument"
        | "InvalidRequest"
        | "InvalidBucketName"
        | "InvalidStorageClass"
        | "MalformedXML" => say(ErrorKind::Unsupported, "the service cannot do this"),

        // --- trouble on the service's side: wait and try again -------------------------
        "InternalError" | "ServiceUnavailable" | "RequestTimeout" | "NoSuchUpload"
        | "ServerBusy" => say(
            ErrorKind::Unreachable,
            "the service could not answer just now",
        ),

        _ => return None,
    })
}

/// What an HTTP status means, where there was no code or an unknown one.
fn by_status(status: u16) -> Option<Verdict> {
    let sure = |error: Error| Verdict {
        error,
        unsure: false,
    };
    let say = |kind: ErrorKind, what: &str| Error::new(kind, format!("{what} (HTTP {status})"));
    Some(match status {
        401 => sure(say(ErrorKind::Auth, "the S3 credentials were rejected")),
        // Without a code a 403 is either the credentials or the path.
        403 => Verdict {
            error: say(ErrorKind::Permission, "the service refused access"),
            unsure: true,
        },
        404 => sure(say(ErrorKind::NotFound, "no such object")),
        409 | 412 => sure(say(ErrorKind::Conflict, "a write condition did not hold")),
        413 | 507 => {
            sure(say(ErrorKind::Quota, "the service has no room for this").with_retryable(false))
        }
        429 => sure(say(
            ErrorKind::Quota,
            "the service asked for fewer requests",
        )),
        405 | 501 => sure(say(ErrorKind::Unsupported, "the service cannot do this")),
        400 | 411 | 414 | 415 | 416 => sure(say(
            ErrorKind::Unsupported,
            "the service refused the request",
        )),
        408 | 499 | 500..=599 => sure(say(
            ErrorKind::Unreachable,
            "the service could not answer just now",
        )),
        _ => return None,
    })
}

/// Maps an OpenDAL error from an S3 call.
pub(super) fn map(error: opendal_core::Error) -> Verdict {
    let sure = |error: Error| Verdict {
        error,
        unsure: false,
    };
    // Nothing came back at all: the network, or the certificate.
    if net::find_cause::<reqwest::Error>(&error).is_some()
        || net::find_cause::<Error>(&error).is_some()
    {
        return sure(net::from_transport(&error).with_source(error));
    }
    let facts = Facts::read(&error.to_string());
    let verdict = facts
        .code
        .as_deref()
        .and_then(by_code)
        .map(sure)
        .or_else(|| facts.status.and_then(by_status))
        .unwrap_or_else(|| {
            sure(match error.kind() {
                Dal::NotFound => Error::not_found("no such object"),
                Dal::PermissionDenied => Error::permission("the service refused access"),
                Dal::RateLimited => Error::quota("the service asked for fewer requests"),
                Dal::ConditionNotMatch | Dal::Conflict => {
                    Error::conflict("a write condition did not hold")
                }
                Dal::AlreadyExists => Error::conflict("the destination already exists")
                    .with_reason(Reason::AlreadyExists),
                Dal::IsADirectory => {
                    Error::conflict("a folder is there").with_reason(Reason::IsAFolder)
                }
                Dal::NotADirectory => {
                    Error::conflict("a file is there").with_reason(Reason::NotAFolder)
                }
                Dal::Unsupported | Dal::ConfigInvalid | Dal::RangeNotSatisfied => {
                    Error::unsupported(format!(
                        "the S3 service cannot do this: {}",
                        error.message()
                    ))
                }
                Dal::ChecksumMismatch => Error::corrupt("the service received different bytes"),
                // OpenDAL marks what is worth repeating; a failure with no
                // reply and no code that it would repeat is the network.
                _ if error.is_temporary() => {
                    Error::unreachable("the service could not answer just now")
                }
                _ => Error::internal(format!("an unexpected S3 failure: {}", error.message())),
            })
        });
    Verdict {
        error: verdict.error.with_source(error),
        unsure: verdict.unsure,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// The text of a real OpenDAL 0.60 error, as printed against rclone's
    /// S3 server, with the headers cut.
    fn canned(status: u16, code: Option<&str>) -> String {
        let tail = code.map_or(String::new(), |code| {
            format!(
                " => S3Error {{ code: \"{code}\", message: \"words\", resource: \"\", request_id: \"A462\" }}"
            )
        });
        format!(
            "PermissionDenied (permanent) at list, context: {{ service_operation: ListObjectsV2, \
             uri: http://127.0.0.1:19000/ferry-test?list-type=2, response: Parts {{ status: {status}, \
             version: HTTP/1.1, headers: {{\"server\": \"AmazonS3\"}} }}, service: s3, path: a/ }}{tail}"
        )
    }

    #[test]
    fn facts_are_read_from_the_text() {
        assert_eq!(
            Facts::read(&canned(403, Some("SignatureDoesNotMatch"))),
            Facts {
                status: Some(403),
                code: Some("SignatureDoesNotMatch".to_owned())
            }
        );
        assert_eq!(
            Facts::read(&canned(404, None)),
            Facts {
                status: Some(404),
                code: None
            }
        );
        assert_eq!(Facts::read("send http request"), Facts::default());
    }

    fn kind_of(status: u16, code: Option<&str>) -> (ErrorKind, bool, bool) {
        let dal = opendal_core::Error::new(Dal::Unexpected, "x");
        // Build the verdict the way `map` does, from canned text.
        let facts = Facts::read(&canned(status, code));
        let verdict = facts
            .code
            .as_deref()
            .and_then(by_code)
            .map(|error| Verdict {
                error,
                unsure: false,
            })
            .or_else(|| facts.status.and_then(by_status))
            .unwrap_or_else(|| map(dal));
        (
            verdict.error.kind(),
            verdict.error.is_retryable(),
            verdict.unsure,
        )
    }

    #[test]
    fn credentials_are_auth_and_paths_are_permission() {
        for code in [
            "InvalidAccessKeyId",
            "SignatureDoesNotMatch",
            "ExpiredToken",
        ] {
            assert_eq!(
                kind_of(403, Some(code)),
                (ErrorKind::Auth, false, false),
                "{code}"
            );
        }
        assert_eq!(
            kind_of(403, Some("AccessDenied")),
            (ErrorKind::Permission, false, false)
        );
        // No body, as on HEAD: refused, and the store must ask again.
        assert_eq!(kind_of(403, None), (ErrorKind::Permission, false, true));
        assert_eq!(kind_of(401, None), (ErrorKind::Auth, false, false));
    }

    #[test]
    fn a_missing_bucket_is_never_a_missing_file() {
        assert_eq!(
            kind_of(404, Some("NoSuchBucket")),
            (ErrorKind::Permission, false, false)
        );
        assert_eq!(
            kind_of(404, Some("NoSuchKey")),
            (ErrorKind::NotFound, false, false)
        );
        assert_eq!(kind_of(404, None), (ErrorKind::NotFound, false, false));
    }

    #[test]
    fn rate_limits_retry_and_a_full_store_does_not() {
        assert_eq!(
            kind_of(503, Some("SlowDown")),
            (ErrorKind::Quota, true, false)
        );
        assert_eq!(kind_of(429, None), (ErrorKind::Quota, true, false));
        assert_eq!(
            kind_of(403, Some("QuotaExceeded")),
            (ErrorKind::Quota, false, false)
        );
        assert_eq!(
            kind_of(400, Some("EntityTooLarge")),
            (ErrorKind::Quota, false, false)
        );
        assert_eq!(kind_of(507, None), (ErrorKind::Quota, false, false));
    }

    #[test]
    fn trouble_on_the_service_side_is_unreachable_and_retried() {
        for (status, code) in [
            (500, Some("InternalError")),
            (503, Some("ServiceUnavailable")),
            (400, Some("RequestTimeout")),
            (502, None),
            (504, None),
            (500, Some("SomethingNew")),
        ] {
            assert_eq!(
                kind_of(status, code),
                (ErrorKind::Unreachable, true, false),
                "{status} {code:?}"
            );
        }
    }

    #[test]
    fn conditions_are_conflicts() {
        assert_eq!(
            kind_of(412, Some("PreconditionFailed")),
            (ErrorKind::Conflict, false, false)
        );
        assert_eq!(
            kind_of(409, Some("ConditionalRequestConflict")),
            (ErrorKind::Conflict, true, false)
        );
        assert_eq!(kind_of(412, None), (ErrorKind::Conflict, false, false));
    }

    #[test]
    fn the_rest_of_the_table() {
        assert_eq!(
            kind_of(400, Some("BadDigest")),
            (ErrorKind::Corrupt, false, false)
        );
        assert_eq!(
            kind_of(400, Some("KeyTooLongError")),
            (ErrorKind::Unsupported, false, false)
        );
        assert_eq!(
            kind_of(501, Some("NotImplemented")),
            (ErrorKind::Unsupported, false, false)
        );
        assert_eq!(
            kind_of(403, Some("RequestTimeTooSkewed")),
            (ErrorKind::Permission, false, false)
        );
    }

    #[test]
    fn an_opendal_kind_is_the_last_resort() {
        let cases = [
            (Dal::NotFound, ErrorKind::NotFound),
            (Dal::PermissionDenied, ErrorKind::Permission),
            (Dal::RateLimited, ErrorKind::Quota),
            (Dal::ConditionNotMatch, ErrorKind::Conflict),
            (Dal::Unsupported, ErrorKind::Unsupported),
            (Dal::ConfigInvalid, ErrorKind::Unsupported),
            (Dal::Unexpected, ErrorKind::Internal),
        ];
        for (dal, want) in cases {
            let verdict = map(opendal_core::Error::new(dal, "no reply text"));
            assert_eq!(verdict.error.kind(), want, "{dal:?}");
            assert!(!verdict.unsure);
        }
        let temporary = opendal_core::Error::new(Dal::Unexpected, "x").set_temporary();
        assert_eq!(map(temporary).error.kind(), ErrorKind::Unreachable);
    }

    #[test]
    fn the_message_never_carries_the_reply_headers() {
        let verdict = by_status(403).unwrap();
        assert!(!verdict.error.message().contains("headers"));
    }
}
