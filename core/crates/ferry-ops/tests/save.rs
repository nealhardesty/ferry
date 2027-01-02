//! Saving a file of any size from memory (SPEC §9.3 step 3): the same
//! check and the same choices as a small save, without a file on the
//! device in between.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{World, files, p, put, text};
use ferry_db::{Db, LocationSpec};
use ferry_ops::{Config, FileStamp, Ops, SAVE_PIECE_LIMIT, SaveMode, SaveOutcome, StoreMap};
use ferry_store::backend::device::DeviceStore;
use ferry_store::backend::sim::{Fault, Op, SimStore, When};
use ferry_store::{Abilities, Ability, ErrorKind, Store};

const MB: usize = 1024 * 1024;

/// A text of `megabytes` that is different at every offset, so a piece out
/// of order or sent twice cannot go unnoticed.
fn long_text(megabytes: usize) -> Vec<u8> {
    (0..megabytes * MB)
        .map(|i| b'a' + u8::try_from((i / 7 + i / 4099) % 26).unwrap())
        .collect()
}

async fn stamp(w: &World, path: &str) -> FileStamp {
    FileStamp::of(&w.sa.stat(&p(path)).await.unwrap())
}

async fn send(stream: &mut ferry_ops::SaveStream, content: &[u8], piece: usize) {
    for chunk in content.chunks(piece) {
        stream.write(chunk.to_vec()).await.unwrap();
    }
}

#[tokio::test]
async fn a_large_edit_is_saved_from_pieces_over_the_version_that_was_opened() {
    let w = World::new();
    put(&w.sa, "docs/long.txt", "the old text");
    let opened = stamp(&w, "docs/long.txt").await;
    let content = long_text(5);

    let mut save = w
        .ops
        .begin_save(
            w.a,
            "docs/long.txt",
            Some(&opened),
            SaveMode::IfUnchanged,
            Some(content.len() as u64),
        )
        .await
        .unwrap();
    assert!(!save.changed());
    // Until commit the file at the source is the old one, whole.
    send(&mut save, &content[..3 * MB], 700_000).await;
    assert_eq!(
        text(&w.sa, "docs/long.txt").as_deref(),
        Some("the old text")
    );
    send(&mut save, &content[3 * MB..], 700_000).await;
    assert_eq!(save.written(), content.len() as u64);
    let SaveOutcome::Saved(item) = save.commit().await.unwrap() else {
        panic!("not saved");
    };
    assert_eq!(item.size, Some(content.len() as u64));
    assert_eq!(files(&w.sa)["docs/long.txt"], content);
    assert_eq!(files(&w.sa).len(), 1, "no temporary file is left");

    // The stamp of what was saved is the one the next save is checked
    // against.
    let next = FileStamp {
        place: None,
        size: item.size,
        modified: item.modified,
        version: item.version.clone(),
    };
    let mut again = w
        .ops
        .begin_save(
            w.a,
            "docs/long.txt",
            Some(&next),
            SaveMode::IfUnchanged,
            None,
        )
        .await
        .unwrap();
    again.write(b"shorter".to_vec()).await.unwrap();
    assert!(matches!(
        again.commit().await.unwrap(),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(text(&w.sa, "docs/long.txt").as_deref(), Some("shorter"));
}

#[tokio::test]
async fn a_file_that_changed_underneath_is_not_written_over() {
    let w = World::new();
    put(&w.sa, "note.txt", "as it was opened");
    let opened = stamp(&w, "note.txt").await;
    put(&w.sa, "note.txt", "edited somewhere else, and longer");
    let before = w.sa.calls();

    let mut save = w
        .ops
        .begin_save(w.a, "note.txt", Some(&opened), SaveMode::IfUnchanged, None)
        .await
        .unwrap();
    assert!(save.changed(), "known before a byte is sent");
    // Sending anyway costs nothing and writes nothing.
    save.write(long_text(1)).await.unwrap();
    let SaveOutcome::Changed { current } = save.commit().await.unwrap() else {
        panic!("it was written");
    };
    assert_eq!(current.unwrap().size, Some(33));
    assert_eq!(
        text(&w.sa, "note.txt").as_deref(),
        Some("edited somewhere else, and longer")
    );
    assert_eq!(w.sa.calls() - before, 1, "one look, no write");

    // Keep both: the edit lands beside it under a conflict name.
    let mine = long_text(2);
    let mut copy = w
        .ops
        .begin_save(w.a, "note.txt", Some(&opened), SaveMode::ConflictCopy, None)
        .await
        .unwrap();
    assert!(!copy.changed());
    send(&mut copy, &mine, MB).await;
    let SaveOutcome::SavedAsCopy(item) = copy.commit().await.unwrap() else {
        panic!("not saved as a copy");
    };
    assert!(item.name.starts_with("note (conflict"), "{}", item.name);
    assert_eq!(files(&w.sa)[&item.path], mine);
    assert_eq!(
        text(&w.sa, "note.txt").as_deref(),
        Some("edited somewhere else, and longer")
    );

    // Overwrite: whatever is there goes.
    let mut over = w
        .ops
        .begin_save(w.a, "note.txt", Some(&opened), SaveMode::Overwrite, None)
        .await
        .unwrap();
    send(&mut over, &mine, MB).await;
    assert!(matches!(
        over.commit().await.unwrap(),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(files(&w.sa)["note.txt"], mine);
}

#[tokio::test]
async fn a_file_deleted_at_its_source_is_changed_and_a_conflict_copy_takes_the_name_back() {
    let w = World::new();
    put(&w.sa, "gone.txt", "here");
    let opened = stamp(&w, "gone.txt").await;
    w.sa.delete(&p("gone.txt")).await.unwrap();

    let save = w
        .ops
        .begin_save(w.a, "gone.txt", Some(&opened), SaveMode::IfUnchanged, None)
        .await
        .unwrap();
    assert!(save.changed());
    assert!(matches!(
        save.commit().await.unwrap(),
        SaveOutcome::Changed { current: None }
    ));

    let mut back = w
        .ops
        .begin_save(w.a, "gone.txt", Some(&opened), SaveMode::ConflictCopy, None)
        .await
        .unwrap();
    back.write(b"kept".to_vec()).await.unwrap();
    assert!(matches!(
        back.commit().await.unwrap(),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(text(&w.sa, "gone.txt").as_deref(), Some("kept"));

    // With nothing opened there is nothing to compare: a new file.
    let mut new = w
        .ops
        .begin_save(w.a, "made/new.txt", None, SaveMode::IfUnchanged, Some(3))
        .await
        .unwrap();
    new.write(b"new".to_vec()).await.unwrap();
    assert!(matches!(new.commit().await.unwrap(), SaveOutcome::Saved(_)));
    assert_eq!(text(&w.sa, "made/new.txt").as_deref(), Some("new"));
}

#[tokio::test]
async fn an_abandoned_save_leaves_the_old_file_and_nothing_else() {
    // A store with no atomic write: the body goes to a temporary name
    // first, which is what must not be left behind.
    for abilities in [
        Abilities::all(),
        Abilities::all().without(Ability::AtomicWrites),
    ] {
        let w = World::with(SimStore::with_abilities(abilities), SimStore::new(), |_| {});
        put(&w.sa, "keep.txt", "the old text");
        let opened = stamp(&w, "keep.txt").await;

        // Aborted outright.
        let mut save = w
            .ops
            .begin_save(w.a, "keep.txt", Some(&opened), SaveMode::IfUnchanged, None)
            .await
            .unwrap();
        save.write(long_text(1)).await.unwrap();
        save.abort();
        // Dropped half-way, as an editor closed mid-save would.
        let mut dropped = w
            .ops
            .begin_save(w.a, "keep.txt", Some(&opened), SaveMode::Overwrite, None)
            .await
            .unwrap();
        dropped.write(long_text(1)).await.unwrap();
        drop(dropped);

        for _ in 0..200 {
            if files(&w.sa).len() == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(
            files(&w.sa).into_iter().collect::<Vec<_>>(),
            [("keep.txt".to_owned(), "the old text".into())],
            "{abilities:?}"
        );
    }
}

#[tokio::test]
async fn a_save_the_store_refuses_fails_and_keeps_the_old_file() {
    let w = World::with(
        SimStore::with_abilities(Abilities::all().without(Ability::AtomicWrites)),
        SimStore::new(),
        |_| {},
    );
    put(&w.sa, "keep.txt", "the old text");
    let opened = stamp(&w, "keep.txt").await;
    // The connection dies three pieces into the upload.
    w.sa.inject(Fault::transient().on(Op::Write).when(When::Mid(3)).once());

    let mut save = w
        .ops
        .begin_save(w.a, "keep.txt", Some(&opened), SaveMode::IfUnchanged, None)
        .await
        .unwrap();
    let content = long_text(6);
    let mut failure = None;
    for chunk in content.chunks(MB) {
        if let Err(error) = save.write(chunk.to_vec()).await {
            failure = Some(error);
            break;
        }
    }
    let error = match failure {
        Some(error) => error,
        None => save.commit().await.unwrap_err(),
    };
    assert_eq!(error.kind, ErrorKind::Unreachable, "{error:?}");
    assert_eq!(error.location, Some(w.a));
    assert_eq!(
        files(&w.sa).into_iter().collect::<Vec<_>>(),
        [("keep.txt".to_owned(), "the old text".into())],
        "the old file is whole and the partial one is gone"
    );

    // The editor still has the text: saving again works.
    let mut again = w
        .ops
        .begin_save(w.a, "keep.txt", Some(&opened), SaveMode::IfUnchanged, None)
        .await
        .unwrap();
    send(&mut again, &content, MB).await;
    assert!(matches!(
        again.commit().await.unwrap(),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(files(&w.sa)["keep.txt"], content);
}

#[tokio::test]
async fn what_cannot_be_saved_is_refused_before_anything_is_sent() {
    let w = World::new();
    put(&w.sa, "folder/inside.txt", "x");
    // A folder has the name.
    let error = w
        .ops
        .begin_save(w.a, "folder", None, SaveMode::Overwrite, None)
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Conflict);
    // A path that is not one.
    assert!(
        w.ops
            .begin_save(w.a, "../escape", None, SaveMode::Overwrite, None)
            .await
            .is_err()
    );
    // A piece too long to be called a piece.
    let mut save = w
        .ops
        .begin_save(w.a, "big.bin", None, SaveMode::Overwrite, None)
        .await
        .unwrap();
    let error = save.write(vec![0; SAVE_PIECE_LIMIT + 1]).await.unwrap_err();
    assert_eq!(error.code, "unsupported.too_large");
    // A promised size that the pieces do not add up to.
    let mut short = w
        .ops
        .begin_save(w.a, "short.bin", None, SaveMode::Overwrite, Some(10))
        .await
        .unwrap();
    short.write(b"four".to_vec()).await.unwrap();
    let error = short.commit().await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Corrupt, "{error:?}");
    assert!(!files(&w.sa).contains_key("short.bin"));
}

/// Every file below a folder.
fn all(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                found.push(
                    path.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn nothing_is_written_to_app_storage_while_a_save_streams() {
    // Real files, so that "no file on the device" is looked for on a disk:
    // the location's own folder gets the file, and the app's folders (the
    // working copies, the caches) get nothing at any moment.
    let dir = tempfile::tempdir().unwrap();
    let (root, app) = (dir.path().join("location"), dir.path().join("app"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("long.txt"), "old").unwrap();
    let db = Db::open_in_memory().unwrap();
    let location = db
        .create_location(&LocationSpec::device("A", "a"), 1)
        .unwrap()
        .id;
    let stores = Arc::new(StoreMap::new());
    let store = Arc::new(DeviceStore::new(&root)) as Arc<dyn Store>;
    stores.insert(location, Arc::clone(&store));
    let ops = Ops::new(db, stores, Config::new(&app));

    let opened = FileStamp::of(&store.stat(&p("long.txt")).await.unwrap());
    let content = long_text(4);
    let mut save = ops
        .begin_save(
            location,
            "long.txt",
            Some(&opened),
            SaveMode::IfUnchanged,
            None,
        )
        .await
        .unwrap();
    for chunk in content.chunks(MB) {
        save.write(chunk.to_vec()).await.unwrap();
        assert_eq!(all(&app), Vec::<String>::new(), "app storage stays empty");
        assert_eq!(
            std::fs::read_to_string(root.join("long.txt")).unwrap(),
            "old"
        );
    }
    assert!(matches!(
        save.commit().await.unwrap(),
        SaveOutcome::Saved(_)
    ));
    assert_eq!(all(&app), Vec::<String>::new());
    assert_eq!(std::fs::read(root.join("long.txt")).unwrap(), content);
    assert_eq!(all(&root), ["long.txt"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_given_up_at_any_moment_leaves_no_temporary_file_on_a_real_disk() {
    // The device store creates its file on another thread. A save given
    // up while that is still on its way must not have the file appear
    // afterwards, when nobody is left to remove it.
    let dir = tempfile::tempdir().unwrap();
    let (root, app) = (dir.path().join("location"), dir.path().join("app"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("keep.txt"), "old").unwrap();
    let db = Db::open_in_memory().unwrap();
    let location = db
        .create_location(&LocationSpec::device("A", "a"), 1)
        .unwrap()
        .id;
    let stores = Arc::new(StoreMap::new());
    let store = Arc::new(DeviceStore::new(&root)) as Arc<dyn Store>;
    stores.insert(location, Arc::clone(&store));
    let ops = Ops::new(db, stores, Config::new(&app));

    for round in 0..300_u32 {
        let mut save = ops
            .begin_save(location, "keep.txt", None, SaveMode::Overwrite, None)
            .await
            .unwrap();
        // Given up at once, after a yield, or after a piece: three
        // different moments in the life of the write underneath.
        match round % 3 {
            0 => {}
            1 => tokio::task::yield_now().await,
            _ => save.write(b"new".to_vec()).await.unwrap(),
        }
        if round % 2 == 0 {
            save.abort();
        } else {
            drop(save);
        }
    }
    // Whatever was still on its way has landed by the time the store
    // answers every call queued behind it.
    let mut left = all(&root);
    for _ in 0..400 {
        if left == ["keep.txt"] {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        left = all(&root);
    }
    assert_eq!(left, ["keep.txt"]);
    assert_eq!(
        std::fs::read_to_string(root.join("keep.txt")).unwrap(),
        "old"
    );
}
