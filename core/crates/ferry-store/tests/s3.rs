//! The S3 backend against a real server (ARCHITECTURE §13.2): rclone's
//! `serve s3`, started by `make stores-up`.
//!
//! Every test here is ignored by default and says what it needs; `make
//! test-stores` runs them. rclone's server is a small subset of S3, so
//! passing here is necessary and not sufficient: ROADMAP §2 lists the real
//! services the backend must also be proven against.

#![cfg(feature = "s3")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

mod net_support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::s3::{S3Config, S3Store, mtime};
use ferry_store::layer::{self, LayerConfig, RetryPolicy};
use ferry_store::testing::conformance;
use ferry_store::{
    Ability, Body, ByteRange, ErrorKind, Reason, RelPath, Store, StoreExt, Timestamp, WriteOptions,
    remove_tree,
};
use futures_util::{StreamExt, stream};
use net_support::{Fault, FaultProxy, host_port, setting, unique};
use sha2::{Digest, Sha256};

const NEEDS: &str = "needs the S3 test server: make stores-up, then make test-stores";

fn base_config() -> S3Config {
    S3Config::new(
        setting("FERRY_TEST_S3_BUCKET"),
        setting("FERRY_TEST_S3_ACCESS_KEY"),
        setting("FERRY_TEST_S3_SECRET_KEY"),
    )
    .with_endpoint(setting("FERRY_TEST_S3_ENDPOINT"))
    .with_region(setting("FERRY_TEST_S3_REGION"))
}

/// A store rooted in a prefix of its own, so tests do not see each other.
fn store_in(prefix: &str) -> S3Store {
    S3Store::new(base_config().with_prefix(prefix)).unwrap()
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

async fn cleanup(store: &S3Store) {
    let _ = remove_tree(store, &RelPath::root()).await;
}

fn report(name: &str, report: &conformance::Report) {
    eprintln!("--- conformance: {name}\n{report}");
}

/// The order ARCHITECTURE §6.3 gives: construct, probe, declare what the
/// probe found, and only then hold the store to its declaration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn conformance_as_probed() {
    let _ = NEEDS;
    let store = store_in(&unique("conf-probed"));
    assert!(
        !store.abilities().has(Ability::WriteIfAbsent)
            && !store.abilities().has(Ability::WriteIfVersion),
        "conditional writes are off until a probe has seen them"
    );
    let probed = store.probe().await.unwrap();
    eprintln!("--- probe of rclone serve s3");
    for check in &probed.checks {
        eprintln!(
            "  {:<24} declared {:<5} {:?}: {}",
            check.ability.code(),
            check.declared,
            check.outcome,
            check.note
        );
    }
    for note in &probed.notes {
        eprintln!("  note: {note}");
    }
    // What this server is known to do (SPEC §27, 2026-12-22). A change here
    // is news about rclone, not necessarily a bug in Ferry.
    assert!(probed.abilities.has(Ability::Write));
    assert!(
        probed.abilities.has(Ability::WriteIfAbsent),
        "rclone honours If-None-Match: *"
    );
    assert!(
        probed.abilities.has(Ability::WriteIfVersion),
        "rclone honours If-Match"
    );
    assert!(probed.abilities.has(Ability::CaseSensitive));
    assert!(!probed.abilities.has(Ability::EmptyFolders));
    assert!(!probed.abilities.has(Ability::SetModified));

    let store = store.with_probed(&probed);
    // A probe of the store as now declared finds nothing new.
    let again = store.probe().await.unwrap();
    let surprises: Vec<_> = again.surprises().collect();
    assert!(surprises.is_empty(), "{surprises:?}");

    let result = conformance::run(&store).await;
    report(
        "S3 as probed, nothing between the suite and the backend",
        &result,
    );
    // rclone's server answers 500 InternalError when two uploads create the
    // same folder at the same moment (its log: "Dir.Rename error: file does
    // not exist"). That is the server failing; the backend reports it as
    // the retryable Unreachable it is, and the retry layer exists for it.
    // So a check that failed on exactly that answer is tolerated here, said
    // out loud, and the whole suite is then run again with only the retry
    // layer in between, where everything must pass.
    let server_faults = result
        .failures()
        .filter(|failure| {
            matches!(&failure.outcome, conformance::Outcome::Failed(why)
                if why.contains("unreachable") && why.contains("(InternalError)"))
        })
        .count();
    assert_eq!(
        result.failures().count(),
        server_faults,
        "the store does not conform:\n{result}"
    );
    if server_faults > 0 {
        eprintln!(
            "NOTE: the test server answered 500 InternalError in {server_faults} check(s) that \
             write side by side into a new folder; they are repeated below behind the retry layer."
        );
    }
    let retried = layer::Retry::new(Arc::new(store.clone()), RetryPolicy::default());
    let result = conformance::run(&retried).await;
    report("S3 as probed, behind the retry layer only", &result);
    result.assert_passed();
    cleanup(&store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn conformance_through_the_four_layers() {
    let backend = store_in(&unique("conf-layers"));
    let probed = backend.probe().await.unwrap();
    let backend = backend.with_probed(&probed);
    let stacked = layer::stack(Arc::new(backend.clone()), &LayerConfig::default());
    let result = conformance::run(&*stacked).await;
    report("S3 through names, limit, retry and timeout", &result);
    result.assert_passed();
    cleanup(&backend).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn the_whole_bucket_can_be_a_location() {
    // No prefix: the location root is the bucket itself.
    let store = S3Store::new(base_config()).unwrap();
    let root = store.stat(&RelPath::root()).await.unwrap();
    assert!(root.is_folder());
    let dir = p(&unique("bucket-root"));
    let file = dir.join("a.txt").unwrap();
    store
        .write_bytes(&file, Bytes::from_static(b"at the top"))
        .await
        .unwrap();
    let listed = store.list_all(&RelPath::root()).await.unwrap();
    assert!(listed.iter().any(|e| e.path == dir && e.is_folder()));
    assert_eq!(store.read_all(&file).await.unwrap(), "at the top");
    remove_tree(&store, &dir).await.unwrap();
    assert!(!store.exists(&dir).await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn a_large_file_goes_up_in_parts_and_comes_back_whole() {
    // 5 MiB parts (the service's floor) and 17 MiB + 3 bytes: four parts,
    // the last one short.
    let config = base_config()
        .with_prefix(unique("multipart"))
        .with_part_size(5 * 1024 * 1024);
    let store = S3Store::new(config).unwrap();
    let total: usize = 17 * 1024 * 1024 + 3;
    let byte = |i: usize| ((i * 31 + i / 4099) % 251) as u8;
    let whole: Vec<u8> = (0..total).map(byte).collect();
    let digest = Sha256::digest(&whole);
    // Uneven chunks that do not line up with part boundaries.
    let chunks: Vec<Bytes> = whole.chunks(777_777).map(Bytes::copy_from_slice).collect();
    let path = p("big/file.bin");
    let entry = store
        .write(
            &path,
            Body::from_stream(stream::iter(chunks.into_iter().map(Ok))),
            WriteOptions::new().expect_size(total as u64),
        )
        .await
        .unwrap();
    assert_eq!(entry.size, Some(total as u64));
    assert!(entry.version.is_some(), "a multipart object has an ETag");
    assert_eq!(entry.hash, None, "an ETag is never offered as a hash");

    let mut hasher = Sha256::new();
    let mut read = store.read(&path, None).await.unwrap();
    let mut seen = 0_usize;
    while let Some(chunk) = read.next().await {
        let chunk = chunk.unwrap();
        seen += chunk.len();
        hasher.update(&chunk);
    }
    assert_eq!(seen, total);
    assert_eq!(hasher.finalize(), digest, "the bytes read back");

    // A range across a part boundary.
    let at = 5 * 1024 * 1024 - 10;
    let slice = store
        .read_range(&path, ByteRange::new(at as u64, 20))
        .await
        .unwrap();
    assert_eq!(slice.as_ref(), &whole[at..at + 20]);

    // A multipart upload that comes up short is aborted, not completed.
    let short = p("big/short.bin");
    let error = store
        .write(
            &short,
            Body::from_stream(stream::iter(megabytes(&whole).into_iter().take(12).map(Ok))),
            WriteOptions::new().expect_size(total as u64),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Corrupt);
    assert_eq!(error.reason(), Some(Reason::SizeMismatch));
    assert!(!store.exists(&short).await.unwrap());

    // A conditional multipart upload: the condition is checked when the
    // upload is completed.
    let conditional = store.with_conditional_writes(true);
    let error = conditional
        .write(
            &path,
            Body::from_stream(stream::iter(megabytes(&whole).into_iter().map(Ok))),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::AlreadyExists), "{error}");

    // Server-side copy and rename of a multipart object.
    let copy = store.copy(&path, &p("big/copy.bin")).await.unwrap();
    assert_eq!(copy.size, Some(total as u64));
    let moved = store
        .rename(&p("big/copy.bin"), &p("moved/copy.bin"))
        .await
        .unwrap();
    assert_eq!(moved.size, Some(total as u64));
    assert!(!store.exists(&p("big/copy.bin")).await.unwrap());
    cleanup(&store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn a_listing_pages_and_a_walk_is_flat() {
    let store = store_in(&unique("paging"));
    // More keys than one page of rclone's server (1000) would be slow to
    // make; the paging itself is unit-tested against canned pages. Here:
    // that a walk over many folders yields each folder once, before its
    // files, from one flat listing.
    // One at a time: rclone's server fails uploads that create the same
    // folder at the same moment (see `conformance_as_probed`).
    for i in 0..60 {
        let path = p(&format!("d{}/s{}/f{i:02}.txt", i % 3, i % 4));
        store
            .write_bytes(&path, Bytes::from(format!("{i}")))
            .await
            .unwrap();
    }
    let walked = store.walk_all(&RelPath::root()).await.unwrap();
    let folders: Vec<&RelPath> = walked
        .iter()
        .filter(|e| e.is_folder())
        .map(|e| &e.path)
        .collect();
    let files = walked.iter().filter(|e| e.is_file()).count();
    assert_eq!(files, 60);
    assert_eq!(
        folders.len(),
        3 + 12,
        "three folders and twelve below them: {folders:?}"
    );
    for (i, entry) in walked.iter().enumerate() {
        if let Some(parent) = entry.path.parent().filter(|parent| !parent.is_root()) {
            let at = walked.iter().position(|e| e.path == parent).unwrap();
            assert!(at < i, "{:?} before its folder", entry.path);
        }
    }
    // A listing shows one level, with sizes, times and tags.
    let listed = store.list_all(&p("d0/s0")).await.unwrap();
    assert_eq!(listed.len(), 5);
    for entry in &listed {
        assert!(entry.is_file() && entry.modified.is_some() && entry.version.is_some());
        assert_eq!(
            entry.modified.unwrap().as_millis() % 1_000,
            0,
            "whole seconds"
        );
        let tag = entry.version.as_ref().unwrap().as_str();
        assert!(
            !tag.starts_with('"'),
            "the ETag's quotes are not part of the tag"
        );
    }
    cleanup(&store).await;
}

/// The bytes as owned chunks of one mebibyte.
fn megabytes(bytes: &[u8]) -> Vec<Bytes> {
    bytes.chunks(1 << 20).map(Bytes::copy_from_slice).collect()
}

/// Runs rclone itself, as an S3 *client*, inside the test container. `None`
/// when docker or the container is not there.
fn rclone(args: &[&str]) -> Option<String> {
    let remote_flags = [
        "--s3-provider=Other",
        "--s3-endpoint=http://127.0.0.1:9000",
        "--s3-access-key-id=ferry",
        "--s3-secret-access-key=ferry-test-secret",
        "--s3-region=us-east-1",
    ];
    let output = std::process::Command::new("docker")
        .args(["exec", "ferry-stores-s3-1", "rclone"])
        .args(remote_flags)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        eprintln!(
            "rclone {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// V-04 (ROADMAP §3): Ferry and rclone agree on where the modified time
/// lives in an object's metadata, in both directions.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn the_recorded_time_is_the_one_rclone_reads_and_writes() {
    let prefix = unique("mtime");
    let store = store_in(&prefix);
    let bucket = setting("FERRY_TEST_S3_BUCKET");

    // --- Ferry writes, Ferry reads -----------------------------------------
    // 2020-02-02T02:02:02.468Z.
    let source_time = Timestamp::from_millis(1_580_608_922_468);
    let path = p("from-ferry.txt");
    store
        .write_with_source_time(
            &path,
            Body::from("ferry"),
            WriteOptions::new(),
            Some(source_time),
        )
        .await
        .unwrap();
    assert_eq!(
        store.recorded_modified(&path).await.unwrap(),
        Some(source_time)
    );
    // Written without a source time, nothing is recorded.
    let plain = p("plain.txt");
    store
        .write_bytes(&plain, Bytes::from_static(b"x"))
        .await
        .unwrap();

    // --- Ferry writes, rclone reads ---------------------------------------------
    // `lsjson` without --use-server-modtime reads X-Amz-Meta-Mtime.
    let remote = format!(":s3:{bucket}/{prefix}");
    match rclone(&["lsjson", &format!("{remote}/from-ferry.txt")]) {
        Some(json) => {
            eprintln!("rclone lsjson of an object Ferry wrote: {}", json.trim());
            assert!(
                json.contains("\"ModTime\":\"2020-02-02T02:02:02.468"),
                "rclone read a different time: {json}"
            );
        }
        None => eprintln!(
            "SKIPPED: rclone reading Ferry's object. This step runs `docker exec \
             ferry-stores-s3-1 rclone`, and docker or that container is not available."
        ),
    }

    // --- rclone writes, Ferry reads ----------------------------------------------
    // rclone uploads a local file whose time is 2011-11-11T11:11:11Z and
    // records that time in the object's metadata.
    let made = std::process::Command::new("docker")
        .args([
            "exec",
            "ferry-stores-s3-1",
            "sh",
            "-c",
            "echo from-rclone > /tmp/ferry-mtime.txt && touch -d '2011-11-11 11:11:11' /tmp/ferry-mtime.txt",
        ])
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    let copied = made
        && rclone(&[
            "copyto",
            "/tmp/ferry-mtime.txt",
            &format!("{remote}/from-rclone.txt"),
        ])
        .is_some();
    if copied {
        let from_rclone = p("from-rclone.txt");
        let recorded = store.recorded_modified(&from_rclone).await.unwrap();
        eprintln!("the time rclone recorded, as Ferry reads it: {recorded:?}");
        assert_eq!(recorded, Some(Timestamp::from_secs(1_321_009_871)));
        assert_eq!(store.read_all(&from_rclone).await.unwrap(), "from-rclone\n");
    } else {
        eprintln!(
            "SKIPPED: Ferry reading rclone's object. This step runs `docker exec \
             ferry-stores-s3-1 rclone copyto`, and docker or that container is not available."
        );
    }

    // The format itself, against rclone's documentation.
    assert_eq!(mtime::MTIME_KEY, "mtime");
    assert_eq!(mtime::format(source_time), "1580608922.468");
    cleanup(&store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn a_presigned_address_works_without_the_secret() {
    let store = store_in(&unique("presign"));
    let path = p("shared/with space & more.txt");
    store
        .write_bytes(&path, Bytes::from_static(b"signed"))
        .await
        .unwrap();
    // A plain client that has never seen the credentials.
    let client = reqwest::Client::new();

    let get = store
        .presign_get(&path, Duration::from_secs(300))
        .await
        .unwrap();
    assert_eq!(get.method, "GET");
    assert!(!get.url.contains(&setting("FERRY_TEST_S3_SECRET_KEY")));
    assert!(
        !format!("{get:?}").contains("X-Amz-Signature"),
        "Debug hides the signature"
    );
    let body = client.get(&get.url).send().await.unwrap();
    assert_eq!(body.status(), 200);
    assert_eq!(body.text().await.unwrap(), "signed");

    // A changed signature is refused.
    let tampered = get.url.replace("X-Amz-Signature=", "X-Amz-Signature=0");
    assert_eq!(client.get(&tampered).send().await.unwrap().status(), 403);

    // Upload, with the source file's time carried in the signed headers.
    let up = p("uploaded/by-the-system.bin");
    let when = Timestamp::from_millis(1_321_009_871_500);
    let put = store
        .presign_put(&up, Duration::from_secs(300), Some(9), Some(when))
        .await
        .unwrap();
    assert_eq!(put.method, "PUT");
    let mut request = client.put(&put.url).body("nine byte");
    for (name, value) in &put.headers {
        request = request.header(name, value);
    }
    let sent = request.send().await.unwrap();
    assert!(sent.status().is_success(), "{}", sent.status());
    let entry = store.stat(&up).await.unwrap();
    assert_eq!(entry.size, Some(9));
    assert_eq!(store.recorded_modified(&up).await.unwrap(), Some(when));

    // What cannot be signed.
    let week_and_a_bit = Duration::from_secs(8 * 24 * 3600);
    assert_eq!(
        store
            .presign_get(&path, week_and_a_bit)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    let six_gib = 6 * 1024 * 1024 * 1024;
    assert_eq!(
        store
            .presign_put(&up, Duration::from_secs(60), Some(six_gib), None)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::Unsupported
    );
    cleanup(&store).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn wrong_credentials_are_auth_and_a_dead_host_is_unreachable() {
    let good = store_in(&unique("errors"));
    let path = p("exists.txt");
    good.write_bytes(&path, Bytes::from_static(b"x"))
        .await
        .unwrap();

    // A wrong secret: every kind of call says Auth, including the ones
    // whose reply (to a HEAD) has no body to say why.
    let mut wrong_secret = base_config().with_prefix(good_prefix(&good));
    wrong_secret.secret_key = "not-the-secret".to_owned();
    let wrong_secret = S3Store::new(wrong_secret).unwrap();
    let cases = [
        (
            "stat",
            wrong_secret.stat(&path).await.map(|_| ()).unwrap_err(),
        ),
        (
            "stat root",
            wrong_secret
                .stat(&RelPath::root())
                .await
                .map(|_| ())
                .unwrap_err(),
        ),
        (
            "list",
            wrong_secret
                .list(&RelPath::root())
                .await
                .map(|_| ())
                .unwrap_err(),
        ),
        (
            "read",
            wrong_secret
                .read(&path, None)
                .await
                .map(|_| ())
                .unwrap_err(),
        ),
        (
            "write",
            wrong_secret
                .write_bytes(&p("new.txt"), Bytes::from_static(b"y"))
                .await
                .map(|_| ())
                .unwrap_err(),
        ),
        ("delete", wrong_secret.delete(&path).await.unwrap_err()),
        ("probe", wrong_secret.probe().await.map(|_| ()).unwrap_err()),
    ];
    for (what, error) in cases {
        assert_eq!(
            error.kind(),
            ErrorKind::Auth,
            "{what} with a wrong secret: {error}"
        );
        assert!(!error.is_retryable(), "{what}: Auth is not retried");
        assert!(
            !error.to_string().contains("not-the-secret"),
            "the secret is in an error message"
        );
    }

    // An access key the server has never heard of.
    let mut wrong_key = base_config();
    wrong_key.access_key = "nobody".to_owned();
    let wrong_key = S3Store::new(wrong_key).unwrap();
    let error = wrong_key.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Auth, "{error}");

    // A bucket that is not there is a refusal, never "every file is gone".
    let mut no_bucket = base_config();
    no_bucket.bucket = "ferry-no-such-bucket".to_owned();
    let no_bucket = S3Store::new(no_bucket).unwrap();
    for error in [
        no_bucket
            .stat(&RelPath::root())
            .await
            .map(|_| ())
            .unwrap_err(),
        no_bucket
            .list(&RelPath::root())
            .await
            .map(|_| ())
            .unwrap_err(),
    ] {
        assert_ne!(error.kind(), ErrorKind::NotFound, "{error}");
        assert_ne!(error.kind(), ErrorKind::Unreachable, "{error}");
        eprintln!("a missing bucket: {error}");
    }

    // Nothing listening: Unreachable, which is retried and shown as waiting.
    let dead = S3Store::new(base_config().with_endpoint("http://127.0.0.1:1")).unwrap();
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
        assert!(error.is_retryable());
        assert!(error.kind().is_waiting());
    }

    // A name that does not resolve.
    let nowhere =
        S3Store::new(base_config().with_endpoint("http://ferry-no-such-host.invalid:9000"))
            .unwrap();
    let error = nowhere.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");

    // And the plain misses.
    let error = good.stat(&p("missing.txt")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(error.path(), Some(&p("missing.txt")));
    cleanup(&good).await;
}

/// The prefix a test store was made with, read back from its debug label.
fn good_prefix(store: &S3Store) -> String {
    let label = format!("{store:?}");
    let bucket = setting("FERRY_TEST_S3_BUCKET");
    let after = label.split(&format!("s3://{bucket}/")).nth(1).unwrap();
    after.split(' ').next().unwrap().to_owned()
}

/// The four layers on a real backend, with the network broken on purpose
/// (ARCHITECTURE §6.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the S3 test server: make stores-up, then make test-stores"]
async fn retries_and_timeouts_behave_when_the_network_fails() {
    let upstream = host_port(&setting("FERRY_TEST_S3_ENDPOINT"));
    let prefix = unique("faults");
    let direct = store_in(&prefix);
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
    let through = |proxy: &FaultProxy, config: &LayerConfig| {
        // A new store each time: a new client, so no connection made
        // before the fault is reused after it.
        let backend = S3Store::new(
            base_config()
                .with_endpoint(proxy.url())
                .with_prefix(&prefix),
        )
        .unwrap();
        layer::stack(Arc::new(backend), config)
    };

    // --- two resets, then the network comes back: the caller never knows ----
    let proxy = FaultProxy::start(&upstream).await;
    let config = LayerConfig::default().with_retry(fast.clone());
    let store = through(&proxy, &config);
    proxy.next(Fault::Reset, 2);
    let entry = store.stat(&path).await.unwrap();
    assert_eq!(entry.size, Some(10));
    assert!(
        proxy.connections() >= 3,
        "two failed connections and a good one"
    );

    // The same for a read and for a write whose body can be sent again.
    proxy.next(Fault::Reset, 2);
    assert_eq!(store.read_all(&path).await.unwrap(), "still here");
    proxy.next(Fault::Reset, 2);
    let rewritten = store
        .write_bytes(&p("retried.txt"), Bytes::from_static(b"sent again"))
        .await
        .unwrap();
    assert_eq!(rewritten.size, Some(10));

    // --- the network stays down: Unreachable, after every attempt was made ----
    proxy.always(Fault::Reset);
    let store = through(&proxy, &config);
    let before = proxy.connections();
    let started = Instant::now();
    let error = store.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(
        proxy.connections() - before >= 4,
        "four attempts were made: {}",
        proxy.connections() - before
    );
    assert!(
        started.elapsed() >= Duration::from_millis(20 + 40 + 80),
        "the backoff was waited out"
    );

    // --- a write whose body cannot be sent again is not repeated ---------------
    let one_shot = Body::from_stream(stream::iter([Ok(Bytes::from_static(b"only once"))]));
    let error = store
        .write(&p("one-shot.txt"), one_shot, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");

    // --- a server that goes quiet: the timeout turns silence into Unreachable ----
    proxy.always(Fault::Stall);
    let quick = LayerConfig::default()
        .with_retry(RetryPolicy::none())
        .with_timeout(Duration::from_millis(300));
    let store = through(&proxy, &quick);
    let started = Instant::now();
    let error = store.stat(&path).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the stall was cut short"
    );

    // Quiet twice, then well: timeout and retry together.
    let patient = LayerConfig::default()
        .with_retry(fast)
        .with_timeout(Duration::from_millis(300));
    let store = through(&proxy, &patient);
    proxy.next(Fault::Stall, 2);
    assert_eq!(store.read_all(&path).await.unwrap(), "still here");

    // Nothing was damaged along the way.
    proxy.always(Fault::None);
    assert_eq!(direct.read_all(&path).await.unwrap(), "still here");
    assert!(!direct.exists(&p("one-shot.txt")).await.unwrap());
    cleanup(&direct).await;
}
