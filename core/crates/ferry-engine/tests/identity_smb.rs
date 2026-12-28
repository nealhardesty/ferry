//! SPEC §6.19 against a real SMB server: a sync knows the folder on a
//! share by the stable ID the server gives it, and writes nothing there
//! to know it by.
//!
//! Needs a server, named as for `make test-smb` (`FERRY_TEST_SMB_HOST`,
//! `_SHARE`, `_USER`, `_PASSWORD`, `_PORT`). Without one the test says it
//! was skipped and proves nothing. Run it against the containers with:
//!
//! ```sh
//! eval "$(scripts/stores/env.sh)" && cargo test --manifest-path core/Cargo.toml \
//!     -p ferry-engine --test identity_smb -- --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use ferry_db::{Db, Location, LocationId, LocationSpec, RunResult, Side, SyncMode, SyncSpec};
use ferry_engine::plan::Guard;
use ferry_engine::{Engine, EngineConfig, RunOptions, Stores};
use ferry_store::backend::device::DeviceStore;
use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbServer};
use ferry_store::{RelPath, Store, StoreExt as _};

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

async fn names(store: &dyn Store) -> Vec<String> {
    let mut names: Vec<String> = store
        .walk_all(&RelPath::root())
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.path.as_str().to_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn spec_6_19_a_folder_on_a_share_is_known_by_its_id_and_nothing_is_written_to_it() {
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

    // All of the server's shares on one connection (SPEC §8.11); the side
    // is a folder inside one of them, opened as that share's own store.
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
    let scratch = format!("identity-test-{unique:x}");
    let share_top = server.share_store(&share, RelPath::root());
    share_top.create_dir(&p(&scratch)).await.unwrap();
    share_top
        .create_dir(&p(&format!("{scratch}/side")))
        .await
        .unwrap();
    let target: Arc<dyn Store> =
        Arc::new(server.share_store(&share, p(&format!("{scratch}/side"))));

    let hub_dir = tempfile::tempdir().unwrap();
    for i in 0..6 {
        std::fs::write(
            hub_dir.path().join(format!("f{i}.txt")),
            format!("file {i}"),
        )
        .unwrap();
    }
    let hub: Arc<dyn Store> = Arc::new(DeviceStore::new(hub_dir.path()));

    let db = Db::open_in_memory().unwrap();
    let hub_location = db
        .create_location(
            &LocationSpec::device("Hub", hub_dir.path().to_string_lossy()),
            1,
        )
        .unwrap();
    let target_location = db
        .create_location(&LocationSpec::device("Share", "/share"), 1)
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

    // A first run, then an ordinary one.
    let first = engine
        .run(sync, RunOptions::manual().approve_everything())
        .await
        .unwrap();
    assert_eq!(first.run.result, Some(RunResult::Done), "{first:?}");
    let again = engine.run(sync, RunOptions::manual()).await.unwrap();
    assert_eq!(again.run.result, Some(RunResult::Done), "{again:?}");
    // The share holds the six files and nothing else; so does the hub.
    let six: Vec<String> = (0..6).map(|i| format!("f{i}.txt")).collect();
    assert_eq!(names(&*target).await, six);
    assert_eq!(names(&*hub).await, six);
    let known = db.pair(pair).unwrap();
    let (hub_id, share_id) = (known.hub_marker.clone(), known.target_marker.clone());
    eprintln!("the hub is known by {hub_id:?}, the folder on the share by {share_id:?}");
    assert!(hub_id.is_some(), "a device folder on APFS has an ID");
    assert!(share_id.is_some(), "the server gave the folder no ID");

    // Another folder now answers at the side's address.
    share_top
        .rename(
            &p(&format!("{scratch}/side")),
            &p(&format!("{scratch}/moved")),
        )
        .await
        .unwrap();
    share_top
        .create_dir(&p(&format!("{scratch}/side")))
        .await
        .unwrap();
    share_top
        .write_bytes(
            &p(&format!("{scratch}/side/stranger.txt")),
            Bytes::from_static(b"not ours"),
        )
        .await
        .unwrap();
    let stopped = engine.run(sync, RunOptions::manual()).await.unwrap();
    assert_eq!(
        stopped.run.result,
        Some(RunResult::StoppedByGuard),
        "{stopped:?}"
    );
    assert!(
        stopped.pairs[0]
            .guards
            .contains(&Guard::Identity { side: Side::Target }),
        "{stopped:?}"
    );
    assert_eq!(names(&*hub).await, six);
    assert_eq!(names(&*target).await, ["stranger.txt"]);

    // The folder it was comes back, by a rename: the same ID, and the
    // sync carries on without a question.
    share_top
        .delete(&p(&format!("{scratch}/side/stranger.txt")))
        .await
        .unwrap();
    share_top
        .delete(&p(&format!("{scratch}/side")))
        .await
        .unwrap();
    share_top
        .rename(
            &p(&format!("{scratch}/moved")),
            &p(&format!("{scratch}/side")),
        )
        .await
        .unwrap();
    let back = engine.run(sync, RunOptions::manual()).await.unwrap();
    assert_eq!(back.run.result, Some(RunResult::Done), "{back:?}");
    assert_eq!(db.pair(pair).unwrap().target_marker, share_id);

    // The same folder, emptied: not another folder. The empty-side guard
    // stops the run, and the hub keeps its files.
    for name in &six {
        target.delete(&p(name)).await.unwrap();
    }
    let emptied = engine.run(sync, RunOptions::manual()).await.unwrap();
    assert_eq!(
        emptied.run.result,
        Some(RunResult::StoppedByGuard),
        "{emptied:?}"
    );
    let guards = &emptied.pairs[0].guards;
    assert!(
        guards.contains(&Guard::EmptySide { side: Side::Target })
            && !guards.contains(&Guard::Identity { side: Side::Target }),
        "{guards:?}"
    );
    assert_eq!(names(&*hub).await, six);

    share_top
        .delete(&p(&format!("{scratch}/side")))
        .await
        .unwrap();
    share_top.delete(&p(&scratch)).await.unwrap();
}
