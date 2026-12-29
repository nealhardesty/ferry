//! SPEC §6.14 and §6.15 against a real SMB server: a folder on a share is
//! skipped by a `.syncignore` in it, from either side, and nothing is
//! deleted by skipping, by a deletion around it, or by resuming.
//!
//! Needs a server, named as for `make test-smb` (`FERRY_TEST_SMB_HOST`,
//! `_SHARE`, `_USER`, `_PASSWORD`, `_PORT`). Without one the test says it
//! was skipped and proves nothing. Run it against the containers with:
//!
//! ```sh
//! eval "$(scripts/stores/env.sh)" && cargo test --manifest-path core/Cargo.toml \
//!     -p ferry-engine --test skips_smb -- --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use ferry_db::{Db, Location, LocationId, LocationSpec, RunResult, Side, SyncMode, SyncSpec};
use ferry_engine::filter::skip_text;
use ferry_engine::{Engine, EngineConfig, RunOptions, RunReport, Stores};
use ferry_store::backend::device::DeviceStore;
use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbServer};
use ferry_store::{EntryKind, RelPath, Store, StoreExt as _};

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

struct Real(HashMap<LocationId, Arc<dyn Store>>);

#[async_trait]
impl Stores for Real {
    async fn open(&self, location: &Location) -> ferry_store::Result<Arc<dyn Store>> {
        self.0
            .get(&location.id)
            .cloned()
            .ok_or_else(|| ferry_store::Error::not_found("no such location"))
    }
}

async fn text(store: &dyn Store, path: &str) -> Option<String> {
    let bytes = store.read_all(&p(path)).await.ok()?;
    Some(String::from_utf8(bytes.to_vec()).unwrap())
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// Deletes a folder and all in it.
async fn clear(store: &dyn Store, dir: &str) {
    let mut entries = store.walk_all(&p(dir)).await.unwrap();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.path.depth()));
    for entry in entries {
        store.delete(&entry.path).await.unwrap();
    }
    store.delete(&p(dir)).await.unwrap();
}

fn done(report: &RunReport) {
    assert_eq!(report.run.result, Some(RunResult::Done), "{report:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn spec_6_15_a_folder_on_a_share_is_skipped_from_either_side() {
    let (Some(host), Some(share)) = (
        optional("FERRY_TEST_SMB_HOST"),
        optional("FERRY_TEST_SMB_SHARE"),
    ) else {
        eprintln!(
            "\n*** SKIPPED: FERRY_TEST_SMB_HOST and _SHARE are not set, so this test proved \
             nothing. Run `make stores-up`, then see the top of this file. ***\n"
        );
        return;
    };
    let credentials = match optional("FERRY_TEST_SMB_USER") {
        Some(user) => SmbCredentials::account_in(
            optional("FERRY_TEST_SMB_DOMAIN").unwrap_or_default(),
            user,
            optional("FERRY_TEST_SMB_PASSWORD").unwrap_or_default(),
        ),
        None => SmbCredentials::Guest,
    };
    let port = optional("FERRY_TEST_SMB_PORT").map_or(445, |port| port.parse().unwrap());
    let server = SmbServer::connect(
        SmbConfig::server(host)
            .with_port(port)
            .with_credentials(credentials),
    )
    .await
    .unwrap();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = format!("skips-test-{unique:x}");
    let top = server.share_store(&share, RelPath::root());
    top.create_dir(&p(&scratch)).await.unwrap();
    // The share is the hub, as a NAS is; this device is the target.
    let hub: Arc<dyn Store> = Arc::new(server.share_store(&share, p(&scratch)));
    let device = tempfile::tempdir().unwrap();
    let target: Arc<dyn Store> = Arc::new(DeviceStore::new(device.path()));
    write(device.path(), "Films/a.mkv", "film a");
    write(device.path(), "Films/Old/b.mkv", "film b");
    write(device.path(), "Notes/n.txt", "note");

    let db = Db::open_in_memory().unwrap();
    let hub_location = db
        .create_location(&LocationSpec::device("Share", "/share"), 1)
        .unwrap();
    let target_location = db
        .create_location(
            &LocationSpec::device("Device", device.path().to_string_lossy()),
            1,
        )
        .unwrap();
    let stores = Arc::new(Real(HashMap::from([
        (hub_location.id, hub.clone()),
        (target_location.id, target.clone()),
    ])));
    let engine = Engine::new(db.clone(), stores, EngineConfig::default());
    let mut spec = SyncSpec::new("Test", hub_location.id, SyncMode::TwoWay);
    spec.conditions = Some(serde_json::json!({ "wifi_only": false }));
    let created = engine.create_sync(&spec, &[target_location.id]).unwrap();
    let (sync, pair) = (created.sync.id, created.pairs[0].id);
    let run = || engine.run(sync, RunOptions::manual().approve_everything());
    done(&run().await.unwrap());
    assert_eq!(text(&*hub, "Films/Old/b.mkv").await.unwrap(), "film b");

    // Skipped on the share: one file there, and it stays there.
    engine.skip_folder(sync, None, "Films").await.unwrap();
    assert_eq!(
        text(&*hub, "Films/.syncignore").await.unwrap(),
        skip_text(None)
    );
    write(device.path(), "Films/new.mkv", "new here");
    std::fs::remove_file(device.path().join("Films/a.mkv")).unwrap();
    done(&run().await.unwrap());
    assert_eq!(text(&*hub, "Films/new.mkv").await, None);
    assert_eq!(text(&*hub, "Films/a.mkv").await.unwrap(), "film a");
    assert!(!device.path().join("Films/.syncignore").exists());

    // The whole folder goes from the share: the device keeps its own.
    clear(&*hub, "Films").await;
    done(&run().await.unwrap());
    assert!(device.path().join("Films/Old/b.mkv").exists());
    assert_eq!(hub.try_stat(&p("Films")).await.unwrap(), None);
    let known = engine.skipped_folders(sync).unwrap();
    assert_eq!(known.len(), 1);
    assert!(known[0].gone && known[0].side == Side::Hub);

    // Synced again: it goes back to the share, and nothing is deleted.
    engine.unskip_folder(sync, None, "Films").await.unwrap();
    done(&run().await.unwrap());
    assert_eq!(text(&*hub, "Films/new.mkv").await.unwrap(), "new here");
    assert_eq!(text(&*hub, "Films/Old/b.mkv").await.unwrap(), "film b");

    // Skipped on the device, for the device; then the file is deleted by
    // hand, as any program may.
    engine
        .skip_folder(sync, Some(pair), "Films/Old")
        .await
        .unwrap();
    hub.write_bytes(&p("Films/Old/c.mkv"), Bytes::from_static(b"film c"))
        .await
        .unwrap();
    done(&run().await.unwrap());
    assert!(!device.path().join("Films/Old/c.mkv").exists());
    std::fs::remove_file(device.path().join("Films/Old/.syncignore")).unwrap();
    done(&run().await.unwrap());
    assert_eq!(
        std::fs::read(device.path().join("Films/Old/c.mkv")).unwrap(),
        b"film c"
    );

    // Put there by another program on the server, and unreadable.
    hub.write_bytes(
        &p("Notes/.syncignore"),
        Bytes::from_static(b"\xFF\xFE*\0\n\0"),
    )
    .await
    .unwrap();
    write(device.path(), "Notes/n.txt", "note, changed");
    let held = run().await.unwrap();
    assert_eq!(held.run.result, Some(RunResult::DoneWithIssues), "{held:?}");
    assert_eq!(text(&*hub, "Notes/n.txt").await.unwrap(), "note");
    hub.delete(&p("Notes/.syncignore")).await.unwrap();
    done(&run().await.unwrap());
    assert_eq!(text(&*hub, "Notes/n.txt").await.unwrap(), "note, changed");

    let left = hub.walk_all(&RelPath::root()).await.unwrap();
    assert!(
        left.iter()
            .filter(|entry| entry.kind == EntryKind::File)
            .all(|entry| !entry.name().contains(".~")),
        "{left:?}"
    );
    clear(&top, &scratch).await;
}
