//! The backend against Google itself: `make test-drive`, by hand.
//!
//! Ignored by default. It needs a Google account kept for testing, a
//! Desktop-type OAuth client and a refresh token from `make drive-login`
//! (docs/guides/google-client-id.md). It works only inside one folder it
//! creates at the top of that account's My Drive, named
//! `ferry-test-drive-<time>`, and moves that folder to Drive's trash when
//! it is done. It never looks at, lists or changes anything else.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use ferry_store::backend::drive::oauth::{MemoryTokenStore, OAuthConfig};
use ferry_store::backend::drive::{DriveConfig, DriveConnection, DriveStore};
use ferry_store::testing::conformance;
use ferry_store::{Body, ByteRange, Change, Store, StoreExt, Timestamp, WriteOptions, layer};

use crate::{p, pattern};

const CLIENT_ID: &str = "FERRY_TEST_GOOGLE_DESKTOP_CLIENT_ID";
const CLIENT_SECRET: &str = "FERRY_TEST_GOOGLE_DESKTOP_CLIENT_SECRET";
const REFRESH_TOKEN: &str = "FERRY_TEST_GOOGLE_REFRESH_TOKEN";

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
}

fn account() -> DriveStore {
    let (Some(client_id), Some(refresh)) = (env(CLIENT_ID), env(REFRESH_TOKEN)) else {
        panic!(
            "the live Drive tests need {CLIENT_ID} and {REFRESH_TOKEN}; run them with \
             `make test-drive`, which finds both or says which is missing"
        );
    };
    let mut oauth = OAuthConfig::new(client_id.trim());
    if let Some(secret) = env(CLIENT_SECRET) {
        oauth = oauth.with_client_secret(secret.trim());
    }
    let tokens = Arc::new(MemoryTokenStore::with_token(refresh.trim()));
    let connection = DriveConnection::builder(oauth, tokens).build().unwrap();
    DriveStore::new(connection, DriveConfig::default())
}

fn note(line: &str) {
    eprintln!("test-drive: {line}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "talks to Google; run with `make test-drive`"]
async fn the_backend_against_google() {
    let account = account();
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let scratch_name = format!("ferry-test-drive-{seconds}");
    let scratch_path = p(&scratch_name);
    note(&format!(
        "working only inside the folder \"{scratch_name}\" in My Drive"
    ));
    let scratch = account.subfolder(&scratch_path).await.unwrap();

    let outcome = tokio::spawn({
        let scratch = scratch.clone();
        async move { exercise(&scratch).await }
    })
    .await;

    // Whatever happened, the scratch folder goes to the trash, and only it.
    match account.trash(&scratch_path).await {
        Ok(()) => note(&format!("moved \"{scratch_name}\" to Drive's trash")),
        Err(error) => note(&format!(
            "COULD NOT TRASH \"{scratch_name}\": {error}. Remove it by hand."
        )),
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

async fn exercise(scratch: &DriveStore) {
    // 1. The conformance suite, as the engine would use the store.
    let stacked = layer::stack(Arc::new(scratch.clone()), &layer::LayerConfig::drive());
    let report = conformance::run(&*stacked).await;
    note(&format!("conformance: {report}"));
    report.assert_passed();

    // 2. A file large enough for several pieces, of unknown length, with a
    //    time; then ranges of it.
    let size = 20 * 1024 * 1024 + 12_345;
    let data = pattern(size);
    let when = Timestamp::from_millis(1_700_000_000_123);
    let chunks: Vec<Bytes> = data.chunks(1 << 20).map(Bytes::copy_from_slice).collect();
    let started = std::time::Instant::now();
    let entry = scratch
        .write(
            &p("large/twenty.bin"),
            Body::from_stream(ferry_store::bytes_stream(chunks)),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();
    note(&format!(
        "resumable upload of {size} bytes took {:?}",
        started.elapsed()
    ));
    assert_eq!(entry.size, Some(size as u64));
    assert_eq!(entry.modified, Some(when), "Drive keeps milliseconds");
    assert!(entry.hash.is_some(), "Drive supplies an MD5");
    assert!(entry.version.is_some(), "Drive supplies a revision");
    let middle = scratch
        .read_range(&p("large/twenty.bin"), ByteRange::new(9_999_999, 4_096))
        .await
        .unwrap();
    assert_eq!(middle, &data[9_999_999..9_999_999 + 4_096]);
    let tail = scratch
        .read_range(
            &p("large/twenty.bin"),
            ByteRange::from_offset(size as u64 - 10),
        )
        .await
        .unwrap();
    assert_eq!(tail, &data[size - 10..]);

    // 3. A session opened for the system to finish (ARCHITECTURE §9.4):
    //    the address accepts a plain PUT with no token.
    let small = pattern(300_000);
    let session = scratch
        .open_upload(&p("bg/handed-over.bin"), 300_000, None)
        .await
        .unwrap();
    let put = reqwest::Client::new()
        .put(session.address())
        .header("Content-Range", "bytes 0-299999/300000")
        .body(small.clone())
        .send()
        .await
        .unwrap();
    note(&format!(
        "a PUT to a session address with no token: {}",
        put.status()
    ));
    assert!(put.status().is_success());
    assert_eq!(
        scratch.read_all(&p("bg/handed-over.bin")).await.unwrap(),
        small
    );

    // 4. Server-side copy, move with rename, and what the IDs do.
    let copy = scratch
        .copy(&p("bg/handed-over.bin"), &p("bg/copy.bin"))
        .await
        .unwrap();
    let moved = scratch
        .rename(&p("bg/copy.bin"), &p("moved/renamed.bin"))
        .await
        .unwrap();
    assert_eq!(copy.store_id, moved.store_id, "a move keeps the file ID");
    assert_eq!(copy.version, moved.version, "a move keeps the revision");

    // 5. The change feed sees what was just done. Drive's feed can lag, so
    //    this waits a little before deciding.
    let mut cursor = scratch.changes(None).await.unwrap().cursor;
    scratch
        .write_bytes(&p("feed/new.txt"), Bytes::from_static(b"new"))
        .await
        .unwrap();
    scratch.delete(&p("moved/renamed.bin")).await.unwrap();
    let mut seen = Vec::new();
    for attempt in 0..10 {
        let page = scratch.changes(Some(&cursor)).await.unwrap();
        assert!(!page.reset);
        seen.extend(page.changes);
        cursor = page.cursor;
        let added = seen
            .iter()
            .any(|c| matches!(c, Change::Upserted(e) if e.path == p("feed/new.txt")));
        let removed = seen
            .iter()
            .any(|c| matches!(c, Change::Removed { path, .. } if path == &p("moved/renamed.bin")));
        if added && removed {
            note(&format!(
                "the change feed reported both changes after {attempt} waits"
            ));
            break;
        }
        assert!(
            attempt < 9,
            "the change feed never reported the changes: {seen:?}"
        );
        tokio::time::sleep(Duration::from_secs(2)).await;
    }

    // 6. Space, and who this is, without printing who.
    let usage = scratch.usage().await.unwrap();
    assert!(usage.used.is_some());
    note(&format!(
        "usage reported; a limit is {}",
        if usage.total.is_some() {
            "set"
        } else {
            "not set"
        }
    ));
}

/// SPEC §6.23, against Google: a store that has listed nothing (the app
/// was started since the last sync) still hears of a file deleted in the
/// meantime, in a way that whoever keeps a listing can use: by its path
/// when Drive still says where the item is, by its ID alone when not.
/// And a file changed in the meantime is reported as it now is.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "talks to Google; run with `make test-drive`"]
async fn a_store_that_listed_nothing_hears_what_changed() {
    let account = account();
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let scratch_name = format!("ferry-test-drive-feed-{seconds}");
    let scratch_path = p(&scratch_name);
    note(&format!(
        "working only inside the folder \"{scratch_name}\" in My Drive"
    ));
    let warm = account.subfolder(&scratch_path).await.unwrap();

    let outcome = tokio::spawn({
        let warm = warm.clone();
        let scratch_path = scratch_path.clone();
        async move {
            let gone = warm
                .write_bytes(&p("kept/gone.txt"), Bytes::from_static(b"gone"))
                .await
                .unwrap();
            let edited = warm
                .write_bytes(&p("kept/edited.txt"), Bytes::from_static(b"before"))
                .await
                .unwrap();
            let gone_id = gone.store_id.expect("Drive has stable IDs");
            let edited_id = edited.store_id.expect("Drive has stable IDs");

            // A second store on the same account, as after a restart:
            // nothing listed, nothing remembered.
            let cold = self::account().subfolder(&scratch_path).await.unwrap();
            let mut cursor = cold.changes(None).await.unwrap().cursor;

            warm.delete(&p("kept/gone.txt")).await.unwrap();
            warm.write_bytes(&p("kept/edited.txt"), Bytes::from_static(b"after, longer"))
                .await
                .unwrap();

            let mut seen = Vec::new();
            for attempt in 0..15 {
                let page = cold.changes(Some(&cursor)).await.unwrap();
                assert!(!page.reset);
                seen.extend(page.changes);
                cursor = page.cursor;
                let deletion = seen.iter().find_map(|change| match change {
                    Change::Removed { path, store_id }
                        if store_id.as_ref() == Some(&gone_id) || path == &p("kept/gone.txt") =>
                    {
                        Some("by its path")
                    }
                    Change::Gone { store_id } if store_id == &gone_id => Some("by its ID alone"),
                    _ => None,
                });
                let edit = seen.iter().any(|change| {
                    matches!(change, Change::Upserted(e)
                        if e.path == p("kept/edited.txt")
                            && e.store_id.as_ref() == Some(&edited_id)
                            && e.size == Some(13))
                });
                if let (Some(how), true) = (deletion, edit) {
                    note(&format!(
                        "a store that had listed nothing was told of the deletion {how}, \
                         and of the edit, after {attempt} waits"
                    ));
                    return;
                }
                assert!(
                    attempt < 14,
                    "the feed never told a cold store of both changes: {seen:?}"
                );
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    })
    .await;

    match account.trash(&scratch_path).await {
        Ok(()) => note(&format!("moved \"{scratch_name}\" to Drive's trash")),
        Err(error) => note(&format!(
            "COULD NOT TRASH \"{scratch_name}\": {error}. Remove it by hand."
        )),
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}
