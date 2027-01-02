//! A sync with a computer over SSH, through the engine, against real OpenSSH
//! (SPEC §8.12): first run, changes on both sides, a line cut in the middle.
//!
//! Needs the SSH test servers. Without them the test says it was skipped and
//! proves nothing:
//!
//! ```sh
//! eval "$(scripts/stores/env.sh)" && cargo test --manifest-path core/Cargo.toml \
//!     -p ferry-engine --test sync_ssh -- --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stderr)]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ferry_db::{Db, Location, LocationId, LocationSpec, RunResult, SyncMode, SyncSpec};
use ferry_engine::filter::TRASH_DIR;
use ferry_engine::{Engine, EngineConfig, RunOptions, Stores};
use ferry_store::backend::device::DeviceStore;
use ferry_store::backend::ssh::{self, SshConfig, SshCredentials, SshServer};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::{EntryKind, RelPath, Store, StoreExt as _, collect_bytes, remove_tree};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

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

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Every file with what is in it. Ferry's own hidden files are left out.
async fn everything(store: &dyn Store) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in store.walk_all(&RelPath::root()).await.unwrap() {
        let path = entry.path.as_str();
        if entry.kind != EntryKind::File || path.starts_with(TRASH_DIR) {
            continue;
        }
        let bytes = collect_bytes(store.read(&entry.path, None).await.unwrap())
            .await
            .unwrap();
        files.insert(path.to_owned(), bytes.to_vec());
    }
    files
}

/// Fails naming the files that differ, and not what is in them.
fn same(one: &BTreeMap<String, Vec<u8>>, other: &BTreeMap<String, Vec<u8>>) {
    let differ: Vec<&String> = one
        .keys()
        .chain(other.keys())
        .filter(|name| one.get(*name) != other.get(*name))
        .collect();
    assert!(differ.is_empty(), "differ: {differ:?}");
}

/// A relay that can cut the line after so many more bytes to the computer.
struct Line {
    port: u16,
    left: Arc<AtomicU64>,
    down: Arc<AtomicBool>,
}

async fn line_to(host: String, port: u16) -> Line {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let line = Line {
        port: listener.local_addr().unwrap().port(),
        left: Arc::new(AtomicU64::new(u64::MAX)),
        down: Arc::new(AtomicBool::new(false)),
    };
    let (left, down) = (Arc::clone(&line.left), Arc::clone(&line.down));
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            if down.load(Ordering::SeqCst) {
                continue;
            }
            let server = tokio::net::TcpStream::connect((host.as_str(), port))
                .await
                .unwrap();
            let (left, down) = (Arc::clone(&left), Arc::clone(&down));
            tokio::spawn(async move {
                let (mut from, mut back) = client.into_split();
                let (mut answers, mut to) = server.into_split();
                let out = async {
                    let mut buffer = vec![0; 16 * 1024];
                    while let Ok(n) = from.read(&mut buffer).await
                        && n > 0
                    {
                        let n = n as u64;
                        if left.load(Ordering::SeqCst) < n {
                            down.store(true, Ordering::SeqCst);
                            return;
                        }
                        if left.load(Ordering::SeqCst) != u64::MAX {
                            left.fetch_sub(n, Ordering::SeqCst);
                        }
                        if to.write_all(&buffer[..n as usize]).await.is_err() {
                            return;
                        }
                    }
                };
                tokio::select! {
                    () = out => {}
                    _ = tokio::io::copy(&mut answers, &mut back) => {}
                }
            });
        }
    });
    line
}

async fn a_sync_with(host: &str, port: u16, what: &str) {
    let user = optional("FERRY_TEST_SSH_USER").unwrap();
    let password = optional("FERRY_TEST_SSH_PASSWORD").unwrap();
    let key = ssh::host_key(host, port, Duration::from_secs(10))
        .await
        .unwrap()
        .key;
    let line = line_to(host.to_owned(), port).await;
    let server = SshServer::new(
        SshConfig::new("127.0.0.1", user, SshCredentials::password(password))
            .with_port(line.port)
            .with_host_key(key),
    )
    .unwrap();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = RelPath::new(format!("sync-test-{nanos:x}")).unwrap();
    let top = server.store_at(RelPath::root());
    top.create_dir(&scratch).await.unwrap();
    let computer = layer::stack(
        Arc::new(server.store_at(scratch.clone())),
        &LayerConfig::default(),
    );

    let dir = tempfile::tempdir().unwrap();
    for folder in 0..10 {
        let folder = dir.path().join(format!("folder {folder}"));
        std::fs::create_dir(&folder).unwrap();
        for file in 0..50 {
            std::fs::write(folder.join(format!("{file}.txt")), format!("file {file}")).unwrap();
        }
    }
    for odd in ["it's", "$(touch x)", "-rf", "new\nline", "grüße 🙂"] {
        std::fs::write(dir.path().join(odd), odd).unwrap();
    }
    std::fs::write(dir.path().join("large"), vec![42; 20 * 1024 * 1024]).unwrap();
    let hub: Arc<dyn Store> = Arc::new(DeviceStore::new(dir.path()));

    let db = Db::open_in_memory().unwrap();
    let place = |name: &str, path: &str| {
        db.create_location(&LocationSpec::device(name, path), 1)
            .unwrap()
            .id
    };
    let (here, there) = (
        place("Here", &dir.path().to_string_lossy()),
        place("There", "/there"),
    );
    let stores = Arc::new(Real(HashMap::from([
        (here, hub.clone()),
        (there, computer.clone()),
    ])));
    let engine = Engine::new(db.clone(), stores, EngineConfig::default());
    let mut spec = SyncSpec::new("Test", here, SyncMode::TwoWay);
    spec.conditions = Some(serde_json::json!({ "wifi_only": false }));
    let sync = engine.create_sync(&spec, &[there]).unwrap().sync.id;
    let run = async |approved: bool| {
        let options = RunOptions::manual();
        let options = if approved {
            options.approve_everything()
        } else {
            options
        };
        engine.run(sync, options).await.unwrap()
    };

    let began = Instant::now();
    let first = run(true).await;
    let took = began.elapsed();
    assert_eq!(first.run.result, Some(RunResult::Done), "{first:?}");
    let all = everything(&*hub).await;
    assert_eq!(all.len(), 506);
    same(&everything(&*computer).await, &all);
    let began = Instant::now();
    assert_eq!(run(false).await.run.result, Some(RunResult::Done));
    eprintln!(
        "measured, {what}: 506 files (20 MB) in {took:?}, and nothing to do in {:?}",
        began.elapsed()
    );

    // Changes on both sides.
    std::fs::write(dir.path().join("it's"), "changed here").unwrap();
    std::fs::remove_file(dir.path().join("folder 1/1.txt")).unwrap();
    let path = |text: &str| RelPath::new(text).unwrap();
    computer
        .write_bytes(&path("folder 2/2.txt"), "changed on the computer".into())
        .await
        .unwrap();
    computer.delete(&path("folder 3/3.txt")).await.unwrap();
    computer
        .rename(&path("folder 4/4.txt"), &path("folder 5/moved.txt"))
        .await
        .unwrap();
    assert_eq!(run(false).await.run.result, Some(RunResult::Done));
    let all = everything(&*hub).await;
    same(&everything(&*computer).await, &all);
    assert_eq!(all["it's"], b"changed here");
    assert_eq!(all["folder 2/2.txt"], b"changed on the computer");
    assert!(all.contains_key("folder 5/moved.txt"));
    assert_eq!(all.len(), 504);

    // The line is cut in the middle of replacing the large file.
    std::fs::write(dir.path().join("large"), vec![43; 20 * 1024 * 1024]).unwrap();
    line.left.store(8 * 1024 * 1024, Ordering::SeqCst);
    let began = Instant::now();
    let cut = run(false).await;
    assert!(line.down.load(Ordering::SeqCst), "the line was cut");
    assert_ne!(cut.run.result, Some(RunResult::Done), "{cut:?}");
    eprintln!(
        "{what}: cut in the middle, the run ended {:?} after {:?}",
        cut.run.result,
        began.elapsed()
    );
    line.left.store(u64::MAX, Ordering::SeqCst);
    line.down.store(false, Ordering::SeqCst);
    let old = collect_bytes(computer.read(&path("large"), None).await.unwrap())
        .await
        .unwrap();
    assert!(old.iter().all(|&byte| byte == 42) && old.len() == 20 * 1024 * 1024);
    let again = run(false).await;
    assert_eq!(again.run.result, Some(RunResult::Done), "{again:?}");
    let all = everything(&*hub).await;
    same(&everything(&*computer).await, &all);
    assert_eq!(all.len(), 504);
    assert!(all["large"].iter().all(|&byte| byte == 43));

    remove_tree(&top, &scratch).await.unwrap();
}

async fn a_sync_over(name: &str, what: &str) {
    let Some(host) = optional("FERRY_TEST_SSH_HOST") else {
        eprintln!(
            "\n*** SKIPPED: FERRY_TEST_SSH_HOST is not set, so this test proved nothing. Run \
             `make stores-up`, then see the top of this file. ***\n"
        );
        return;
    };
    let port = optional(name).unwrap().parse().unwrap();
    a_sync_with(&host, port, what).await;
}

/// One test for each computer. They share nothing and run at once: most of
/// the time goes into waiting for the line that was cut.
macro_rules! syncs {
    ($($test:ident: $name:literal, $what:literal;)*) => {$(
        #[tokio::test(flavor = "multi_thread")]
        async fn $test() {
            a_sync_over($name, $what).await;
        }
    )*};
}

syncs! {
    a_sync_with_openssh: "FERRY_TEST_SSH_PORT", "OpenSSH";
    a_sync_without_its_additions: "FERRY_TEST_SSH_PLAIN_PORT", "without its additions";
    a_sync_with_dropbear: "FERRY_TEST_SSH_DROPBEAR_PORT", "Dropbear";
    a_sync_with_a_file_server_that_ferry_starts:
        "FERRY_TEST_SSH_PROGRAM_PORT", "its file server started";
    a_sync_without_sftp: "FERRY_TEST_SSH_GNU_PORT", "no SFTP, GNU's commands and scp";
    a_sync_with_busybox: "FERRY_TEST_SSH_BUSYBOX_PORT", "no SFTP, BusyBox and scp";
    a_sync_with_no_more_than_a_router_has:
        "FERRY_TEST_SSH_BARE_PORT", "no SFTP, BusyBox, no scp, no stat";
}

/// Without SFTP: a first run keeps what is on both sides, and a disk that
/// fills up spoils nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_run_and_a_full_disk_lose_nothing() {
    let Some(host) = optional("FERRY_TEST_SSH_HOST") else {
        eprintln!(
            "\n*** SKIPPED: FERRY_TEST_SSH_HOST is not set, so this test proved nothing. ***\n"
        );
        return;
    };
    for (name, what) in [
        ("FERRY_TEST_SSH_GNU_PORT", "GNU's commands and scp"),
        ("FERRY_TEST_SSH_BUSYBOX_PORT", "BusyBox and scp"),
        ("FERRY_TEST_SSH_BARE_PORT", "BusyBox, no scp, no stat"),
    ] {
        let port = optional(name).unwrap().parse().unwrap();
        let key = ssh::host_key(&host, port, Duration::from_secs(10))
            .await
            .unwrap()
            .key;
        let user = optional("FERRY_TEST_SSH_USER").unwrap();
        let password = optional("FERRY_TEST_SSH_PASSWORD").unwrap();
        let config = SshConfig::new(&host, user, SshCredentials::password(password));
        let server = SshServer::new(config.with_port(port).with_host_key(key)).unwrap();
        let small = RelPath::new("disks/small").unwrap();
        let top = server.store_at(small.clone());
        for left in top.list_all(&RelPath::root()).await.unwrap() {
            remove_tree(&top, &left.path).await.unwrap();
        }
        let computer = layer::stack(Arc::new(top.clone()), &LayerConfig::default());
        let path = |text: &str| RelPath::new(text).unwrap();
        computer.create_dir(&path("folder")).await.unwrap();
        for (name, body) in [
            ("only there", "there"),
            ("folder/both", "there"),
            ("same", "s"),
        ] {
            computer
                .write_bytes(&path(name), body.into())
                .await
                .unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("folder")).unwrap();
        for (name, body) in [
            ("only here", "here"),
            ("folder/both", "here!"),
            ("same", "s"),
        ] {
            std::fs::write(dir.path().join(name), body).unwrap();
        }
        let hub: Arc<dyn Store> = Arc::new(DeviceStore::new(dir.path()));
        let db = Db::open_in_memory().unwrap();
        let place = |name: &str, path: &str| {
            db.create_location(&LocationSpec::device(name, path), 1)
                .unwrap()
                .id
        };
        let (here, there) = (
            place("Here", &dir.path().to_string_lossy()),
            place("There", "/there"),
        );
        let stores = Real(HashMap::from([
            (here, hub.clone()),
            (there, computer.clone()),
        ]));
        let engine = Engine::new(db.clone(), Arc::new(stores), EngineConfig::default());
        let mut spec = SyncSpec::new("Test", here, SyncMode::TwoWay);
        spec.conditions = Some(serde_json::json!({ "wifi_only": false }));
        let sync = engine.create_sync(&spec, &[there]).unwrap().sync.id;
        let options = || RunOptions::manual().approve_everything();

        let first = engine.run(sync, options()).await.unwrap();
        assert_eq!(first.run.result, Some(RunResult::Done), "{what}: {first:?}");
        // Two different files of one name are for a person to decide, and
        // stay as they are until then.
        let sides = async || {
            let mut sides = [everything(&*hub).await, everything(&*computer).await];
            let both = sides.each_mut().map(|side| side.remove("folder/both"));
            assert_eq!(both, [Some(b"here!".to_vec()), Some(b"there".to_vec())]);
            sides
        };
        let [ours, theirs] = sides().await;
        same(&ours, &theirs);
        assert_eq!(ours["only there"], b"there", "{what}");
        assert_eq!(theirs["only here"], b"here", "{what}");
        assert_eq!(ours.len(), 3, "{what}: {:?}", ours.keys());

        // 20 MB do not fit on 8.
        std::fs::write(dir.path().join("same"), vec![7; 20 * 1024 * 1024]).unwrap();
        std::fs::write(dir.path().join("a new one"), vec![7; 20 * 1024 * 1024]).unwrap();
        let full = engine.run(sync, options()).await.unwrap();
        assert_ne!(full.run.result, Some(RunResult::Done), "{what}: {full:?}");
        eprintln!("{what}: on a full disk the run ended {:?}", full.run.result);
        let [here_now, there_now] = sides().await;
        assert_eq!(there_now["same"], b"s", "{what}: the old file is whole");
        assert!(!there_now.contains_key("a new one"), "{what}");
        assert_eq!(there_now.len(), 3, "{what}");
        assert_eq!(here_now["same"].len(), 20 * 1024 * 1024, "{what}");

        // With room again it goes on.
        std::fs::write(dir.path().join("same"), "fits").unwrap();
        std::fs::write(dir.path().join("a new one"), "too").unwrap();
        let again = engine.run(sync, options()).await.unwrap();
        assert_eq!(again.run.result, Some(RunResult::Done), "{what}: {again:?}");
        let [ours, theirs] = sides().await;
        same(&ours, &theirs);
        let left = server
            .run_in(Some(&small), "ls -a | grep tmp-")
            .await
            .unwrap();
        assert!(
            left.unwrap().stdout.is_empty(),
            "{what}: nothing half-written is left"
        );
        for left in top.list_all(&RelPath::root()).await.unwrap() {
            remove_tree(&top, &left.path).await.unwrap();
        }
    }
}
