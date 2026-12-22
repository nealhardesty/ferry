//! The WebDAV backend against a real server (ARCHITECTURE §13.2): rclone's
//! `serve webdav`, started by `make stores-up`.
//!
//! Every test here is ignored by default and says what it needs; `make
//! test-stores` runs them. rclone's is one WebDAV server among many, and a
//! lenient one: ROADMAP §2 lists the real servers the backend must also be
//! proven against.

#![cfg(feature = "webdav")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod net_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::webdav::{TEMP_PREFIX, WebDavConfig, WebDavStore};
use ferry_store::layer::{self, LayerConfig, RetryPolicy};
use ferry_store::testing::conformance;
use ferry_store::{
    Ability, Body, ByteRange, ErrorKind, Reason, RelPath, Store, StoreExt, Timestamp, WriteOptions,
    remove_tree,
};
use futures_util::stream;
use net_support::{Fault, FaultProxy, host_port, setting, unique};

fn config_at(base: &str, folder: &str) -> WebDavConfig {
    WebDavConfig::new(format!("{}/{folder}", base.trim_end_matches('/'))).with_password(
        setting("FERRY_TEST_WEBDAV_USER"),
        setting("FERRY_TEST_WEBDAV_PASSWORD"),
    )
}

fn config(folder: &str) -> WebDavConfig {
    config_at(&setting("FERRY_TEST_WEBDAV_URL"), folder)
}

/// A store rooted in a folder of its own, which is created first: a
/// location's root has to exist.
async fn store_in(folder: &str) -> WebDavStore {
    let top = WebDavStore::new(config("")).unwrap();
    top.create_dir(&p(folder)).await.unwrap();
    WebDavStore::new(config(folder)).unwrap()
}

async fn remove(folder: &str) {
    let top = WebDavStore::new(config("")).unwrap();
    let _ = remove_tree(&top, &p(folder)).await;
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn report(name: &str, report: &conformance::Report) {
    eprintln!("--- conformance: {name}\n{report}");
}

/// The order ARCHITECTURE §6.3 gives: construct, probe, declare what the
/// probe found, and only then hold the store to its declaration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn conformance_as_probed() {
    let folder = unique("conf-probed");
    let store = store_in(&folder).await;
    assert!(
        !store.abilities().has(Ability::SetModified) && !store.abilities().has(Ability::Usage),
        "what varies by server is off until a probe has seen it"
    );
    let probed = store.probe().await.unwrap();
    eprintln!("--- probe of rclone serve webdav");
    for check in &probed.checks {
        eprintln!(
            "  {:<24} declared {:<5} {:?}: {}",
            check.ability.code(),
            check.declared,
            check.outcome,
            check.note
        );
    }
    // What this server is known to do (SPEC §27, 2026-12-22).
    assert!(probed.abilities.has(Ability::Write));
    assert!(
        probed.abilities.has(Ability::SetModified),
        "rclone takes X-OC-Mtime"
    );
    assert!(probed.abilities.has(Ability::EmptyFolders));
    assert!(probed.abilities.has(Ability::AtomicWrites));
    assert!(probed.abilities.has(Ability::WriteIfAbsent));
    assert!(probed.abilities.has(Ability::CaseSensitive));
    assert!(
        !probed.abilities.has(Ability::Usage),
        "rclone reports no quota over a local folder"
    );

    let store = store.with_probed(&probed);
    assert!(store.abilities().has(Ability::SetModified));
    let again = store.probe().await.unwrap();
    let surprises: Vec<_> = again.surprises().collect();
    assert!(surprises.is_empty(), "{surprises:?}");

    let result = conformance::run(&store).await;
    report(
        "WebDAV as probed, nothing between the suite and the backend",
        &result,
    );
    result.assert_passed();
    remove(&folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn conformance_through_the_four_layers() {
    let folder = unique("conf-layers");
    let backend = store_in(&folder).await;
    let probed = backend.probe().await.unwrap();
    let backend = backend.with_probed(&probed);
    let stacked = layer::stack(Arc::new(backend), &LayerConfig::default());
    let result = conformance::run(&*stacked).await;
    report("WebDAV through names, limit, retry and timeout", &result);
    result.assert_passed();
    remove(&folder).await;
}

/// Without temporary names the store promises less, and still keeps every
/// promise it makes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn conformance_without_temporary_names() {
    let folder = unique("conf-direct");
    store_in(&folder).await;
    let store = WebDavStore::new(config(&folder).with_temp_names(false)).unwrap();
    assert!(!store.abilities().has(Ability::AtomicWrites));
    assert!(!store.abilities().has(Ability::WriteIfAbsent));
    let probed = store.probe().await.unwrap();
    let store = store.with_probed(&probed);
    let result = conformance::run(&store).await;
    report("WebDAV writing straight onto the file", &result);
    // In this mode the store does not promise that a failed upload leaves
    // nothing, yet against this server it often does (the half-written
    // file is deleted on a best effort). The suite's probe check counts
    // "better than declared" as a disagreement; that one is tolerated
    // here, and only that one.
    let better_than_declared = "the probe disagrees with the declaration: atomic_writes \
                                declared false but probed present (a half-written file was not visible)";
    let unexpected: Vec<_> = result
        .failures()
        .filter(|failure| {
            !matches!(&failure.outcome, conformance::Outcome::Failed(why) if why == better_than_declared)
        })
        .collect();
    assert!(
        unexpected.is_empty(),
        "the store does not conform:\n{result}"
    );
    remove(&folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn modified_times_are_set_on_write_and_afterwards() {
    let folder = unique("mtime");
    let store = store_in(&folder)
        .await
        .with_ability(Ability::SetModified, true);
    // 2020-02-02T02:02:02Z; WebDAV keeps whole seconds.
    let when = Timestamp::from_secs(1_580_608_922);
    let path = p("dir/timed.txt");
    let entry = store
        .write(
            &path,
            Body::from("timed"),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();
    assert_eq!(entry.modified, Some(when));
    assert_eq!(store.stat(&path).await.unwrap().modified, Some(when));
    let listed = store.list_all(&p("dir")).await.unwrap();
    assert_eq!(listed[0].modified, Some(when), "a listing agrees");

    let later = Timestamp::from_secs(1_321_009_871);
    let entry = store.set_modified(&path, later).await.unwrap();
    assert_eq!(entry.modified, Some(later));
    assert_eq!(
        store.read_all(&path).await.unwrap(),
        "timed",
        "the content is untouched"
    );

    // Milliseconds are cut to the second the server keeps, not rounded.
    let fine = Timestamp::from_millis(1_580_608_922_999);
    let entry = store
        .write(
            &path,
            Body::from("again"),
            WriteOptions::new().modified(fine),
        )
        .await
        .unwrap();
    assert_eq!(entry.modified, Some(when));
    remove(&folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn a_failed_upload_leaves_no_file_and_no_temporary_file() {
    let folder = unique("atomic");
    let store = store_in(&folder).await;
    let path = p("dir/file.bin");
    store
        .write_bytes(&path, Bytes::from_static(b"the old content"))
        .await
        .unwrap();

    // A body that fails half way.
    let failing = Body::from_stream(stream::iter([
        Ok(Bytes::from(vec![7_u8; 256 * 1024])),
        Err(ferry_store::Error::corrupt(
            "the source changed while it was read",
        )),
    ]));
    let error = store
        .write(&path, failing, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Corrupt, "{error}");

    // A body shorter and longer than promised.
    for promised in [3_u64, 300] {
        let error = store
            .write(
                &path,
                Body::from("ten bytes!"),
                WriteOptions::new().expect_size(promised),
            )
            .await
            .unwrap_err();
        assert_eq!(error.reason(), Some(Reason::SizeMismatch), "{error}");
    }

    // A caller that goes away mid-upload.
    let slow = Body::from_stream(stream::unfold(0_u32, |sent| async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        Some((Ok(Bytes::from(vec![1_u8; 64 * 1024])), sent + 1))
    }));
    let abandoned = tokio::time::timeout(
        Duration::from_millis(300),
        store.write(&path, slow, WriteOptions::new()),
    )
    .await;
    assert!(abandoned.is_err(), "the upload was still running");
    // The clean-up of a dropped upload runs in the background.
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(store.read_all(&path).await.unwrap(), "the old content");
    // Look underneath the store, which hides its own temporary files.
    let raw = reqwest::Client::new()
        .request(
            reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
            format!(
                "{}/{folder}/dir/",
                setting("FERRY_TEST_WEBDAV_URL").trim_end_matches('/')
            ),
        )
        .basic_auth(
            setting("FERRY_TEST_WEBDAV_USER"),
            Some(setting("FERRY_TEST_WEBDAV_PASSWORD")),
        )
        .header("Depth", "1")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(raw.contains("file.bin"), "{raw}");
    assert!(
        !raw.contains(TEMP_PREFIX),
        "a temporary file was left behind: {raw}"
    );
    remove(&folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn a_large_file_streams_up_and_down_and_ranges_work() {
    let folder = unique("large");
    let store = store_in(&folder).await;
    let total: usize = 9 * 1024 * 1024 + 5;
    let whole: Vec<u8> = (0..total)
        .map(|i| ((i * 31 + i / 4099) % 251) as u8)
        .collect();
    let chunks: Vec<_> = whole
        .chunks(700_001)
        .map(|c| Ok(Bytes::copy_from_slice(c)))
        .collect();
    let path = p("big/with space & ünïcode.bin");
    // No size given: the upload is chunked.
    let entry = store
        .write(
            &path,
            Body::from_stream(stream::iter(chunks)),
            WriteOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(entry.size, Some(total as u64));
    assert!(entry.version.is_some(), "rclone gives an ETag");
    assert_eq!(store.read_all(&path).await.unwrap().as_ref(), &whole[..]);
    let slice = store
        .read_range(&path, ByteRange::new(4_000_000, 33))
        .await
        .unwrap();
    assert_eq!(slice.as_ref(), &whole[4_000_000..4_000_033]);
    let tail = store
        .read_range(&path, ByteRange::from_offset(total as u64 - 7))
        .await
        .unwrap();
    assert_eq!(tail.as_ref(), &whole[total - 7..]);
    let past = store
        .read_range(&path, ByteRange::new(total as u64 - 2, 100))
        .await
        .unwrap();
    assert_eq!(past.as_ref(), &whole[total - 2..]);

    let copy = store.copy(&path, &p("big/copy.bin")).await.unwrap();
    assert_eq!(copy.size, Some(total as u64));
    let moved = store.rename(&p("big"), &p("moved")).await.unwrap();
    assert!(moved.is_folder());
    assert_eq!(store.list_all(&p("moved")).await.unwrap().len(), 2);
    assert!(!store.exists(&p("big")).await.unwrap());
    remove(&folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn wrong_credentials_are_auth_and_a_dead_host_is_unreachable() {
    let folder = unique("errors");
    let good = store_in(&folder).await;
    let path = p("exists.txt");
    good.write_bytes(&path, Bytes::from_static(b"x"))
        .await
        .unwrap();
    let base = setting("FERRY_TEST_WEBDAV_URL");
    let at = format!("{}/{folder}", base.trim_end_matches('/'));

    let wrong = WebDavStore::new(
        WebDavConfig::new(&at).with_password(setting("FERRY_TEST_WEBDAV_USER"), "not-the-password"),
    )
    .unwrap();
    let anonymous = WebDavStore::new(WebDavConfig::new(&at)).unwrap();
    for (who, store) in [("a wrong password", &wrong), ("no sign-in", &anonymous)] {
        let cases = [
            ("stat", store.stat(&path).await.map(|_| ()).unwrap_err()),
            (
                "list",
                store.list(&RelPath::root()).await.map(|_| ()).unwrap_err(),
            ),
            (
                "read",
                store.read(&path, None).await.map(|_| ()).unwrap_err(),
            ),
            (
                "write",
                store
                    .write_bytes(&p("new.txt"), Bytes::from_static(b"y"))
                    .await
                    .map(|_| ())
                    .unwrap_err(),
            ),
            ("delete", store.delete(&path).await.unwrap_err()),
            ("probe", store.probe().await.map(|_| ()).unwrap_err()),
        ];
        for (what, error) in cases {
            assert_eq!(error.kind(), ErrorKind::Auth, "{what} with {who}: {error}");
            assert!(!error.is_retryable());
            assert!(!error.to_string().contains("not-the-password"));
        }
    }

    let dead = WebDavStore::new(WebDavConfig::new("http://127.0.0.1:1/dav")).unwrap();
    for error in [
        dead.stat(&path).await.map(|_| ()).unwrap_err(),
        dead.list(&RelPath::root()).await.map(|_| ()).unwrap_err(),
        dead.write_bytes(&path, Bytes::from_static(b"z"))
            .await
            .map(|_| ())
            .unwrap_err(),
        dead.probe().await.map(|_| ()).unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
        assert!(error.is_retryable() && error.kind().is_waiting());
    }

    // A location whose root folder is not there.
    let nowhere = WebDavStore::new(config(&unique("never-made"))).unwrap();
    let error = nowhere.list(&RelPath::root()).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound, "{error}");

    let error = good.stat(&p("missing.txt")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.path(), Some(&p("missing.txt")));
    remove(&folder).await;
}

/// The four layers on a real backend, with the network broken on purpose
/// (ARCHITECTURE §6.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the WebDAV test server: make stores-up, then make test-stores"]
async fn retries_and_timeouts_behave_when_the_network_fails() {
    let upstream = host_port(&setting("FERRY_TEST_WEBDAV_URL"));
    let folder = unique("faults");
    let direct = store_in(&folder).await;
    let path = p("kept.txt");
    direct
        .write_bytes(&path, Bytes::from_static(b"still here"))
        .await
        .unwrap();

    let fast = RetryPolicy {
        max_attempts: 4,
        base_delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(100),
        factor: 2.0,
        jitter: 0.0,
    };
    let through = |proxy: &FaultProxy, layers: &LayerConfig| {
        let backend = WebDavStore::new(config_at(&proxy.url(), &folder)).unwrap();
        layer::stack(Arc::new(backend), layers)
    };

    let proxy = FaultProxy::start(&upstream).await;
    let layers = LayerConfig::default().with_retry(fast.clone());
    let store = through(&proxy, &layers);
    proxy.next(Fault::Reset, 2);
    assert_eq!(store.stat(&path).await.unwrap().size, Some(10));
    assert!(proxy.connections() >= 3);
    proxy.next(Fault::Reset, 2);
    assert_eq!(store.read_all(&path).await.unwrap(), "still here");
    proxy.next(Fault::Reset, 2);
    let rewritten = store
        .write_bytes(&p("retried.txt"), Bytes::from_static(b"sent again"))
        .await
        .unwrap();
    assert_eq!(rewritten.size, Some(10));

    proxy.always(Fault::Reset);
    let store = through(&proxy, &layers);
    let before = proxy.connections();
    let started = Instant::now();
    let error = store.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(proxy.connections() - before >= 4, "four attempts");
    assert!(started.elapsed() >= Duration::from_millis(20 + 40 + 80));

    proxy.always(Fault::Stall);
    let quick = LayerConfig::default()
        .with_retry(RetryPolicy::none())
        .with_timeout(Duration::from_millis(300));
    let store = through(&proxy, &quick);
    let started = Instant::now();
    let error = store.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert!(started.elapsed() < Duration::from_secs(5));

    let patient = LayerConfig::default()
        .with_retry(fast)
        .with_timeout(Duration::from_millis(300));
    let store = through(&proxy, &patient);
    proxy.next(Fault::Stall, 2);
    assert_eq!(store.read_all(&path).await.unwrap(), "still here");

    proxy.always(Fault::None);
    assert_eq!(direct.read_all(&path).await.unwrap(), "still here");
    remove(&folder).await;
}
