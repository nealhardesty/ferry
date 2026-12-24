//! A device folder kept by a cloud service (SPEC §8.2), against
//! [`FakeCloud`]: the stand-in for iCloud Drive that a platform's own
//! implementation is written against.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use ferry_store::backend::device::cloud::{stand_in_for, stand_in_name};
use ferry_store::backend::device::{CloudStore, DeviceStore};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::testing::cloud::FakeCloud;
use ferry_store::testing::conformance;
use ferry_store::{
    Body, Bytes, EntryKind, ErrorKind, Precondition, Reason, RelPath, Store, StoreExt, Timestamp,
    WriteOptions,
};
use futures_util::StreamExt;
use tempfile::TempDir;

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

struct Rig {
    dir: TempDir,
    cloud: FakeCloud,
    store: CloudStore,
}

impl Rig {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cloud = FakeCloud::new();
        let device = DeviceStore::new(dir.path())
            .with_sync_writes(false)
            .probed()
            .await
            .unwrap();
        let store = CloudStore::new(device, Arc::new(cloud.clone()));
        Self { dir, cloud, store }
    }

    fn at(&self, path: &str) -> std::path::PathBuf {
        self.dir.path().join(path)
    }

    async fn put(&self, path: &str, content: &str) {
        self.store
            .write_bytes(&p(path), Bytes::from(content.to_owned()))
            .await
            .unwrap();
    }

    async fn names(&self, dir: &str) -> Vec<String> {
        let dir = if dir.is_empty() {
            RelPath::root()
        } else {
            p(dir)
        };
        let mut names: Vec<String> = self
            .store
            .list_all(&dir)
            .await
            .unwrap()
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect();
        names.sort();
        names
    }

    fn on_disk(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.at(dir))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn a_stand_ins_name_is_told_from_every_other() {
    assert_eq!(stand_in_name("a.txt"), ".a.txt.icloud");
    assert_eq!(stand_in_for(".a.txt.icloud"), Some("a.txt"));
    assert_eq!(stand_in_for(".icloud"), None);
    assert_eq!(stand_in_for("..icloud"), None);
    assert_eq!(stand_in_for("a.txt.icloud"), None);
    assert_eq!(stand_in_for(".hidden"), None);
}

#[tokio::test]
async fn it_is_a_store_like_any_other_and_every_access_is_closed() {
    let rig = Rig::new().await;
    conformance::run(&rig.store).await.assert_passed();
    assert_eq!(rig.cloud.open_accesses(), 0, "{:?}", rig.cloud.log());
    assert!(rig.on_disk("").is_empty(), "nothing is left behind");
    let report = rig.store.probe().await.unwrap();
    assert_eq!(report.abilities, rig.store.abilities());

    // And behind the four layers, as the core uses it.
    let stacked = layer::stack(Arc::new(rig.store.clone()), &LayerConfig::default());
    conformance::run(&*stacked).await.assert_passed();
    assert_eq!(rig.cloud.open_accesses(), 0);
}

#[tokio::test]
async fn a_file_that_is_not_downloaded_is_listed_as_itself_and_never_as_missing_or_empty() {
    let rig = Rig::new().await;
    rig.put("docs/report.pdf", "the whole report").await;
    rig.put("docs/notes.txt", "notes").await;
    let before = rig.store.stat(&p("docs/report.pdf")).await.unwrap();
    rig.cloud.evict_now(&rig.at("docs/report.pdf")).unwrap();
    assert_eq!(rig.on_disk("docs"), [".report.pdf.icloud", "notes.txt"]);

    // Its own name, its true size, its modified time; never the stand-in.
    assert_eq!(rig.names("docs").await, ["notes.txt", "report.pdf"]);
    let walked = rig.store.walk_all(&RelPath::root()).await.unwrap();
    for listed in [
        rig.store
            .list_all(&p("docs"))
            .await
            .unwrap()
            .into_iter()
            .find(|entry| entry.name() == "report.pdf")
            .unwrap(),
        rig.store.stat(&p("docs/report.pdf")).await.unwrap(),
        walked
            .into_iter()
            .find(|entry| entry.path == p("docs/report.pdf"))
            .unwrap(),
    ] {
        assert_eq!(listed.kind, EntryKind::File);
        assert_eq!(listed.size, Some(16), "not the stand-in's size, not zero");
        assert!(
            listed.modified.unwrap().same_as(before.modified.unwrap()),
            "{listed:?}"
        );
        assert_eq!(listed.path, p("docs/report.pdf"));
    }
    assert!(
        rig.store
            .try_stat(&p("docs/.report.pdf.icloud"))
            .await
            .unwrap()
            .is_some(),
        "the stand-in is a file on disk; only listings hide it"
    );
    // Listing and looking downloaded nothing.
    assert!(rig.cloud.downloads().is_empty(), "{:?}", rig.cloud.log());
    assert!(rig.cloud.is_away(&rig.at("docs/report.pdf")));

    // Reading brings it down first, whole.
    let content = rig.store.read_all(&p("docs/report.pdf")).await.unwrap();
    assert_eq!(&content[..], b"the whole report");
    assert_eq!(rig.cloud.downloads(), [rig.at("docs/report.pdf")]);
    assert_eq!(rig.on_disk("docs"), ["notes.txt", "report.pdf"]);
    // A file made on another device, never here, is the same.
    rig.cloud
        .arrive(
            &rig.at("docs/elsewhere.bin"),
            &[7; 300],
            Timestamp::from_millis(1_700_000_000_000),
        )
        .unwrap();
    let arrived = rig.store.stat(&p("docs/elsewhere.bin")).await.unwrap();
    assert_eq!(
        (arrived.size, arrived.modified),
        (Some(300), Some(Timestamp::from_millis(1_700_000_000_000)))
    );
    assert_eq!(
        rig.names("docs").await,
        ["elsewhere.bin", "notes.txt", "report.pdf"]
    );
    assert_eq!(rig.cloud.open_accesses(), 0);
}

#[tokio::test]
async fn a_stand_in_the_service_cannot_describe_fails_the_listing_and_is_not_left_out() {
    let rig = Rig::new().await;
    rig.put("a.txt", "alpha").await;
    rig.put("b.txt", "beta").await;
    rig.cloud.evict_now(&rig.at("a.txt")).unwrap();

    // The service has not caught up: it does not say what the stand-in is.
    rig.cloud.set_known(&rig.at("a.txt"), false);
    for error in [
        rig.store.list_all(&RelPath::root()).await.unwrap_err(),
        rig.store.walk_all(&RelPath::root()).await.unwrap_err(),
        rig.store.stat(&p("a.txt")).await.unwrap_err(),
    ] {
        assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
        assert!(error.is_retryable(), "worth asking again: {error}");
        assert!(!error.is_not_found());
    }
    // The file beside it is still there to be looked at by name.
    assert!(rig.store.stat(&p("b.txt")).await.is_ok());
    rig.cloud.set_known(&rig.at("a.txt"), true);
    assert_eq!(rig.names("").await, ["a.txt", "b.txt"]);

    // The service cannot answer at all: the same, while a stand-in is
    // there to be described.
    rig.cloud.set_items_fail(true);
    let error = rig.store.list_all(&RelPath::root()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    // With everything on the device there is nothing to ask it for.
    rig.cloud.set_items_fail(false);
    rig.store.read_all(&p("a.txt")).await.unwrap();
    rig.cloud.set_items_fail(true);
    assert_eq!(rig.names("").await, ["a.txt", "b.txt"]);

    // What truly is not there is not found, as ever, and nothing is asked
    // of the service to say so.
    rig.cloud.set_items_fail(false);
    rig.cloud.clear_log();
    assert!(
        rig.store
            .stat(&p("nothing.txt"))
            .await
            .unwrap_err()
            .is_not_found()
    );
    assert!(
        rig.store
            .try_stat(&p("no/such/file"))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !rig.cloud.log().iter().any(|line| line.starts_with("items")),
        "{:?}",
        rig.cloud.log()
    );
}

#[tokio::test]
async fn without_the_network_a_read_waits_and_nothing_is_taken_for_gone() {
    let rig = Rig::new().await;
    rig.put("a.txt", "alpha").await;
    rig.cloud.evict_now(&rig.at("a.txt")).unwrap();
    rig.cloud.set_offline(true);
    // Still listed, still itself.
    assert_eq!(rig.names("").await, ["a.txt"]);
    let error = rig.store.read_all(&p("a.txt")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error}");
    assert!(error.kind().is_waiting(), "a sync waits; it does not fail");
    let error = rig
        .store
        .copy(&p("a.txt"), &p("copy.txt"))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(rig.on_disk(""), [".a.txt.icloud"]);
    rig.cloud.set_offline(false);
    assert_eq!(
        &rig.store.read_all(&p("a.txt")).await.unwrap()[..],
        b"alpha"
    );
    assert_eq!(rig.cloud.open_accesses(), 0);
}

#[tokio::test]
async fn changes_to_a_file_that_is_not_downloaded_act_on_the_file_it_is() {
    let rig = Rig::new().await;
    for name in ["keep.txt", "replace.txt", "remove.txt", "rename.txt"] {
        rig.put(name, name).await;
        rig.cloud.evict_now(&rig.at(name)).unwrap();
    }
    let absent = WriteOptions::new().precondition(Precondition::Absent);
    // "Only if nothing is there": something is.
    let error = rig
        .store
        .write(&p("keep.txt"), Body::from_bytes("new"), absent)
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind(), error.reason()),
        (ErrorKind::Conflict, Some(Reason::AlreadyExists))
    );
    for taken in [
        rig.store.create_dir(&p("keep.txt")).await.unwrap_err(),
        rig.store
            .rename(&p("rename.txt"), &p("keep.txt"))
            .await
            .unwrap_err(),
    ] {
        assert_eq!(taken.reason(), Some(Reason::AlreadyExists), "{taken}");
    }
    rig.put("here.txt", "here").await;
    let taken = rig
        .store
        .copy(&p("here.txt"), &p("keep.txt"))
        .await
        .unwrap_err();
    assert_eq!(taken.reason(), Some(Reason::AlreadyExists));
    assert!(
        rig.cloud.is_away(&rig.at("keep.txt")),
        "and it was not touched"
    );

    // Replacing one: the new content is the file, with no stand-in left
    // to bring the old one back, and nothing was downloaded to do it.
    rig.put("replace.txt", "replaced").await;
    assert_eq!(
        &rig.store.read_all(&p("replace.txt")).await.unwrap()[..],
        b"replaced"
    );
    assert!(!rig.at(".replace.txt.icloud").exists());

    // Deleting one deletes it; renaming one moves it without bringing it
    // down, and it is the same file under the new name.
    rig.store.delete(&p("remove.txt")).await.unwrap();
    let moved = rig
        .store
        .rename(&p("rename.txt"), &p("renamed.txt"))
        .await
        .unwrap();
    assert_eq!((moved.path.as_str(), moved.size), ("renamed.txt", Some(10)));
    assert_eq!(
        rig.names("").await,
        ["here.txt", "keep.txt", "renamed.txt", "replace.txt"]
    );
    assert!(rig.cloud.downloads().is_empty(), "{:?}", rig.cloud.log());
    assert_eq!(
        &rig.store.read_all(&p("renamed.txt")).await.unwrap()[..],
        b"rename.txt"
    );
    assert!(
        rig.store
            .delete(&p("remove.txt"))
            .await
            .unwrap_err()
            .is_not_found()
    );
    assert_eq!(rig.cloud.open_accesses(), 0);
}

#[tokio::test]
async fn every_operation_is_coordinated_and_a_read_holds_its_access_until_it_is_done() {
    let rig = Rig::new().await;
    rig.put("a.txt", &"x".repeat(300_000)).await;
    rig.cloud.clear_log();

    let mut reading = rig.store.read(&p("a.txt"), None).await.unwrap();
    assert_eq!(rig.cloud.open_accesses(), 1, "held while the stream lives");
    let first = reading.next().await.unwrap().unwrap();
    assert!(!first.is_empty());
    assert_eq!(rig.cloud.open_accesses(), 1);
    drop(reading);
    assert_eq!(rig.cloud.open_accesses(), 0, "and let go with it");

    rig.store.create_dir(&p("dir")).await.unwrap();
    rig.store
        .rename(&p("a.txt"), &p("dir/b.txt"))
        .await
        .unwrap();
    rig.store.copy(&p("dir/b.txt"), &p("c.txt")).await.unwrap();
    rig.store
        .set_modified(&p("c.txt"), Timestamp::from_millis(1_600_000_000_000))
        .await
        .unwrap();
    rig.store.delete(&p("c.txt")).await.unwrap();
    rig.store.list_all(&p("dir")).await.unwrap();
    let log = rig.cloud.log();
    for expected in [
        "read a.txt",
        "end read a.txt",
        "write dir",
        "move a.txt -> b.txt",
        "end move a.txt -> b.txt",
        "read b.txt",
        "write c.txt",
        "delete c.txt",
        "end delete c.txt",
        "read dir",
        "items dir",
    ] {
        assert!(
            log.iter().any(|line| line == expected),
            "{expected}: {log:?}"
        );
    }
    // Every access that was opened was closed.
    let opened = log
        .iter()
        .filter(|line| !line.starts_with("end ") && !line.starts_with("items"))
        .count();
    let closed = log.iter().filter(|line| line.starts_with("end ")).count();
    assert_eq!(opened, closed, "{log:?}");
    assert_eq!(rig.cloud.open_accesses(), 0);
}

#[tokio::test]
async fn versions_the_service_held_back_come_out_as_files_beside_the_original() {
    let rig = Rig::new().await;
    rig.put("plan.md", "ours").await;
    rig.put("other.txt", "other").await;
    let when = Timestamp::from_millis(1_750_000_000_000);
    rig.cloud.add_version(
        &rig.at("plan.md"),
        "v1",
        b"the laptop's",
        Some("Laptop"),
        when,
    );
    rig.cloud
        .add_version(&rig.at("plan.md"), "v2", b"the tablet's", None, when);

    let names = rig.names("").await;
    assert_eq!(
        names,
        [
            "other.txt",
            "plan (conflict 1).md",
            "plan (conflict 2).md",
            "plan.md"
        ]
    );
    assert_eq!(
        &rig.store.read_all(&p("plan.md")).await.unwrap()[..],
        b"ours"
    );
    let mut kept = vec![
        rig.store
            .read_all(&p("plan (conflict 1).md"))
            .await
            .unwrap(),
        rig.store
            .read_all(&p("plan (conflict 2).md"))
            .await
            .unwrap(),
    ];
    kept.sort();
    assert_eq!(kept, [&b"the laptop's"[..], &b"the tablet's"[..]]);
    let copy = rig.store.stat(&p("plan (conflict 1).md")).await.unwrap();
    assert_eq!(
        copy.modified,
        Some(when),
        "it keeps the time it was written"
    );
    // Brought out once: listing again makes no more of them.
    assert_eq!(rig.names("").await, names);
    assert_eq!(
        rig.cloud
            .log()
            .iter()
            .filter(|line| line.starts_with("keep "))
            .count(),
        2
    );

    // A version that cannot be had now stays held, the listing goes on,
    // and it comes out when it can.
    rig.cloud
        .add_version(&rig.at("other.txt"), "v9", b"another", None, when);
    rig.cloud.set_offline(true);
    assert_eq!(rig.names("").await, names);
    rig.cloud.set_offline(false);
    assert!(
        rig.names("")
            .await
            .contains(&"other (conflict 1).txt".to_owned())
    );

    // With the engine's namer, the copies are named as Ferry names them.
    let named = rig
        .store
        .clone()
        .with_namer(Arc::new(|name, device, _when, n| {
            format!("{name}.{}.{n}", device.unwrap_or("iCloud"))
        }));
    rig.cloud
        .add_version(&rig.at("plan.md"), "v3", b"a third", Some("Phone"), when);
    let listed = named.list_all(&RelPath::root()).await.unwrap();
    assert!(
        listed.iter().any(|entry| entry.name() == "plan.md.Phone.0"),
        "{listed:?}"
    );
    assert!(Path::new(&rig.at("plan.md.Phone.0")).exists());
}
