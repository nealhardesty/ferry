//! Answering a `GET` or `HEAD` for one file (SPEC §12.3): ranges, the
//! validator, conditional requests, the content type.
//!
//! This is the serving code the loopback player and the web shares have in
//! common (SPEC §9.5). It is handed a file that has already been chosen
//! and authorised; it never resolves a path.

use bytes::Bytes;
use futures_util::{StreamExt, stream};
use http::header::{
    ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderValue, LAST_MODIFIED,
};
use http::{HeaderMap, Method, Response, StatusCode};

use crate::body::Body;
use crate::reader::{FileReader, FileSource, read_unsized};
use crate::respond::{guard_headers, plain, status_for};
use crate::validator::{Decision, FileFacts, decide};

/// A file ready to be served.
pub(crate) struct Served<'a> {
    /// Where to read it.
    pub(crate) source: FileSource,
    /// Its size, time and tag.
    pub(crate) facts: &'a FileFacts,
    /// Its content type.
    pub(crate) content_type: &'a HeaderValue,
}

/// Answers a `GET` or `HEAD` for the file. Any other method is the
/// caller's to refuse.
///
/// For a `GET` the first chunk is read from the store before the response
/// is begun, so a store that cannot produce the file gives an honest
/// status instead of a 200 that goes nowhere.
pub(crate) async fn respond(
    method: &Method,
    headers: &HeaderMap,
    file: Served<'_>,
) -> Response<Body> {
    let facts = file.facts;
    let head = method == Method::HEAD;
    let decision = decide(headers, facts);

    let mut response = Response::new(Body::empty());
    let out = response.headers_mut();
    guard_headers(out);
    if let Ok(etag) = HeaderValue::from_str(&facts.etag) {
        out.insert(ETAG, etag);
    }
    if let Some(Ok(modified)) = facts.last_modified().map(|m| HeaderValue::from_str(&m)) {
        out.insert(LAST_MODIFIED, modified);
    }
    out.insert(
        ACCEPT_RANGES,
        HeaderValue::from_static(if facts.size.is_some() {
            "bytes"
        } else {
            "none"
        }),
    );

    let (status, span) = match (decision, facts.size) {
        (Decision::PreconditionFailed, _) => {
            *response.status_mut() = StatusCode::PRECONDITION_FAILED;
            out_len(&mut response, 0);
            return response;
        }
        (Decision::NotModified, _) => {
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            return response;
        }
        (Decision::Unsatisfiable, Some(size)) => {
            *response.status_mut() = StatusCode::RANGE_NOT_SATISFIABLE;
            if let Ok(value) = HeaderValue::from_str(&format!("bytes */{size}")) {
                response.headers_mut().insert(CONTENT_RANGE, value);
            }
            out_len(&mut response, 0);
            return response;
        }
        (Decision::Part { start, end }, Some(size)) => {
            if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{}/{size}", end - 1)) {
                response.headers_mut().insert(CONTENT_RANGE, value);
            }
            (StatusCode::PARTIAL_CONTENT, Some((start, end, size)))
        }
        (_, Some(size)) => (StatusCode::OK, Some((0, size, size))),
        (_, None) => (StatusCode::OK, None),
    };
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, file.content_type.clone());

    let Some((start, end, size)) = span else {
        // The store does not know the size: no length, no ranges.
        if !head {
            match read_unsized(&file.source).await {
                Ok(chunks) => *response.body_mut() = Body::stream(chunks, None),
                Err(error) => return plain(status_for(&error)),
            }
        }
        return response;
    };
    let length = end - start;
    out_len(&mut response, length);
    if head || length == 0 {
        return response;
    }

    let mut reader = FileReader::new(file.source, size, start, end);
    let first: Bytes = match reader.next().await {
        Some(Ok(chunk)) => chunk,
        Some(Err(error)) => return plain(status_for(&error)),
        None => Bytes::new(),
    };
    let rest = stream::unfold(reader, |mut reader| async move {
        reader.next().await.map(|item| (item, reader))
    });
    let chunks = stream::once(async move { Ok(first) }).chain(rest);
    *response.body_mut() = Body::stream(Box::pin(chunks), Some(length));
    response
}

fn out_len(response: &mut Response<Body>, length: u64) {
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(length));
}
