//! Unit tests of the S3 backend that need no server: what is sent (the
//! address, the signature's inputs, the headers that carry a condition or
//! a time) and how canned replies are read. The mock server only records
//! and answers; `tests/s3.rs` runs the same code against a real one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;

use super::*;
use crate::backend::net::mock::{Mock, Recorded, Reply, closed_port};
use crate::store::StoreExt;

const SECRET: &str = "wJalrXUtnFEMI-K7MDENG-bPxRfiCYEXAMPLEKEY";

fn config(endpoint: &str) -> S3Config {
    S3Config::new("bucket", "AKIDEXAMPLE", SECRET)
        .with_endpoint(endpoint)
        .with_region("eu-test-1")
        .with_prefix("pre/fix")
}

fn store(endpoint: &str) -> S3Store {
    S3Store::new(config(endpoint)).unwrap()
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn xml(status: u16, body: &str) -> Reply {
    Reply::body(status, body).header("Content-Type", "application/xml")
}

fn s3_error(status: u16, code: &str) -> Reply {
    xml(
        status,
        &format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code>\
             <Message>canned</Message><RequestId>1</RequestId></Error>"
        ),
    )
}

fn object_headers(reply: Reply, size: usize) -> Reply {
    reply
        .header("Content-Length", &size.to_string())
        .header("ETag", "\"0123abcd\"")
        .header("Last-Modified", "Tue, 22 Dec 2026 10:11:12 GMT")
}

fn listing(keys: &[(&str, u64)], prefixes: &[&str], next: Option<&str>) -> Reply {
    let mut body = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><ListBucketResult><Name>bucket</Name>",
    );
    body.push_str(&format!(
        "<IsTruncated>{}</IsTruncated>",
        if next.is_some() { "true" } else { "false" }
    ));
    if let Some(token) = next {
        body.push_str(&format!(
            "<NextContinuationToken>{token}</NextContinuationToken>"
        ));
    }
    for (key, size) in keys {
        body.push_str(&format!(
            "<Contents><Key>{key}</Key><LastModified>2026-12-22T10:11:12.345Z</LastModified>\
             <ETag>&quot;tag-{size}&quot;</ETag><Size>{size}</Size></Contents>"
        ));
    }
    for prefix in prefixes {
        body.push_str(&format!(
            "<CommonPrefixes><Prefix>{prefix}</Prefix></CommonPrefixes>"
        ));
    }
    body.push_str("</ListBucketResult>");
    xml(200, &body)
}

fn is_list(request: &Recorded) -> bool {
    request.method == "GET" && request.query().contains("list-type=2")
}

// ---- construction -----------------------------------------------------------

#[test]
fn settings_that_cannot_work_are_refused_before_anything_is_sent() {
    let no_bucket = S3Config::new(" ", "a", "b").with_endpoint("https://s3.example.com");
    assert_eq!(
        S3Store::new(no_bucket).unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    let no_scheme = S3Config::new("bucket", "a", "b").with_endpoint("s3.example.com");
    assert_eq!(
        S3Store::new(no_scheme).unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    let bad_ca = S3Config::new("bucket", "a", "b")
        .with_endpoint("https://s3.example.com")
        .with_tls(net::TlsOptions::new().with_extra_root_pem("not a certificate"));
    assert!(S3Store::new(bad_ca).is_err());
}

#[test]
fn the_declaration_is_the_table_in_the_architecture() {
    let store = store("https://s3.example.com");
    let has = |ability| store.abilities().has(ability);
    for ability in [
        Ability::Write,
        Ability::ModifiedTimes,
        Ability::VersionTags,
        Ability::Rename,
        Ability::Copy,
        Ability::CaseSensitive,
        Ability::NormalizationSensitive,
        Ability::AtomicWrites,
        Ability::RangeReads,
    ] {
        assert!(has(ability), "{ability:?}");
    }
    for ability in [
        Ability::SetModified,
        Ability::StableIds,
        Ability::ContentHash,
        Ability::ChangeFeed,
        Ability::EmptyFolders,
        Ability::Usage,
        Ability::AtomicRename,
        Ability::WriteIfAbsent,
        Ability::WriteIfVersion,
    ] {
        assert!(!has(ability), "{ability:?}");
    }
    assert_eq!(store.abilities().modified_precision_ms, 1_000);
    // The key is 1024 bytes at most, and the prefix and its slash use 8.
    assert_eq!(store.abilities().names.max_path_bytes, 1024 - 8);

    let conditional = store.with_conditional_writes(true);
    assert!(conditional.abilities().has(Ability::WriteIfAbsent));
    assert!(conditional.abilities().has(Ability::WriteIfVersion));
    let from_config =
        S3Store::new(config("https://s3.example.com").with_conditional_writes(true)).unwrap();
    assert!(from_config.abilities().has(Ability::WriteIfAbsent));
}

#[test]
fn nothing_secret_is_in_debug_output() {
    let config = config("https://s3.example.com").with_session_token("session-token-value");
    let store = S3Store::new(config.clone()).unwrap();
    let text = format!("{config:?} {store:?}");
    assert!(!text.contains(SECRET), "{text}");
    assert!(!text.contains("session-token-value"), "{text}");
    assert!(text.contains("s3://bucket/pre/fix"));
}

#[test]
fn etags_lose_their_quotes_and_get_them_back() {
    assert_eq!(version_of("\"abc-2\"").as_str(), "abc-2");
    assert_eq!(version_of("abc").as_str(), "abc");
    assert_eq!(version_of(" \"abc\" ").as_str(), "abc");
    assert_eq!(etag_of(&Version::new("abc-2")), "\"abc-2\"");
    assert_eq!(etag_of(&Version::new("W/\"weak\"")), "W/\"weak\"");
    assert_eq!(dir_key(&RelPath::root()), "");
    assert_eq!(dir_key(&p("a/b")), "a/b/");
}

// ---- addresses ----------------------------------------------------------------

#[tokio::test]
async fn path_style_and_virtual_host_addresses() {
    let path_style = store("https://s3.example.com");
    let get = path_style
        .presign_get(&p("dir/a b+c é.txt"), Duration::from_secs(60))
        .await
        .unwrap();
    assert_eq!(get.method, "GET");
    assert!(
        get.url
            .starts_with("https://s3.example.com/bucket/pre/fix/dir/a%20b%2Bc%20%C3%A9.txt?"),
        "{}",
        get.url
    );

    let virtual_host =
        S3Store::new(config("https://s3.example.com").with_addressing(Addressing::VirtualHost))
            .unwrap();
    let get = virtual_host
        .presign_get(&p("dir/file.txt"), Duration::from_secs(60))
        .await
        .unwrap();
    assert!(
        get.url
            .starts_with("https://bucket.s3.example.com/pre/fix/dir/file.txt?"),
        "{}",
        get.url
    );

    // No endpoint given: AWS, in the region named.
    let aws = S3Store::new(S3Config::new("bucket", "AKIDEXAMPLE", SECRET).with_region("eu-west-3"))
        .unwrap();
    let get = aws
        .presign_get(&p("k"), Duration::from_secs(60))
        .await
        .unwrap();
    assert!(
        get.url
            .starts_with("https://s3.eu-west-3.amazonaws.com/bucket/k?"),
        "{}",
        get.url
    );
}

#[tokio::test]
async fn a_presigned_address_carries_a_signature_and_no_secret() {
    let store = store("https://s3.example.com");
    let get = store
        .presign_get(&p("file.bin"), Duration::from_secs(900))
        .await
        .unwrap();
    for part in [
        "X-Amz-Algorithm=AWS4-HMAC-SHA256",
        "X-Amz-Credential=AKIDEXAMPLE%2F",
        "%2Feu-test-1%2Fs3%2Faws4_request",
        "X-Amz-Expires=900",
        "X-Amz-SignedHeaders=host",
        "X-Amz-Signature=",
    ] {
        assert!(get.url.contains(part), "{part} in {}", get.url);
    }
    assert!(!get.url.contains(SECRET));
    assert!(
        get.headers.is_empty(),
        "a download needs no headers: {:?}",
        get.headers
    );
    let debug = format!("{get:?}");
    assert!(!debug.contains("X-Amz-Signature"), "{debug}");

    let put = store
        .presign_put(
            &p("file.bin"),
            Duration::from_secs(900),
            Some(10),
            Some(Timestamp::from_millis(1_580_608_922_468)),
        )
        .await
        .unwrap();
    assert_eq!(put.method, "PUT");
    let time = put
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(mtime::MTIME_HEADER));
    assert_eq!(
        time.map(|(_, value)| value.as_str()),
        Some("1580608922.468")
    );
    assert!(
        put.url.contains("x-amz-meta-mtime"),
        "the header is signed: {}",
        put.url
    );

    // What cannot be signed.
    let unsupported =
        |result: Result<Presigned>| result.unwrap_err().kind() == ErrorKind::Unsupported;
    assert!(unsupported(
        store
            .presign_get(&RelPath::root(), Duration::from_secs(1))
            .await
    ));
    assert!(unsupported(
        store.presign_get(&p("f"), Duration::ZERO).await
    ));
    assert!(unsupported(
        store
            .presign_get(&p("f"), MAX_PRESIGN + Duration::from_secs(1))
            .await
    ));
    assert!(store.presign_get(&p("f"), MAX_PRESIGN).await.is_ok());
    assert!(unsupported(
        store
            .presign_put(
                &p("f"),
                Duration::from_secs(1),
                Some(MAX_SINGLE_PUT_BYTES + 1),
                None
            )
            .await
    ));
}

// ---- what is sent ----------------------------------------------------------------

/// ARCHITECTURE §9.4: what a system transfer is handed. Computed here,
/// nothing sent; an upload cannot replace where the service can refuse.
#[tokio::test]
async fn a_direct_request_is_a_presigned_address_that_replaces_nothing() {
    let when = Timestamp::from_millis(1_700_000_000_000);
    let upload = Direct::Upload {
        size: 9,
        modified: Some(when),
    };
    let header = |request: &DirectRequest, name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };

    let plain = store("https://s3.example.com");
    let put = plain
        .direct_request(&p("up/new.bin"), upload)
        .await
        .unwrap();
    assert_eq!(put.method, "PUT");
    assert!(put.url.contains("X-Amz-Signature="), "{}", put.url);
    assert!(put.url.contains("X-Amz-Expires=43200"), "{}", put.url);
    assert_eq!(put.good_for, DIRECT_REQUEST_LIFE);
    assert!(!put.url.contains(SECRET));
    assert!(header(&put, "x-amz-meta-ferry-mtime").is_some() || !put.headers.is_empty());
    assert_eq!(
        header(&put, "if-none-match"),
        None,
        "this service was not found to honour conditional writes"
    );
    let debug = format!("{put:?}");
    assert!(
        !debug.contains("X-Amz-Signature") && !debug.contains("s3.example.com"),
        "{debug}"
    );

    let conditional = plain.clone().with_conditional_writes(true);
    let put = conditional
        .direct_request(&p("up/new.bin"), upload)
        .await
        .unwrap();
    assert_eq!(header(&put, "if-none-match").as_deref(), Some("*"));

    let get = conditional
        .direct_request(&p("up/new.bin"), Direct::Download)
        .await
        .unwrap();
    assert_eq!(get.method, "GET");
    assert!(get.headers.is_empty());
    assert!(get.url.contains("X-Amz-Signature="));

    // Too large for one request, and the root: not this way.
    let six_gib = Direct::Upload {
        size: 6 * 1024 * 1024 * 1024,
        modified: None,
    };
    assert_eq!(
        conditional
            .direct_request(&p("up/huge.bin"), six_gib)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    assert!(
        conditional
            .direct_request(&RelPath::root(), Direct::Download)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn every_request_is_signed_and_none_carries_the_secret() {
    let mock = Mock::start(|request| match request.method.as_str() {
        "HEAD" => object_headers(Reply::status(200), 5),
        _ => Reply::status(404),
    })
    .await;
    let store = store(&mock.url());
    let entry = store.stat(&p("dir/file.txt")).await.unwrap();
    assert_eq!(entry.size, Some(5));
    assert_eq!(entry.version, Some(Version::new("0123abcd")));
    // Tue, 22 Dec 2026 10:11:12 GMT.
    assert_eq!(entry.modified, Some(Timestamp::from_secs(1_797_934_272)));

    let requests = mock.requests();
    let head = &requests[0];
    assert_eq!(head.method, "HEAD");
    assert_eq!(head.path(), "/bucket/pre/fix/dir/file.txt");
    let authorization = head.header("authorization").unwrap();
    assert!(
        authorization.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"),
        "{authorization}"
    );
    assert!(
        authorization.contains("/eu-test-1/s3/aws4_request"),
        "{authorization}"
    );
    assert!(authorization.contains("SignedHeaders="), "{authorization}");
    let signature = authorization.rsplit("Signature=").next().unwrap();
    assert_eq!(
        signature.len(),
        64,
        "a SHA-256 signature in hex: {authorization}"
    );
    assert!(head.header("x-amz-date").is_some());
    assert!(head.header("x-amz-content-sha256").is_some());
    assert!(head.header("user-agent").unwrap().starts_with("Ferry/"));
    for request in &requests {
        for (name, value) in &request.headers {
            assert!(!value.contains(SECRET), "{name} carries the secret");
        }
    }
}

#[tokio::test]
async fn a_session_token_is_sent_with_each_request() {
    let mock = Mock::start(|_| object_headers(Reply::status(200), 1)).await;
    let store = S3Store::new(config(&mock.url()).with_session_token("temporary")).unwrap();
    store.stat(&p("f")).await.unwrap();
    assert_eq!(
        mock.requests()[0].header("x-amz-security-token"),
        Some("temporary")
    );
}

#[tokio::test]
async fn a_listing_follows_continuation_tokens() {
    let mock = Mock::start(|request| {
        if !is_list(request) {
            return Reply::status(404);
        }
        let query = request.query();
        if query.contains("continuation-token=page-2") {
            listing(&[("pre/fix/d/c.txt", 3)], &[], Some("page-3"))
        } else if query.contains("continuation-token=page-3") {
            listing(&[("pre/fix/d/e.txt", 5)], &["pre/fix/d/sub/"], None)
        } else {
            listing(
                &[("pre/fix/d/a.txt", 1), ("pre/fix/d/b.txt", 2)],
                &[],
                Some("page-2"),
            )
        }
    })
    .await;
    let store = store(&mock.url());
    let entries = store.list_all(&p("d")).await.unwrap();
    let mut entries = entries;
    entries.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
    let names: Vec<_> = entries.iter().map(|e| e.path.as_str().to_owned()).collect();
    assert_eq!(names, ["d/a.txt", "d/b.txt", "d/c.txt", "d/e.txt", "d/sub"]);
    assert!(entries[4].is_folder());
    assert_eq!(entries[1].size, Some(2));
    assert_eq!(entries[1].version, Some(Version::new("tag-2")));
    // 10:11:12.345 in the listing; whole seconds in an entry, as a HEAD gives.
    assert_eq!(
        entries[1].modified,
        Some(Timestamp::from_secs(1_797_934_272))
    );

    let lists: Vec<_> = mock.requests().into_iter().filter(is_list).collect();
    assert_eq!(lists.len(), 3, "one request a page");
    assert!(
        lists[0].query().contains("prefix=pre/fix/d/"),
        "{}",
        lists[0].query()
    );
    assert!(
        lists[0].query().contains("delimiter=/"),
        "one level: {}",
        lists[0].query()
    );
    assert!(!lists[0].query().contains("continuation-token"));
    assert_eq!(lists[0].path(), "/bucket");
}

#[tokio::test]
async fn a_walk_is_one_flat_listing_with_the_folders_worked_out() {
    let mock = Mock::start(|request| {
        if is_list(request) {
            listing(
                &[
                    ("pre/fix/a/b/c/deep.txt", 1),
                    ("pre/fix/a/b/other.txt", 2),
                    // A folder marker another tool left behind.
                    ("pre/fix/marker/", 0),
                    ("pre/fix/top.txt", 3),
                    // Keys Ferry cannot name are not shown.
                    ("pre/fix/bad//double.txt", 4),
                ],
                &[],
                None,
            )
        } else {
            Reply::status(404)
        }
    })
    .await;
    let store = store(&mock.url());
    let walked = store.walk_all(&RelPath::root()).await.unwrap();
    let seen: Vec<_> = walked
        .iter()
        .map(|e| format!("{}{}", e.path, if e.is_folder() { "/" } else { "" }))
        .collect();
    assert_eq!(
        seen,
        [
            "a/",
            "a/b/",
            "a/b/c/",
            "a/b/c/deep.txt",
            "a/b/other.txt",
            "marker/",
            "top.txt"
        ]
    );
    let lists: Vec<_> = mock.requests().into_iter().filter(is_list).collect();
    assert_eq!(lists.len(), 1, "one listing for the whole tree");
    assert!(
        !lists[0].query().contains("delimiter=/"),
        "flat: {}",
        lists[0].query()
    );
}

#[tokio::test]
async fn an_empty_listing_is_a_missing_folder_or_a_file() {
    // Nothing below "gone", and no object of that name.
    let mock = Mock::start(|request| {
        if is_list(request) {
            listing(&[], &[], None)
        } else {
            Reply::status(404)
        }
    })
    .await;
    let error = store(&mock.url()).list(&p("gone")).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.path(), Some(&p("gone")));
    // The root of an empty bucket is an empty folder, not a missing one.
    assert!(
        store(&mock.url())
            .list_all(&RelPath::root())
            .await
            .unwrap()
            .is_empty()
    );

    // Nothing below "file.txt", but an object of that name.
    let mock = Mock::start(|request| {
        if is_list(request) {
            listing(&[], &[], None)
        } else {
            object_headers(Reply::status(200), 4)
        }
    })
    .await;
    let error = store(&mock.url()).list(&p("file.txt")).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::Conflict);
    assert_eq!(error.reason(), Some(Reason::NotAFolder));
}

/// A server with one object, `pre/fix/have.txt`, that accepts uploads.
fn one_object(request: &Recorded) -> Reply {
    let have = request.path() == "/bucket/pre/fix/have.txt";
    match request.method.as_str() {
        "HEAD" if have => object_headers(Reply::status(200), 4),
        "GET" if is_list(request) => listing(&[], &[], None),
        "GET" if have => object_headers(Reply::body(200, "have"), 4),
        "PUT" => Reply::status(200).header("ETag", "\"new\""),
        _ => Reply::status(404),
    }
}

#[tokio::test]
async fn a_write_carries_its_condition_and_its_source_time() {
    let mock = Mock::start(one_object).await;
    let store = store(&mock.url()).with_conditional_writes(true);
    let put = |mock: &Mock| {
        mock.requests()
            .into_iter()
            .rfind(|request| request.method == "PUT")
            .unwrap()
    };

    store
        .write_with_source_time(
            &p("have.txt"),
            Body::from("data"),
            WriteOptions::new().expect_size(4),
            Some(Timestamp::from_millis(1_321_009_871_250)),
        )
        .await
        .unwrap();
    let sent = put(&mock);
    assert_eq!(sent.path(), "/bucket/pre/fix/have.txt");
    assert_eq!(sent.body, b"data");
    assert_eq!(sent.header(mtime::MTIME_HEADER), Some("1321009871.25"));
    assert_eq!(sent.header("if-none-match"), None);
    assert_eq!(sent.header("if-match"), None);

    store
        .write(
            &p("have.txt"),
            Body::from("data"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap();
    let sent = put(&mock);
    assert_eq!(sent.header("if-none-match"), Some("*"));
    assert_eq!(
        sent.header(mtime::MTIME_HEADER),
        None,
        "no time unless one is given"
    );

    store
        .write(
            &p("have.txt"),
            Body::from("data"),
            WriteOptions::new().if_version(Version::new("0123abcd")),
        )
        .await
        .unwrap();
    assert_eq!(put(&mock).header("if-match"), Some("\"0123abcd\""));
}

#[tokio::test]
async fn what_the_store_does_not_declare_it_refuses_without_asking() {
    let mock = Mock::start(one_object).await;
    let store = store(&mock.url());
    let refused = [
        store
            .write(&p("f"), Body::from("x"), WriteOptions::new().if_absent())
            .await
            .unwrap_err(),
        store
            .write(
                &p("f"),
                Body::from("x"),
                WriteOptions::new().if_version(Version::new("v")),
            )
            .await
            .unwrap_err(),
        store
            .write(
                &p("f"),
                Body::from("x"),
                WriteOptions::new().modified(Timestamp::from_secs(1)),
            )
            .await
            .unwrap_err(),
        store
            .set_modified(&p("f"), Timestamp::from_secs(1))
            .await
            .unwrap_err(),
        store.usage().await.unwrap_err(),
        store.changes(None).await.unwrap_err(),
    ];
    for error in refused {
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
        assert_eq!(error.reason(), Some(Reason::MissingAbility), "{error}");
    }
    assert!(mock.requests().is_empty(), "nothing was sent");
}

#[tokio::test]
async fn a_failed_condition_is_a_conflict_with_its_reason() {
    let mock = Mock::start(|request| match request.method.as_str() {
        "PUT" => s3_error(412, "PreconditionFailed"),
        "GET" if is_list(request) => listing(&[], &[], None),
        _ => Reply::status(404),
    })
    .await;
    let store = store(&mock.url()).with_conditional_writes(true);
    let error = store
        .write(&p("f"), Body::from("x"), WriteOptions::new().if_absent())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::AlreadyExists))
    );
    assert_eq!(error.path(), Some(&p("f")));
    let error = store
        .write(
            &p("f"),
            Body::from("x"),
            WriteOptions::new().if_version(Version::new("old")),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::VersionMismatch))
    );
}

#[tokio::test]
async fn a_body_of_the_wrong_size_never_reaches_the_service() {
    let mock = Mock::start(one_object).await;
    let store = store(&mock.url());
    for promised in [3, 5] {
        let error = store
            .write(
                &p("new.txt"),
                Body::from("four"),
                WriteOptions::new().expect_size(promised),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Corrupt);
        assert_eq!(error.reason(), Some(Reason::SizeMismatch));
    }
    assert!(
        mock.requests()
            .iter()
            .all(|request| request.method != "PUT"),
        "nothing was uploaded"
    );
}

#[tokio::test]
async fn a_read_asks_for_the_range_it_needs() {
    let mock = Mock::start(|request| {
        let have = request.path() == "/bucket/pre/fix/have.txt";
        match (request.method.as_str(), request.header("range")) {
            ("HEAD", _) if have => object_headers(Reply::status(200), 10),
            ("GET", Some("bytes=2-5")) if have => Reply::body(206, "2345")
                .header("Content-Range", "bytes 2-5/10")
                .header("Content-Length", "4"),
            ("GET", Some("bytes=7-9")) if have => Reply::body(206, "789")
                .header("Content-Range", "bytes 7-9/10")
                .header("Content-Length", "3"),
            ("GET", Some("bytes=4-")) if have => Reply::body(206, "456789")
                .header("Content-Range", "bytes 4-9/10")
                .header("Content-Length", "6"),
            ("GET", None) if have => Reply::body(200, "0123456789"),
            ("GET", _) if is_list(request) => listing(&[], &[], None),
            _ => Reply::status(404),
        }
    })
    .await;
    let store = store(&mock.url());
    let path = p("have.txt");
    assert_eq!(store.read_all(&path).await.unwrap(), "0123456789");
    assert_eq!(
        store.read_range(&path, ByteRange::new(2, 4)).await.unwrap(),
        "2345"
    );
    // A range that runs past the end is cut to the object, not refused.
    assert_eq!(
        store
            .read_range(&path, ByteRange::new(7, 100))
            .await
            .unwrap(),
        "789"
    );
    assert_eq!(
        store
            .read_range(&path, ByteRange::from_offset(4))
            .await
            .unwrap(),
        "456789"
    );
    // Nothing to fetch: no GET at all.
    let gets = |mock: &Mock| {
        mock.requests()
            .iter()
            .filter(|request| request.method == "GET" && !is_list(request))
            .count()
    };
    let before = gets(&mock);
    assert!(
        store
            .read_range(&path, ByteRange::new(3, 0))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .read_range(&path, ByteRange::new(10, 5))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .read_range(&path, ByteRange::new(99, 5))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(gets(&mock), before);
    // A missing file is still missing, whatever the range.
    let error = store
        .read_range(&p("gone.txt"), ByteRange::new(0, 0))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let error = store.read(&p("gone.txt"), None).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.path(), Some(&p("gone.txt")));
}

#[tokio::test]
async fn the_parents_of_a_write_are_asked_about_once() {
    let mock = Mock::start(one_object).await;
    let store = store(&mock.url());
    let heads = |mock: &Mock, key: &str| {
        mock.requests()
            .iter()
            .filter(|request| request.method == "HEAD" && request.path().ends_with(key))
            .count()
    };
    for name in ["one.txt", "two.txt", "three.txt"] {
        store
            .write_bytes(&p(&format!("a/b/{name}")), Bytes::from_static(b"x"))
            .await
            .unwrap_err(); // the mock has no object to show afterwards
    }
    assert_eq!(heads(&mock, "/pre/fix/a"), 1, "asked once, then remembered");
    assert_eq!(heads(&mock, "/pre/fix/a/b"), 1);

    // A parent that is a file refuses the write, and nothing is uploaded.
    let error = store
        .write_bytes(&p("have.txt/below.txt"), Bytes::from_static(b"x"))
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );
    assert_eq!(error.path(), Some(&p("have.txt")));
    assert!(
        mock.requests()
            .iter()
            .all(|request| !(request.method == "PUT" && request.path().contains("below"))),
    );
}

// ---- how failures are read ----------------------------------------------------------

/// A reply the mock gives to every request.
type Canned = fn(&Recorded) -> Reply;

async fn stat_error(reply: Canned) -> Error {
    let mock = Mock::start(reply).await;
    store(&mock.url()).list(&p("d")).await.err().unwrap()
}

#[tokio::test]
async fn canned_replies_map_to_the_kinds_the_engine_acts_on() {
    let cases: [(Canned, ErrorKind, bool); 12] = [
        (
            |_| s3_error(403, "SignatureDoesNotMatch"),
            ErrorKind::Auth,
            false,
        ),
        (
            |_| s3_error(403, "InvalidAccessKeyId"),
            ErrorKind::Auth,
            false,
        ),
        (|_| s3_error(400, "ExpiredToken"), ErrorKind::Auth, false),
        (
            |_| s3_error(403, "AccessDenied"),
            ErrorKind::Permission,
            false,
        ),
        (
            |_| s3_error(404, "NoSuchBucket"),
            ErrorKind::Permission,
            false,
        ),
        // A wrong clock is not a wrong password: signing in again would
        // not help, and neither would waiting.
        (
            |_| s3_error(403, "RequestTimeTooSkewed"),
            ErrorKind::Permission,
            false,
        ),
        (|_| s3_error(503, "SlowDown"), ErrorKind::Quota, true),
        (|_| s3_error(429, "TooManyRequests"), ErrorKind::Quota, true),
        (|_| s3_error(403, "QuotaExceeded"), ErrorKind::Quota, false),
        (
            |_| s3_error(500, "InternalError"),
            ErrorKind::Unreachable,
            true,
        ),
        (
            |_| s3_error(503, "ServiceUnavailable"),
            ErrorKind::Unreachable,
            true,
        ),
        // A proxy's error page, with no S3 code in it.
        (
            |_| Reply::body(502, "<html>Bad Gateway</html>"),
            ErrorKind::Unreachable,
            true,
        ),
    ];
    for (index, (reply, kind, retryable)) in cases.into_iter().enumerate() {
        let error = stat_error(reply).await;
        assert_eq!(error.kind(), kind, "case {index}: {error}");
        assert_eq!(error.is_retryable(), retryable, "case {index}: {error}");
        assert!(!error.to_string().contains(SECRET));
        assert!(
            !error.to_string().contains("AKIDEXAMPLE"),
            "case {index}: {error}"
        );
    }
}

#[tokio::test]
async fn a_dropped_or_silent_or_absent_server_is_unreachable() {
    let error = stat_error(|_| Reply::Close).await;
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(error.is_retryable());

    let nobody = closed_port().await;
    let error = store(&nobody).stat(&p("f")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert_eq!(error.path(), Some(&p("f")));

    // A server that never answers is the timeout layer's to cut short; the
    // backend itself waits, and reports nothing false.
    let mock = Mock::start(|_| Reply::Hang).await;
    let store = store(&mock.url());
    let waited = tokio::time::timeout(Duration::from_millis(200), store.stat(&p("f"))).await;
    assert!(waited.is_err(), "still waiting");
}

#[tokio::test]
async fn a_refused_head_is_explained_by_asking_again() {
    // A HEAD reply has no body, so a 403 does not say why. Wrong
    // credentials: the listing that follows says so.
    let mock = Mock::start(|request| match request.method.as_str() {
        "HEAD" => Reply::status(403),
        _ => s3_error(403, "InvalidAccessKeyId"),
    })
    .await;
    let error = store(&mock.url()).stat(&p("f")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Auth, "{error}");

    // Good credentials, one forbidden object: the listing works.
    let mock = Mock::start(|request| match request.method.as_str() {
        "HEAD" => Reply::status(403),
        _ => listing(&[("pre/fix/other.txt", 1)], &[], None),
    })
    .await;
    let error = store(&mock.url()).stat(&p("f")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error}");
    assert_eq!(error.path(), Some(&p("f")));
}

#[tokio::test]
async fn delete_tells_a_missing_path_from_a_folder_with_something_in_it() {
    let deletes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&deletes);
    let mock = Mock::start(move |request| {
        let query = request.query();
        match request.method.as_str() {
            "DELETE" => {
                counter.fetch_add(1, Ordering::SeqCst);
                Reply::status(204)
            }
            "GET" if query.contains("prefix=pre/fix/full/") => {
                listing(&[("pre/fix/full/a.txt", 1)], &[], None)
            }
            "GET" if query.contains("prefix=pre/fix/marked/") => {
                listing(&[("pre/fix/marked/", 0)], &[], None)
            }
            "GET" if is_list(request) => listing(&[], &[], None),
            _ => Reply::status(404),
        }
    })
    .await;
    let store = store(&mock.url());
    let error = store.delete(&p("gone")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let error = store.delete(&p("full")).await.unwrap_err();
    assert_eq!(
        error.kind(),
        ErrorKind::Conflict,
        "{error} after {:?}",
        mock.requests()
    );
    assert_eq!(error.reason(), Some(Reason::FolderNotEmpty));
    assert_eq!(deletes.load(Ordering::SeqCst), 0, "nothing was deleted");
    // A folder that is only another tool's marker object is empty, and
    // deleting it deletes the marker.
    store.delete(&p("marked")).await.unwrap();
    let last = mock
        .requests()
        .into_iter()
        .rfind(|r| r.method == "DELETE")
        .unwrap();
    assert_eq!(last.path(), "/bucket/pre/fix/marked/");
}

#[tokio::test]
async fn a_rename_copies_then_deletes_and_keeps_the_source_if_the_copy_fails() {
    // The copy is refused: the source must not be deleted.
    let mock = Mock::start(|request| {
        let have = request.path() == "/bucket/pre/fix/have.txt";
        match request.method.as_str() {
            "HEAD" if have => object_headers(Reply::status(200), 4),
            "GET" if is_list(request) => listing(&[], &[], None),
            "PUT" => s3_error(403, "AccessDenied"),
            _ => Reply::status(404),
        }
    })
    .await;
    let store = store(&mock.url());
    let error = store
        .rename(&p("have.txt"), &p("moved.txt"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error}");
    let requests = mock.requests();
    let copy = requests.iter().find(|r| r.method == "PUT").unwrap();
    assert_eq!(copy.path(), "/bucket/pre/fix/moved.txt");
    assert_eq!(
        copy.header("x-amz-copy-source"),
        Some("bucket/pre/fix/have.txt"),
        "a server-side copy: no bytes pass through the device"
    );
    assert!(
        requests.iter().all(|r| r.method != "DELETE"),
        "the source was kept"
    );
}
