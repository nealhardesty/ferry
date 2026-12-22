//! Unit tests of the WebDAV backend against the in-process mock server:
//! what is sent (addresses, sign-in, the verbs and headers of each call)
//! and how canned replies are read. `tests/webdav.rs` runs the same code
//! against a real server.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::backend::net::mock::{Mock, Recorded, Reply as Canned, closed_port};
use crate::store::StoreExt;

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn store(url: &str) -> WebDavStore {
    WebDavStore::new(WebDavConfig::new(format!("{url}/dav/my files"))).unwrap()
}

fn signed_in(url: &str) -> WebDavStore {
    WebDavStore::new(
        WebDavConfig::new(format!("{url}/dav/my files")).with_password("ferry", "open sesame"),
    )
    .unwrap()
}

fn file(href: &str, size: u64) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype/>\
         <D:getcontentlength>{size}</D:getcontentlength>\
         <D:getlastmodified>Tue, 22 Dec 2026 10:11:12 GMT</D:getlastmodified>\
         <D:getetag>\"tag-{size}\"</D:getetag></D:prop>\
         <D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

fn folder(href: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype>\
         <D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status>\
         </D:propstat></D:response>"
    )
}

fn multi(responses: &[String]) -> Canned {
    Canned::body(
        207,
        format!(
            "<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">{}</D:multistatus>",
            responses.concat()
        ),
    )
    .header("Content-Type", "application/xml")
}

const ROOT: &str = "/dav/my%20files";

/// A small tree: `have.txt` (4 bytes), `dir/` holding `in.txt`, `empty/`.
fn tree(request: &Recorded) -> Canned {
    let path = request.path();
    let depth = request.header("depth").unwrap_or("0");
    match request.method.as_str() {
        "PROPFIND" => match path.trim_end_matches('/') {
            "/dav/my%20files" => multi(&[
                folder(&format!("{ROOT}/")),
                file(&format!("{ROOT}/have.txt"), 4),
                folder(&format!("{ROOT}/dir/")),
                folder(&format!("{ROOT}/empty/")),
                file(&format!("{ROOT}/.ferry-tmp-0011-upload.bin"), 9),
            ]),
            "/dav/my%20files/have.txt" => multi(&[file(&format!("{ROOT}/have.txt"), 4)]),
            "/dav/my%20files/dir" if depth == "0" => multi(&[folder(&format!("{ROOT}/dir/"))]),
            "/dav/my%20files/dir" => multi(&[
                folder(&format!("{ROOT}/dir/")),
                file(&format!("{ROOT}/dir/in.txt"), 2),
            ]),
            "/dav/my%20files/empty" => multi(&[folder(&format!("{ROOT}/empty/"))]),
            _ => Canned::status(404),
        },
        "GET" if path == "/dav/my%20files/have.txt" => Canned::body(200, "have"),
        "PUT" | "MKCOL" => Canned::status(201),
        "MOVE" | "COPY" => Canned::status(201),
        "DELETE" => Canned::status(204),
        _ => Canned::status(404),
    }
}

fn sent(mock: &Mock, method: &str) -> Vec<Recorded> {
    mock.requests()
        .into_iter()
        .filter(|request| request.method == method)
        .collect()
}

// ---- construction ----------------------------------------------------------------

#[test]
fn addresses_that_cannot_work_are_refused() {
    for bad in [
        "cloud.example.com/dav",
        "ftp://cloud.example.com/dav",
        "https:///dav",
        "https://alice:secret@cloud.example.com/dav",
        "https://cloud.example.com/%ff",
    ] {
        let error = WebDavStore::new(WebDavConfig::new(bad)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{bad}");
        assert!(!error.to_string().contains("secret"));
    }
}

#[test]
fn the_declaration_before_any_probe() {
    let store = store("https://cloud.example.com");
    let has = |ability| store.abilities().has(ability);
    for ability in [
        Ability::Write,
        Ability::ModifiedTimes,
        Ability::VersionTags,
        Ability::Rename,
        Ability::AtomicRename,
        Ability::Copy,
        Ability::EmptyFolders,
        Ability::RangeReads,
        Ability::AtomicWrites,
        Ability::WriteIfAbsent,
    ] {
        assert!(has(ability), "{ability:?}");
    }
    for ability in [
        Ability::SetModified,
        Ability::Usage,
        Ability::WriteIfVersion,
        Ability::StableIds,
        Ability::ContentHash,
        Ability::ChangeFeed,
    ] {
        assert!(!has(ability), "{ability:?}");
    }
    assert_eq!(store.abilities().modified_precision_ms, 1_000);
    let direct =
        WebDavStore::new(WebDavConfig::new("https://cloud.example.com/dav").with_temp_names(false))
            .unwrap();
    assert!(!direct.abilities().has(Ability::AtomicWrites));
    assert!(!direct.abilities().has(Ability::WriteIfAbsent));
}

#[test]
fn addresses_are_encoded_once_and_hrefs_are_read_back() {
    // Typed with a space or pasted with %20: the same location.
    let typed = store("https://cloud.example.com");
    let pasted = WebDavStore::new(WebDavConfig::new(
        "https://cloud.example.com/dav/my%20files/",
    ))
    .unwrap();
    for store in [&typed, &pasted] {
        assert_eq!(store.uri(&RelPath::root(), true), "/dav/my%20files/");
        assert_eq!(
            store.uri(&p("a b/c#d?e%f+g&h/é.txt"), false),
            "/dav/my%20files/a%20b/c%23d%3Fe%25f%2Bg%26h/%C3%A9.txt"
        );
        assert_eq!(store.uri(&p("dir"), true), "/dav/my%20files/dir/");
    }
    let path_of = |href: &str| typed.path_of(href).map(|path| path.as_str().to_owned());
    assert_eq!(path_of("/dav/my%20files/"), Some(String::new()));
    assert_eq!(path_of("/dav/my%20files"), Some(String::new()));
    assert_eq!(
        path_of("/dav/my%20files/a%20b/%C3%A9.txt"),
        Some("a b/é.txt".to_owned())
    );
    assert_eq!(path_of("/dav/my files/dir/"), Some("dir".to_owned()));
    assert_eq!(
        path_of("https://cloud.example.com/dav/my%20files/x%2By"),
        Some("x+y".to_owned())
    );
    // Outside the location, or not a path Ferry can name.
    assert_eq!(path_of("/dav/my%20files-other/x"), None);
    assert_eq!(path_of("/elsewhere/x"), None);
    assert_eq!(path_of("/dav/my%20files/a/../b"), None);
    assert_eq!(path_of("/dav/my%20files/%ff"), None);

    // A location at the server's root.
    let top = WebDavStore::new(WebDavConfig::new("http://nas.local:8080")).unwrap();
    assert_eq!(top.uri(&RelPath::root(), true), "/");
    assert_eq!(top.uri(&p("a"), false), "/a");
    assert_eq!(
        top.path_of("/a/b/").map(|path| path.as_str().to_owned()),
        Some("a/b".to_owned())
    );
}

#[test]
fn nothing_secret_is_in_debug_output() {
    let config =
        WebDavConfig::new("https://cloud.example.com/dav").with_password("alice", "s3cret");
    let store = WebDavStore::new(config.clone()).unwrap();
    let text = format!("{config:?} {store:?}");
    assert!(!text.contains("s3cret"), "{text}");
    assert!(text.contains("cloud.example.com"));
}

// ---- signing in --------------------------------------------------------------------

#[tokio::test]
async fn no_password_is_sent_until_the_server_asks_and_then_basic() {
    let mock = Mock::start(|request| match request.header("authorization") {
        Some("Basic ZmVycnk6b3BlbiBzZXNhbWU=") => tree(request),
        Some(_) => Canned::status(401).header("WWW-Authenticate", "Basic realm=\"dav\""),
        None => Canned::status(401).header("WWW-Authenticate", "Basic realm=\"dav\""),
    })
    .await;
    let store = signed_in(&mock.url());
    assert_eq!(store.stat(&p("have.txt")).await.unwrap().size, Some(4));
    assert_eq!(store.stat(&p("have.txt")).await.unwrap().size, Some(4));
    let requests = mock.requests();
    assert_eq!(requests.len(), 3, "one challenge, then signed requests");
    assert_eq!(
        requests[0].header("authorization"),
        None,
        "nothing before the challenge"
    );
    assert!(requests[1].header("authorization").is_some());
    assert!(
        requests[2].header("authorization").is_some(),
        "and from then on, at once"
    );
}

#[tokio::test]
async fn digest_is_preferred_and_the_password_never_leaves() {
    let challenge =
        "Digest realm=\"dav\", nonce=\"abc123\", qop=\"auth\", algorithm=SHA-256, opaque=\"op\"";
    let mock = Mock::start(move |request| match request.header("authorization") {
        Some(value) if value.starts_with("Digest ") => tree(request),
        _ => Canned::status(401)
            .header("WWW-Authenticate", "Basic realm=\"dav\"")
            .header("WWW-Authenticate", challenge),
    })
    .await;
    let store = signed_in(&mock.url());
    store.stat(&p("have.txt")).await.unwrap();
    store.list_all(&p("dir")).await.unwrap();
    let requests = mock.requests();
    let signed: Vec<_> = requests
        .iter()
        .filter_map(|request| request.header("authorization"))
        .collect();
    assert_eq!(signed.len(), 2);
    for value in &signed {
        assert!(value.contains("username=\"ferry\""), "{value}");
        assert!(value.contains("nonce=\"abc123\""));
        assert!(value.contains("algorithm=SHA-256"));
        assert!(value.contains("opaque=\"op\""));
        assert!(
            !value.contains("sesame"),
            "the password is not in a Digest header"
        );
    }
    assert!(
        signed[0].contains("uri=\"/dav/my%20files/have.txt\""),
        "{}",
        signed[0]
    );
    assert!(signed[0].contains("nc=00000001"));
    assert!(
        signed[1].contains("nc=00000002"),
        "the count goes up: {}",
        signed[1]
    );
    assert!(signed[1].contains("uri=\"/dav/my%20files/dir/\""));

    // The response is what the server would compute.
    let field = |name: &str| {
        let after = signed[0].split(&format!("{name}=\"")).nth(1).unwrap();
        after.split('"').next().unwrap().to_owned()
    };
    let Some(Challenge::Digest(parsed)) = auth::strongest([challenge].into_iter()) else {
        panic!("not digest");
    };
    let expected = auth::digest(
        &parsed,
        "ferry",
        "open sesame",
        "PROPFIND",
        "/dav/my%20files/have.txt",
        1,
        &field("cnonce"),
    );
    assert_eq!(signed[0], &expected);
}

#[tokio::test]
async fn a_stale_nonce_is_replaced_and_a_wrong_password_is_auth() {
    // The first nonce expires after one use.
    let uses = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&uses);
    let mock = Mock::start(move |request| {
        let header = request.header("authorization").unwrap_or_default();
        if header.contains("nonce=\"second\"") {
            return tree(request);
        }
        if header.contains("nonce=\"first\"") && counter.fetch_add(1, Ordering::SeqCst) == 0 {
            return tree(request);
        }
        let stale = header.contains("nonce=\"first\"");
        let nonce = if stale { "second" } else { "first" };
        Canned::status(401).header(
            "WWW-Authenticate",
            &format!("Digest realm=\"dav\", nonce=\"{nonce}\", qop=\"auth\", stale={stale}"),
        )
    })
    .await;
    let store = signed_in(&mock.url());
    store.stat(&p("have.txt")).await.unwrap();
    store.stat(&p("have.txt")).await.unwrap();
    assert_eq!(mock.requests().len(), 4, "challenge, ok, stale, ok");

    // Always refused: Auth, after a bounded number of tries.
    for challenge in [
        "Basic realm=\"dav\"",
        "Digest realm=\"dav\", nonce=\"n\", qop=\"auth\"",
        "Digest realm=\"dav\", nonce=\"n\", qop=\"auth\", stale=true",
        "Negotiate",
    ] {
        let mock =
            Mock::start(move |_| Canned::status(401).header("WWW-Authenticate", challenge)).await;
        let error = signed_in(&mock.url())
            .stat(&p("have.txt"))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth, "{challenge}: {error}");
        assert!(!error.is_retryable());
        assert!(
            mock.requests().len() <= 4,
            "{challenge}: {} requests",
            mock.requests().len()
        );
        assert!(!error.to_string().contains("sesame"));
    }
}

#[tokio::test]
async fn a_bearer_token_is_sent_with_every_request() {
    let mock = Mock::start(tree).await;
    let config = WebDavConfig::new(format!("{}/dav/my files", mock.url())).with_bearer("tok");
    WebDavStore::new(config)
        .unwrap()
        .stat(&p("have.txt"))
        .await
        .unwrap();
    assert_eq!(
        mock.requests()[0].header("authorization"),
        Some("Bearer tok")
    );
}

// ---- what is sent ---------------------------------------------------------------------

#[tokio::test]
async fn a_listing_is_one_propfind_and_shows_what_is_directly_inside() {
    let mock = Mock::start(tree).await;
    let store = store(&mock.url());
    let entries = store.list_all(&RelPath::root()).await.unwrap();
    let names: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(
        names,
        ["have.txt", "dir", "empty"],
        "not itself, not an upload in flight"
    );
    assert_eq!(entries[0].size, Some(4));
    assert_eq!(entries[0].version, Some(Version::new("tag-4")));
    assert_eq!(
        entries[0].modified,
        Some(Timestamp::from_secs(1_797_934_272))
    );
    assert!(entries[1].is_folder());

    let requests = mock.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "PROPFIND");
    assert_eq!(requests[0].path(), "/dav/my%20files/");
    assert_eq!(requests[0].header("depth"), Some("1"));
    let body = String::from_utf8_lossy(&requests[0].body).into_owned();
    assert!(
        body.contains("getetag") && !body.contains("allprop"),
        "{body}"
    );

    // A file is not a folder; nothing is not found.
    let error = store.list(&p("have.txt")).await.err().unwrap();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );
    let error = store.list(&p("gone")).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.path(), Some(&p("gone")));
}

#[tokio::test]
async fn a_write_goes_to_a_temporary_name_and_is_moved_into_place() {
    // The tree, on a server that shows an upload in flight when asked for
    // it by name, with a time of its own choosing.
    let mock = Mock::start(|request| {
        if request.method == "PROPFIND" && request.path().contains("/dir/.ferry-tmp-") {
            multi(&[file(request.path(), 5)])
        } else {
            tree(request)
        }
    })
    .await;
    let origin = mock.url();
    let store = store(&origin).with_ability(Ability::SetModified, true);
    // The server ignores X-OC-Mtime and has no PROPPATCH: the store cannot
    // make the time hold, and must refuse rather than claim it.
    let error = store
        .write(
            &p("dir/new.txt"),
            Body::from("fresh"),
            WriteOptions::new().modified(Timestamp::from_secs(1_580_608_922)),
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::MissingAbility), "{error}");
    let put = &sent(&mock, "PUT")[0];
    assert!(
        put.path().starts_with("/dav/my%20files/dir/.ferry-tmp-"),
        "{}",
        put.path()
    );
    assert!(put.path().ends_with("-new.txt"));
    assert_eq!(put.body, b"fresh");
    assert_eq!(put.header("x-oc-mtime"), Some("1580608922"));
    assert_eq!(put.header("content-length"), Some("5"));
    assert!(
        sent(&mock, "MOVE").is_empty(),
        "nothing was moved into place"
    );
    let deleted = &sent(&mock, "DELETE")[0];
    assert_eq!(deleted.path(), put.path(), "the temporary file was removed");

    // Without a time: PUT, then MOVE over the name.
    let error = store
        .write(&p("dir/new.txt"), Body::from("fresh"), WriteOptions::new())
        .await
        .unwrap_err(); // the mock has no new.txt to show afterwards
    assert_eq!(error.kind(), ErrorKind::NotFound);
    let put = sent(&mock, "PUT").pop().unwrap();
    let moved = sent(&mock, "MOVE").pop().unwrap();
    assert_eq!(moved.path(), put.path());
    assert_eq!(
        moved.header("destination"),
        Some(format!("{origin}/dav/my%20files/dir/new.txt").as_str())
    );
    assert_eq!(moved.header("overwrite"), Some("T"));

    // Only if absent: the move refuses to overwrite.
    let _ = store
        .write(
            &p("dir/other.txt"),
            Body::from("x"),
            WriteOptions::new().if_absent(),
        )
        .await;
    assert_eq!(
        sent(&mock, "MOVE").pop().unwrap().header("overwrite"),
        Some("F")
    );
    // And what is already there is not even uploaded over.
    let puts = sent(&mock, "PUT").len();
    let error = store
        .write(
            &p("have.txt"),
            Body::from("x"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::AlreadyExists));
    assert_eq!(sent(&mock, "PUT").len(), puts);
}

#[tokio::test]
async fn a_move_that_finds_something_there_is_already_exists() {
    let mock = Mock::start(|request| match request.method.as_str() {
        "MOVE" | "COPY" => Canned::status(412),
        _ => tree(request),
    })
    .await;
    let store = store(&mock.url());
    let error = store
        .write(
            &p("dir/raced.txt"),
            Body::from("x"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::AlreadyExists))
    );
    assert_eq!(
        sent(&mock, "DELETE").len(),
        1,
        "the temporary file was removed"
    );
    let error = store
        .rename(&p("have.txt"), &p("dir/raced.txt"))
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::AlreadyExists));
    let error = store
        .copy(&p("have.txt"), &p("dir/raced.txt"))
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::AlreadyExists));
    for verb in ["MOVE", "COPY"] {
        let last = sent(&mock, verb).pop().unwrap();
        assert_eq!(last.header("overwrite"), Some("F"), "{verb}");
    }
}

#[tokio::test]
async fn what_the_store_does_not_declare_it_refuses_without_asking() {
    let mock = Mock::start(tree).await;
    let store = store(&mock.url());
    let refused = [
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
            .set_modified(&p("have.txt"), Timestamp::from_secs(1))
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
async fn folders_are_made_parents_first_and_deleted_only_when_empty() {
    let mock = Mock::start(tree).await;
    let store = store(&mock.url());
    store.create_dir(&p("dir/a/b/c")).await.unwrap();
    let made: Vec<_> = sent(&mock, "MKCOL")
        .iter()
        .map(|r| r.path().to_owned())
        .collect();
    assert_eq!(
        made,
        [
            "/dav/my%20files/dir/a/",
            "/dav/my%20files/dir/a/b/",
            "/dav/my%20files/dir/a/b/c/"
        ]
    );
    // Already there: nothing to do. In the way: refused.
    store.create_dir(&p("dir")).await.unwrap();
    assert_eq!(sent(&mock, "MKCOL").len(), 3);
    let error = store.create_dir(&p("have.txt/below")).await.unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::NotAFolder))
    );
    assert_eq!(error.path(), Some(&p("have.txt")));

    // WebDAV's DELETE would take the whole tree; the store's does not.
    let error = store.delete(&p("dir")).await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::FolderNotEmpty));
    assert!(sent(&mock, "DELETE").is_empty());
    store.delete(&p("empty")).await.unwrap();
    assert_eq!(sent(&mock, "DELETE")[0].path(), "/dav/my%20files/empty/");
    store.delete(&p("have.txt")).await.unwrap();
    let error = store.delete(&p("gone")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(sent(&mock, "DELETE").len(), 2);
}

#[tokio::test]
async fn a_read_checks_what_is_there_and_survives_a_server_that_ignores_ranges() {
    // This server sends the whole file whatever the Range header says.
    let mock = Mock::start(tree).await;
    let store = store(&mock.url());
    assert_eq!(store.read_all(&p("have.txt")).await.unwrap(), "have");
    assert_eq!(
        store
            .read_range(&p("have.txt"), ByteRange::new(1, 2))
            .await
            .unwrap(),
        "av"
    );
    assert_eq!(
        sent(&mock, "GET").pop().unwrap().header("range"),
        Some("bytes=1-2")
    );
    assert_eq!(
        store
            .read_range(&p("have.txt"), ByteRange::from_offset(3))
            .await
            .unwrap(),
        "e"
    );
    assert_eq!(
        sent(&mock, "GET").pop().unwrap().header("range"),
        Some("bytes=3-3")
    );
    let gets = sent(&mock, "GET").len();
    assert!(
        store
            .read_range(&p("have.txt"), ByteRange::new(4, 9))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .read_range(&p("have.txt"), ByteRange::new(2, 0))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(sent(&mock, "GET").len(), gets, "nothing to fetch");
    // A folder is never fetched: some servers would answer with a web page.
    let error = store.read(&p("dir"), None).await.err().unwrap();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::IsAFolder))
    );
    assert_eq!(sent(&mock, "GET").len(), gets);
}

#[tokio::test]
async fn usage_reads_the_quota_properties() {
    let mock = Mock::start(|_| {
        Canned::body(
            207,
            "<d:multistatus xmlns:d=\"DAV:\"><d:response><d:href>/dav/my%20files/</d:href>\
             <d:propstat><d:prop><d:quota-used-bytes>300</d:quota-used-bytes>\
             <d:quota-available-bytes>700</d:quota-available-bytes></d:prop>\
             <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>",
        )
    })
    .await;
    let store = store(&mock.url()).with_ability(Ability::Usage, true);
    let usage = store.usage().await.unwrap();
    assert_eq!(
        (usage.used, usage.available, usage.total),
        (Some(300), Some(700), Some(1000))
    );

    // A server with no quota to report: the ability is not there.
    let mock = Mock::start(tree).await;
    let error = store_with_usage(&mock.url()).usage().await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::MissingAbility));
}

fn store_with_usage(url: &str) -> WebDavStore {
    store(url).with_ability(Ability::Usage, true)
}

// ---- how failures are read ---------------------------------------------------------------

#[tokio::test]
async fn canned_statuses_map_to_the_kinds_the_engine_acts_on() {
    type Case = (fn(&Recorded) -> Canned, ErrorKind, bool);
    let cases: [Case; 11] = [
        (|_| Canned::status(401), ErrorKind::Auth, false),
        (|_| Canned::status(403), ErrorKind::Permission, false),
        (|_| Canned::status(423), ErrorKind::Locked, true),
        (|_| Canned::status(507), ErrorKind::Quota, false),
        (|_| Canned::status(413), ErrorKind::Quota, false),
        (
            |_| Canned::status(429).header("Retry-After", "7"),
            ErrorKind::Quota,
            true,
        ),
        (|_| Canned::status(500), ErrorKind::Unreachable, true),
        (|_| Canned::status(502), ErrorKind::Unreachable, true),
        (
            |_| Canned::status(503).header("Retry-After", "3"),
            ErrorKind::Unreachable,
            true,
        ),
        // A web server that is not WebDAV, and a sign-in page.
        (
            |_| Canned::body(200, "<html>Welcome</html>"),
            ErrorKind::Unsupported,
            false,
        ),
        (
            |_| Canned::body(207, "<html>Sign in</html>"),
            ErrorKind::Corrupt,
            false,
        ),
    ];
    for (index, (reply, kind, retryable)) in cases.into_iter().enumerate() {
        let mock = Mock::start(reply).await;
        let error = store(&mock.url()).stat(&p("f.txt")).await.unwrap_err();
        assert_eq!(error.kind(), kind, "case {index}: {error}");
        assert_eq!(error.is_retryable(), retryable, "case {index}: {error}");
        assert_eq!(error.path(), Some(&p("f.txt")), "case {index}");
    }
    let mock = Mock::start(|_| Canned::status(429).header("Retry-After", "7")).await;
    let error = store(&mock.url()).stat(&p("f.txt")).await.unwrap_err();
    assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));

    // A full server on upload is Quota, and the temporary file is removed.
    let mock = Mock::start(|request| match request.method.as_str() {
        "PUT" => Canned::status(507),
        _ => tree(request),
    })
    .await;
    let error = store(&mock.url())
        .write_bytes(&p("dir/big.bin"), Bytes::from_static(b"x"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Quota, "{error}");
    assert!(!error.is_retryable());
    assert_eq!(sent(&mock, "DELETE").len(), 1);
}

#[tokio::test]
async fn a_momentary_lock_is_waited_out() {
    let seen = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&seen);
    let mock = Mock::start(move |request| {
        if counter.fetch_add(1, Ordering::SeqCst) < 2 {
            Canned::status(423)
        } else {
            tree(request)
        }
    })
    .await;
    assert_eq!(
        store(&mock.url()).stat(&p("have.txt")).await.unwrap().size,
        Some(4)
    );
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test]
async fn a_redirect_is_never_followed_with_a_webdav_verb() {
    let elsewhere = Mock::start(tree).await;
    let target = format!("{}/dav/my%20files/have.txt", elsewhere.url());
    let mock = Mock::start(move |request| match request.method.as_str() {
        "PROPFIND" => tree(request),
        _ => Canned::status(302).header("Location", &target),
    })
    .await;
    let store = store(&mock.url());
    let error = store.delete(&p("have.txt")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
    let error = store.read(&p("have.txt"), None).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
    assert!(
        elsewhere.requests().is_empty(),
        "nothing was replayed elsewhere"
    );
}

#[tokio::test]
async fn a_dropped_or_absent_server_is_unreachable() {
    let mock = Mock::start(|_| Canned::Close).await;
    let error = store(&mock.url()).stat(&p("f")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(error.is_retryable());
    let error = store(&closed_port().await)
        .list(&RelPath::root())
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    let error = store(&closed_port().await)
        .write_bytes(&p("f"), Bytes::from_static(b"x"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
}

#[test]
fn slicing_a_whole_file_down_to_a_range() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let cut = |skip: u64, take: Option<u64>| {
        let chunks =
            ["01", "", "234", "56789"].map(|chunk| Ok(Bytes::from_static(chunk.as_bytes())));
        let inner: ByteStream = Box::pin(stream::iter(chunks));
        let bytes = runtime
            .block_on(crate::body::collect_bytes(sliced(inner, skip, take)))
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    assert_eq!(cut(0, None), "0123456789");
    assert_eq!(cut(0, Some(3)), "012");
    assert_eq!(cut(1, Some(1)), "1");
    assert_eq!(cut(2, Some(4)), "2345");
    assert_eq!(cut(4, Some(100)), "456789");
    assert_eq!(cut(9, None), "9");
    assert_eq!(cut(10, None), "");
    assert_eq!(cut(3, Some(0)), "");
}
