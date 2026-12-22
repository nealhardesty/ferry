//! The same operations on real files: the device store over a temporary
//! folder. What the simulated store cannot show is here: real renames,
//! real partial files, real modified times, opening in place.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{done, settled, strings};
use ferry_db::{ClashPolicy, Db, LocationId, LocationSpec, TransferState};
use ferry_ops::{
    Config, ItemRef, ListMode, ListRequest, Ops, SaveMode, SaveOutcome, SearchRequest, SortSpec,
    StoreMap,
};
use ferry_store::Store;
use ferry_store::backend::device::DeviceStore;

struct Device {
    ops: Ops,
    a: LocationId,
    b: LocationId,
    root_a: std::path::PathBuf,
    root_b: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

fn device() -> Device {
    let dir = tempfile::tempdir().unwrap();
    let (root_a, root_b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    let db = Db::open_in_memory().unwrap();
    let a = db
        .create_location(&LocationSpec::device("A", "a"), 1)
        .unwrap()
        .id;
    let b = db
        .create_location(&LocationSpec::device("B", "b"), 1)
        .unwrap()
        .id;
    let stores = Arc::new(StoreMap::new());
    stores.insert_local(
        a,
        Arc::new(DeviceStore::new(&root_a)) as Arc<dyn Store>,
        root_a.clone(),
    );
    stores.insert_local(
        b,
        Arc::new(DeviceStore::new(&root_b)) as Arc<dyn Store>,
        root_b.clone(),
    );
    let ops = Ops::new(db, stores, Config::new(dir.path().join("app")));
    Device {
        ops,
        a,
        b,
        root_a,
        root_b,
        _dir: dir,
    }
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn read(root: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(root.join(path)).ok()
}

/// Every file below a folder, relative, sorted.
fn all(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, into: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, into);
            } else {
                into.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

#[tokio::test]
async fn copy_move_delete_and_verify_on_real_files() {
    let d = device();
    write(&d.root_a, "docs/a.txt", "alpha");
    write(&d.root_a, "docs/sub/b.txt", &"bravo ".repeat(400_000)); // 2.4 MB: several pieces
    write(&d.root_a, "docs/sub/.hidden", "h");
    std::fs::create_dir_all(d.root_a.join("docs/empty")).unwrap();
    let stamp = std::fs::metadata(d.root_a.join("docs/a.txt"))
        .unwrap()
        .modified()
        .unwrap();

    let job = d
        .ops
        .copy(d.a, strings(&["docs"]), d.b, "", ClashPolicy::Ask)
        .unwrap();
    let job = done(&d.ops, job.id).await;
    assert_eq!(job.files_done, 3);
    assert_eq!(
        all(&d.root_b),
        ["docs/a.txt", "docs/sub/.hidden", "docs/sub/b.txt"]
    );
    assert!(d.root_b.join("docs/empty").is_dir());
    assert_eq!(
        std::fs::metadata(d.root_b.join("docs/sub/b.txt"))
            .unwrap()
            .len(),
        2_400_000
    );
    // The copy has the original's modified time, to the second at least.
    let copied = std::fs::metadata(d.root_b.join("docs/a.txt"))
        .unwrap()
        .modified()
        .unwrap();
    let apart = copied
        .duration_since(stamp)
        .or_else(|_| stamp.duration_since(copied))
        .unwrap();
    assert!(apart.as_secs() < 2, "{apart:?}");

    // Verify says they are the same; after a one-byte change, that they are not.
    let verify = d
        .ops
        .verify(&ItemRef::new(d.a, "docs"), &ItemRef::new(d.b, "docs"))
        .unwrap();
    done(&d.ops, verify.id).await;
    assert_eq!(d.ops.job_report(verify.id).unwrap().difference_count, 0);
    write(&d.root_b, "docs/a.txt", "alphA");
    let verify = d
        .ops
        .verify(&ItemRef::new(d.a, "docs"), &ItemRef::new(d.b, "docs"))
        .unwrap();
    done(&d.ops, verify.id).await;
    let report = d.ops.job_report(verify.id).unwrap();
    assert_eq!(report.difference_count, 1);
    assert_eq!(report.differences[0].path, "a.txt");

    // Move back over it, replacing: the changed copy wins, the source goes.
    let job = d
        .ops
        .move_items(d.b, strings(&["docs"]), d.a, "", ClashPolicy::Replace)
        .unwrap();
    done(&d.ops, job.id).await;
    assert_eq!(read(&d.root_a, "docs/a.txt").as_deref(), Some("alphA"));
    assert!(all(&d.root_b).is_empty());
    assert!(!d.root_b.join("docs").exists());
    assert_eq!(
        all(&d.root_a),
        ["docs/a.txt", "docs/sub/.hidden", "docs/sub/b.txt"],
        "no temporary file is left"
    );

    // A move inside one location is a rename: the same file, not a copy.
    let job = d
        .ops
        .move_items(d.a, strings(&["docs/sub"]), d.a, "", ClashPolicy::Ask)
        .unwrap();
    done(&d.ops, job.id).await;
    assert!(d.root_a.join("sub/b.txt").is_file() && !d.root_a.join("docs/sub").exists());

    let job = d.ops.delete(d.a, strings(&["docs", "sub"])).unwrap();
    done(&d.ops, job.id).await;
    assert!(std::fs::read_dir(&d.root_a).unwrap().next().is_none());
}

#[tokio::test]
async fn browse_search_and_immediate_operations_on_real_files() {
    let d = device();
    write(&d.root_a, "notes/Zebra.md", "z");
    write(&d.root_a, "notes/apple 10.md", "a");
    write(&d.root_a, "notes/apple 9.md", "a");
    write(&d.root_a, "notes/.DS_Store", "junk");
    let listing = d
        .ops
        .list(ListRequest::new(d.a, "notes").hidden(false))
        .await
        .unwrap();
    let names: Vec<_> = listing
        .items
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, ["apple 9.md", "apple 10.md", "Zebra.md"]);
    assert_eq!(listing.hidden_count, 1);

    d.ops.new_folder(d.a, "notes", "Drafts").await.unwrap();
    d.ops
        .new_file(d.a, "notes/Drafts", "idea.md", b"an idea".to_vec())
        .await
        .unwrap();
    d.ops
        .rename(d.a, "notes/Zebra.md", "Zebra crossing.md")
        .await
        .unwrap();
    assert_eq!(
        read(&d.root_a, "notes/Drafts/idea.md").as_deref(),
        Some("an idea")
    );
    assert!(d.root_a.join("notes/Zebra crossing.md").is_file());
    let listing = d
        .ops
        .list(
            ListRequest::new(d.a, "notes")
                .mode(ListMode::Refresh)
                .hidden(false),
        )
        .await
        .unwrap();
    assert_eq!(listing.total, 4);

    let mut search = d.ops.search(SearchRequest::new(d.a, "", "IDEA"));
    let mut found = Vec::new();
    while let Some(batch) = search.next_batch().await {
        found.extend(batch.hits.into_iter().map(|hit| hit.item.path));
        if batch.done {
            break;
        }
    }
    assert_eq!(found, ["notes/Drafts/idea.md"]);
}

#[tokio::test]
async fn a_device_file_opens_in_place_and_saves_in_place() {
    let d = device();
    write(&d.root_a, "notes/n.md", "as written");
    let copy = d.ops.open_file(d.a, "notes/n.md").finish().await.unwrap();
    assert!(copy.in_place);
    assert_eq!(
        copy.local_path,
        d.root_a.join("notes/n.md"),
        "no second copy is made"
    );
    assert!(d.ops.working_copies().await.is_empty());

    // The small-file path: read, edit, save against what was read.
    let small = d.ops.read_small(d.a, "notes/n.md").await.unwrap();
    let saved = d
        .ops
        .write_small(
            d.a,
            "notes/n.md",
            b"edited".to_vec(),
            &small.stamp,
            SaveMode::IfUnchanged,
        )
        .await
        .unwrap();
    assert!(matches!(saved, SaveOutcome::Saved(_)));
    assert_eq!(read(&d.root_a, "notes/n.md").as_deref(), Some("edited"));
    // Someone else's edit in between is seen, and kept.
    let small = d.ops.read_small(d.a, "notes/n.md").await.unwrap();
    write(&d.root_a, "notes/n.md", "edited elsewhere, and longer");
    let outcome = d
        .ops
        .write_small(
            d.a,
            "notes/n.md",
            b"mine".to_vec(),
            &small.stamp,
            SaveMode::ConflictCopy,
        )
        .await
        .unwrap();
    let SaveOutcome::SavedAsCopy(item) = outcome else {
        panic!("expected a conflict copy: {outcome:?}");
    };
    assert_eq!(
        read(&d.root_a, "notes/n.md").as_deref(),
        Some("edited elsewhere, and longer")
    );
    assert_eq!(read(&d.root_a, &item.path).as_deref(), Some("mine"));
    assert_eq!(all(&d.root_a).len(), 2);
}

#[tokio::test]
async fn zip_and_unzip_on_real_files() {
    let d = device();
    write(&d.root_a, "photos/one.txt", &"one ".repeat(10_000));
    write(&d.root_a, "photos/deep/two.txt", "two");
    let job = d
        .ops
        .compress(d.a, strings(&["photos"]), None)
        .await
        .unwrap();
    done(&d.ops, job.id).await;
    let zip = d.root_a.join("photos.zip");
    assert!(zip.is_file());
    assert_eq!(
        all(&d.root_a).len(),
        3,
        "the zip and nothing temporary: {:?}",
        all(&d.root_a)
    );
    let listing = d
        .ops
        .list_archive(
            &ItemRef::new(d.a, "photos.zip"),
            "photos",
            SortSpec::default(),
        )
        .await
        .unwrap();
    assert_eq!(listing.items.len(), 2);
    let job = d
        .ops
        .extract(
            &ItemRef::new(d.a, "photos.zip"),
            vec![],
            Some(ItemRef::new(d.b, "")),
            ClashPolicy::Ask,
        )
        .await
        .unwrap();
    done(&d.ops, job.id).await;
    assert_eq!(all(&d.root_b), ["photos/deep/two.txt", "photos/one.txt"]);
    assert_eq!(read(&d.root_b, "photos/one.txt").unwrap().len(), 40_000);
}

#[tokio::test]
async fn a_source_that_vanishes_mid_job_is_reported_and_the_rest_carries_on() {
    let d = device();
    for n in 0..20 {
        write(&d.root_a, &format!("d/f{n:02}.txt"), "content");
    }
    // Unreadable: a folder where the plan saw a file.
    let job = d
        .ops
        .copy(d.a, strings(&["d"]), d.b, "", ClashPolicy::Ask)
        .unwrap();
    std::fs::remove_file(d.root_a.join("d/f19.txt")).unwrap();
    let job = settled(&d.ops, job.id).await;
    // Either the plan ran before the delete (one failure reported) or after
    // it (nineteen files, no failure): both are honest outcomes.
    let copied = all(&d.root_b).len();
    match job.state {
        TransferState::Done => assert!(copied == 19 || copied == 20),
        TransferState::Failed => {
            assert_eq!(copied, 19);
            assert_eq!(job.error_path.as_deref(), Some("d/f19.txt"));
        }
        other => panic!("{other:?}"),
    }
}
