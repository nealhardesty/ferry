//! Building responses: the headers every response carries, and the plain
//! answers that are not a file.

use ferry_store::{Error, ErrorKind};
use http::header::{
    ALLOW, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, HeaderName,
    HeaderValue, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS,
};
use http::{HeaderMap, Response, StatusCode};

use crate::body::Body;

/// The headers every response from the loopback player carries, whatever
/// its status.
///
/// * `Cache-Control: no-store`: a player must not write what it is sent to
///   a disk cache. The file may come from inside a vault.
/// * `X-Content-Type-Options: nosniff` and a sandboxing
///   `Content-Security-Policy`: if anything ever opens an address in a
///   browser, a shared HTML or SVG file is shown inert (SPEC §12.3).
/// * `Cross-Origin-Resource-Policy: same-origin`: a web page from another
///   origin cannot embed an address it somehow learned.
/// * `Referrer-Policy: no-referrer`: the address, which is the secret, is
///   never sent on to another server.
///
/// Notably absent: any `Access-Control-Allow-*`. No web page is ever
/// allowed to read a response.
pub(crate) fn guard_headers(headers: &mut HeaderMap) {
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
}

/// A response with no file in it: the status and its standard phrase.
///
/// The text is the same for every cause of a status. In particular a
/// forged token, an expired one, a revoked one and a wrong name all get
/// the identical 404, so the answer says nothing about which it was.
pub(crate) fn plain(status: StatusCode) -> Response<Body> {
    let text = status.canonical_reason().unwrap_or("Error");
    let mut response = Response::new(Body::full(format!("{text}\n")));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert(CONTENT_LENGTH, HeaderValue::from(text.len() as u64 + 1));
    guard_headers(headers);
    response
}

/// 405, naming the methods that are allowed.
pub(crate) fn method_not_allowed(allowed: &'static str) -> Response<Body> {
    let mut response = plain(StatusCode::METHOD_NOT_ALLOWED);
    response
        .headers_mut()
        .insert(ALLOW, HeaderValue::from_static(allowed));
    response
}

/// The status for a store's failure to produce a file.
///
/// Only the kind is used. A store's message can hold a host name or a
/// path and is never sent to a client.
pub(crate) fn status_for(error: &Error) -> StatusCode {
    match error.kind() {
        // "It is a folder" and "it is a link" are also just "no file here":
        // there are no listings and links are not followed (SPEC §12.3).
        ErrorKind::NotFound | ErrorKind::Conflict | ErrorKind::Unsupported => StatusCode::NOT_FOUND,
        ErrorKind::Unreachable | ErrorKind::Locked | ErrorKind::Quota | ErrorKind::Cancelled => {
            StatusCode::SERVICE_UNAVAILABLE
        }
        ErrorKind::Auth | ErrorKind::Permission | ErrorKind::Corrupt => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_answer_carries_the_guards_and_no_cors() {
        let response = plain(StatusCode::NOT_FOUND);
        let headers = response.headers();
        assert_eq!(headers["cache-control"], "no-store");
        assert_eq!(headers["x-content-type-options"], "nosniff");
        assert_eq!(headers["cross-origin-resource-policy"], "same-origin");
        assert_eq!(headers["content-length"], "10");
        assert!(
            headers
                .keys()
                .all(|name| !name.as_str().starts_with("access-control-"))
        );
    }

    #[test]
    fn store_failures_map_to_statuses_by_kind_alone() {
        assert_eq!(status_for(&Error::not_found("x")), StatusCode::NOT_FOUND);
        assert_eq!(
            status_for(&Error::unreachable("nas.local refused")),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            status_for(&Error::locked("vault")),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            status_for(&Error::corrupt("chunk")),
            StatusCode::BAD_GATEWAY
        );
        assert_eq!(
            status_for(&Error::internal("bug")),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
