//! What is particular to Drive (SPEC §8.5), against the fake.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::drive::{DriveKind, UploadStatus, duplicate_names, needs_sign_in};
use ferry_store::{
    Body, ByteRange, Change, EntryKind, Error, ErrorKind, Reason, Store, StoreExt, Timestamp,
    WriteOptions, bytes_stream,
};
use futures_util::StreamExt;

use crate::fake::{DOCUMENT, Fault, ROOT_ID};
use crate::{CLIENT_ID, Rig, p, pattern, test_config};

fn names(entries: &[ferry_store::Entry]) -> BTreeSet<String> {
    entries.iter().map(|e| e.name().to_owned()).collect()
}

/// A body in small chunks that cannot be produced twice.
fn one_shot(data: &[u8], chunk: usize) -> Body {
    let chunks: Vec<Bytes> = data.chunks(chunk).map(Bytes::copy_from_slice).collect();
    Body::from_stream(bytes_stream(chunks))
}

// ----- Listing -----

#[tokio::test]
async fn a_listing_follows_every_page_and_asks_only_for_what_it_reads() {
    let rig = Rig::with(test_config().with_page_size(3)).await;
    for i in 0..8 {
        rig.fake
            .add(ROOT_ID, &format!("f{i}.txt"), "text/plain", b"x");
    }
    rig.fake.clear_log();
    let listed = rig.drive.list_all(&p("")).await.unwrap();
    assert_eq!(listed.len(), 8);
    let pages: Vec<_> = rig
        .fake
        .log()
        .into_iter()
        .filter(|l| l.method == "GET" && l.path == "/drive/v3/files")
        .collect();
    assert_eq!(pages.len(), 3, "8 files at 3 a page");
    for page in &pages {
        assert_eq!(page.query("pageSize"), Some("3"));
        assert_eq!(
            page.query("q").unwrap(),
            format!("'{ROOT_ID}' in parents and trashed = false")
        );
        let fields = page.query("fields").unwrap();
        assert!(fields.starts_with("nextPageToken,"), "{fields}");
        assert!(fields.contains("md5Checksum") && fields.contains("headRevisionId"));
        assert!(!fields.contains('*'), "never the whole record");
        assert!(page.header("authorization").unwrap().starts_with("Bearer "));
    }
    assert!(pages[0].query("pageToken").is_none());
    assert!(pages[1].query("pageToken").is_some());
}

#[tokio::test]
async fn nothing_is_fetched_until_a_listing_is_polled() {
    let rig = Rig::new().await;
    rig.fake.add(ROOT_ID, "a", "text/plain", b"x");
    // Resolve the root once so only the listing itself is counted.
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.clear_log();
    let listing = rig.drive.list(&p("")).await.unwrap();
    assert_eq!(rig.fake.count("GET", "/drive/v3/files"), 0);
    drop(listing);
    assert_eq!(rig.fake.count("GET", "/drive/v3/files"), 0);
}

#[tokio::test]
async fn a_walk_lists_many_folders_per_request_parents_first() {
    let rig = Rig::with(test_config().with_walk_batch(10)).await;
    for d in 0..6 {
        let dir = rig.fake.add_folder(ROOT_ID, &format!("d{d}"));
        for f in 0..3 {
            rig.fake.add(&dir, &format!("f{f}"), "text/plain", b"x");
        }
        let sub = rig.fake.add_folder(&dir, "sub");
        rig.fake.add(&sub, "deep", "text/plain", b"y");
    }
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.clear_log();
    let walked = rig.drive.walk_all(&p("")).await.unwrap();
    assert_eq!(walked.len(), 6 + 18 + 6 + 6);
    // The root, then its six folders in one request, then their six.
    assert_eq!(rig.fake.count("GET", "/drive/v3/files"), 3);
    let mut seen = BTreeSet::new();
    for entry in &walked {
        if let Some(parent) = entry.path.parent() {
            assert!(
                parent.is_root() || seen.contains(&parent),
                "{:?} came before its folder",
                entry.path
            );
        }
        seen.insert(entry.path.clone());
    }
    // Everything the walk saw is remembered: a stat two folders down now
    // costs one request, not three.
    rig.fake.clear_log();
    rig.drive.stat(&p("d3/sub/deep")).await.unwrap();
    assert_eq!(rig.fake.log().len(), 1);
}

#[tokio::test]
async fn a_walk_that_gets_nothing_for_several_folders_asks_each_again() {
    let rig = Rig::new().await;
    for d in 0..4 {
        let dir = rig.fake.add_folder(ROOT_ID, &format!("d{d}"));
        rig.fake.add(&dir, "f", "text/plain", b"x");
    }
    rig.fake.lock().break_multi_parent_search = true;
    let walked = rig.drive.walk_all(&p("")).await.unwrap();
    assert_eq!(walked.iter().filter(|e| e.is_file()).count(), 4);
}

// ----- Names -----

#[tokio::test]
async fn of_two_files_with_one_name_the_newest_is_the_path() {
    let rig = Rig::new().await;
    let old = rig
        .fake
        .add(ROOT_ID, "report.pdf", "application/pdf", b"old words");
    let new = rig
        .fake
        .add(ROOT_ID, "report.pdf", "application/pdf", b"new words!");
    let older = rig
        .fake
        .add(ROOT_ID, "report.pdf", "application/pdf", b"oldest");
    rig.fake.set_modified(&old, 1_700_000_100_000);
    rig.fake.set_modified(&new, 1_700_000_200_000);
    rig.fake.set_modified(&older, 1_700_000_000_000);
    rig.fake.add(ROOT_ID, "single.txt", "text/plain", b"one");

    // A listing shows one entry per name: the one the path means.
    let listed = rig.drive.list_all(&p("")).await.unwrap();
    assert_eq!(listed.len(), 2);
    let report = listed.iter().find(|e| e.name() == "report.pdf").unwrap();
    assert_eq!(report.store_id.as_ref().unwrap().as_str(), new);
    assert_eq!(report.size, Some(10));
    // stat, read and walk agree with it.
    assert_eq!(
        rig.drive.stat(&p("report.pdf")).await.unwrap().store_id,
        report.store_id
    );
    assert_eq!(
        rig.drive.read_all(&p("report.pdf")).await.unwrap(),
        "new words!"
    );
    assert_eq!(rig.drive.walk_all(&p("")).await.unwrap().len(), 2);

    // Browse shows all three, the others marked, so sync can report them.
    let items = rig.drive.list_items(&p("")).await.unwrap();
    assert_eq!(items.len(), 4);
    let reports: Vec<_> = items.iter().filter(|i| i.name == "report.pdf").collect();
    assert_eq!(
        reports
            .iter()
            .map(|i| (i.id.as_str(), i.shadowed))
            .collect::<Vec<_>>(),
        [
            (new.as_str(), false),
            (old.as_str(), true),
            (older.as_str(), true)
        ]
    );
    assert_eq!(
        duplicate_names(&items).into_iter().collect::<Vec<_>>(),
        [("report.pdf".to_owned(), 3)]
    );

    // A write replaces the one the path means and leaves the others be.
    rig.drive
        .write_bytes(&p("report.pdf"), Bytes::from_static(b"rewritten"))
        .await
        .unwrap();
    assert_eq!(rig.fake.file(&new).unwrap().content, b"rewritten");
    assert_eq!(rig.fake.file(&old).unwrap().content, b"old words");
    assert_eq!(rig.fake.named("report.pdf").len(), 3, "no fourth copy");

    // Deleting it trashes that one; the next newest is then the path.
    rig.drive.delete(&p("report.pdf")).await.unwrap();
    assert!(rig.fake.file(&new).unwrap().trashed);
    assert_eq!(
        rig.drive.read_all(&p("report.pdf")).await.unwrap(),
        "old words"
    );
    rig.assert_nothing_destroyed();
}

#[tokio::test]
async fn of_two_folders_with_one_name_the_oldest_is_the_path_whatever_is_added() {
    let rig = Rig::new().await;
    let first = rig.fake.add_folder(ROOT_ID, "Photos");
    let second = rig.fake.add_folder(ROOT_ID, "Photos");
    rig.fake.set_created(&first, 1_600_000_000_000);
    rig.fake.set_created(&second, 1_650_000_000_000);
    rig.fake.add(&first, "in-first.jpg", "image/jpeg", b"1");
    // Adding to the second makes it the most recently modified. A "newest
    // wins" rule would now flip the path to the other tree.
    rig.fake.add(&second, "in-second.jpg", "image/jpeg", b"2");

    let listed = rig.drive.list_all(&p("Photos")).await.unwrap();
    assert_eq!(names(&listed), BTreeSet::from(["in-first.jpg".to_owned()]));
    let walked = rig.drive.walk_all(&p("")).await.unwrap();
    assert_eq!(
        walked.len(),
        2,
        "the second tree is not descended into: {walked:?}"
    );
    // A write into Photos goes to the same folder.
    rig.drive
        .write_bytes(&p("Photos/new.jpg"), Bytes::from_static(b"3"))
        .await
        .unwrap();
    assert_eq!(
        rig.fake.named("new.jpg")[0].parent.as_deref(),
        Some(first.as_str())
    );
    // A folder beats a file of the same name.
    let both = rig
        .fake
        .add(ROOT_ID, "Photos", "text/plain", b"a file called Photos");
    rig.fake.set_modified(&both, 1_900_000_000_000);
    assert_eq!(
        rig.drive.stat(&p("Photos")).await.unwrap().kind,
        EntryKind::Folder
    );
}

#[tokio::test]
async fn google_documents_are_listed_and_have_no_bytes() {
    let rig = Rig::new().await;
    let doc = rig.fake.add(ROOT_ID, "Plan", DOCUMENT, b"");
    let listed = rig.drive.list_all(&p("")).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, EntryKind::Other);
    assert_eq!(
        (
            listed[0].size,
            listed[0].hash.clone(),
            listed[0].version.clone()
        ),
        (None, None, None)
    );
    assert_eq!(listed[0].store_id.as_ref().unwrap().as_str(), doc);

    let read = rig
        .drive
        .read(&p("Plan"), None)
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(read.kind(), ErrorKind::Unsupported);
    assert_eq!(read.path(), Some(&p("Plan")));
    // No request for the bytes was even made.
    assert_eq!(rig.fake.count("GET", &format!("/drive/v3/files/{doc}")), 0);

    // Browse gets the address that opens it.
    let items = rig.drive.list_items(&p("")).await.unwrap();
    assert_eq!(items[0].kind, DriveKind::GoogleDocument);
    assert!(items[0].web_link.as_deref().unwrap().contains(&doc));

    // A file of the same name is not blocked by it, does not replace it,
    // and is what the path means from then on.
    rig.drive
        .write_bytes(&p("Plan"), Bytes::from_static(b"a real file"))
        .await
        .unwrap();
    assert_eq!(rig.fake.named("Plan").len(), 2);
    assert!(!rig.fake.file(&doc).unwrap().trashed);
    let entry = rig.drive.stat(&p("Plan")).await.unwrap();
    assert_eq!((entry.kind, entry.size), (EntryKind::File, Some(11)));
    let items = rig.drive.list_items(&p("")).await.unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| (i.kind, i.shadowed))
            .collect::<Vec<_>>(),
        [(DriveKind::File, false), (DriveKind::GoogleDocument, true)]
    );
}

/// They have no content, but they have a name and a place.
#[tokio::test]
async fn google_documents_and_shortcuts_are_renamed_and_deleted() {
    let rig = Rig::new().await;
    let target = rig.fake.add_folder(ROOT_ID, "Real");
    rig.fake.add(ROOT_ID, "Plan", DOCUMENT, b"");
    rig.fake.add_shortcut(ROOT_ID, "Pointer", &target);
    for (from, to) in [("Plan", "Plan 2"), ("Pointer", "Pointer 2")] {
        let before = rig.drive.stat(&p(from)).await.unwrap();
        let after = rig.drive.rename(&p(from), &p(to)).await.unwrap();
        assert_eq!(after.store_id, before.store_id);
        assert_eq!(after.kind, before.kind);
        rig.drive.delete(&p(to)).await.unwrap();
        assert!(rig.drive.try_stat(&p(to)).await.unwrap().is_none());
    }
    assert!(rig.drive.stat(&p("Real")).await.is_ok(), "never followed");
    rig.assert_nothing_destroyed();
}

#[tokio::test]
async fn shortcuts_are_links_and_are_never_followed() {
    let rig = Rig::new().await;
    let target = rig.fake.add_folder(ROOT_ID, "Real");
    rig.fake.add(&target, "inside.txt", "text/plain", b"x");
    rig.fake.add_shortcut(ROOT_ID, "Pointer", &target);
    let entry = rig.drive.stat(&p("Pointer")).await.unwrap();
    assert_eq!((entry.kind, entry.size), (EntryKind::Link, None));
    let read = rig
        .drive
        .read(&p("Pointer"), None)
        .await
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        (read.kind(), read.reason()),
        (ErrorKind::Unsupported, Some(Reason::IsALink))
    );
    // Nothing is below a link.
    assert_eq!(
        rig.drive
            .stat(&p("Pointer/inside.txt"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    let walked = rig.drive.walk_all(&p("")).await.unwrap();
    assert_eq!(
        walked.len(),
        3,
        "the link is reported and not descended into"
    );
    let items = rig.drive.list_items(&p("")).await.unwrap();
    let pointer = items.iter().find(|i| i.name == "Pointer").unwrap();
    assert_eq!(pointer.shortcut_target.as_deref(), Some(target.as_str()));
}

/// What the apps offer on these two (SPEC §8.5) works though neither has
/// any content: a new name, and Drive's trash.
#[tokio::test]
async fn a_google_document_and_a_shortcut_are_renamed_and_deleted_like_files() {
    let rig = Rig::new().await;
    let doc = rig.fake.add(ROOT_ID, "Plan", DOCUMENT, b"");
    let target = rig.fake.add_folder(ROOT_ID, "Real");
    let shortcut = rig.fake.add_shortcut(ROOT_ID, "Pointer", &target);
    for (id, from, to, kind) in [
        (&doc, "Plan", "Harbour plan", EntryKind::Other),
        (&shortcut, "Pointer", "To Real", EntryKind::Link),
    ] {
        let renamed = rig.drive.rename(&p(from), &p(to)).await.unwrap();
        assert_eq!((renamed.path, renamed.kind), (p(to), kind));
        assert_eq!(rig.fake.file(id).unwrap().name, to);
        rig.drive.delete(&p(to)).await.unwrap();
        assert!(rig.fake.file(id).unwrap().trashed);
    }
    assert!(
        !rig.fake.file(&target).unwrap().trashed,
        "a shortcut's target stays"
    );
}

#[tokio::test]
async fn a_name_a_path_cannot_say_is_reported_and_never_rewritten() {
    let rig = Rig::new().await;
    let slash = rig
        .fake
        .add(ROOT_ID, "2026/12 notes.txt", "text/plain", b"x");
    let dots = rig.fake.add_folder(ROOT_ID, "..");
    rig.fake.add(ROOT_ID, "fine.txt", "text/plain", b"y");
    let listed = rig.drive.list_all(&p("")).await.unwrap();
    assert_eq!(names(&listed), BTreeSet::from(["fine.txt".to_owned()]));
    assert_eq!(rig.drive.walk_all(&p("")).await.unwrap().len(), 1);
    let items = rig.drive.list_items(&p("")).await.unwrap();
    assert_eq!(items.len(), 3);
    for id in [&slash, &dots] {
        let item = items.iter().find(|i| &i.id == id).unwrap();
        assert!(item.entry.is_none(), "{} has no path", item.name);
    }
    assert_eq!(rig.fake.file(&slash).unwrap().name, "2026/12 notes.txt");
    // A folder holding only such an item is not empty, and is not trashed.
    let holder = rig.fake.add_folder(ROOT_ID, "holder");
    rig.fake.add(&holder, "a/b", "text/plain", b"z");
    assert!(rig.drive.list_all(&p("holder")).await.unwrap().is_empty());
    let refused = rig.drive.delete(&p("holder")).await.unwrap_err();
    assert_eq!(refused.reason(), Some(Reason::FolderNotEmpty));
}

#[tokio::test]
async fn names_match_exactly_though_drives_search_does_not() {
    let rig = Rig::new().await;
    rig.fake.add(ROOT_ID, "Report.TXT", "text/plain", b"upper");
    // The fake, like Drive, answers a search for `report.txt` with
    // `Report.TXT`. The path must not.
    assert!(!rig.drive.exists(&p("report.txt")).await.unwrap());
    rig.drive
        .write_bytes(&p("report.txt"), Bytes::from_static(b"lower"))
        .await
        .unwrap();
    assert_eq!(rig.drive.read_all(&p("Report.TXT")).await.unwrap(), "upper");
    assert_eq!(rig.drive.read_all(&p("report.txt")).await.unwrap(), "lower");
    // Quotes and backslashes in a name survive the search string.
    let odd = p("it's a \\ name's.txt");
    rig.drive
        .write_bytes(&odd, Bytes::from_static(b"odd"))
        .await
        .unwrap();
    assert_eq!(rig.drive.read_all(&odd).await.unwrap(), "odd");
    assert_eq!(rig.fake.named("it's a \\ name's.txt").len(), 1);
}

// ----- Changing things -----

#[tokio::test]
async fn deleting_moves_to_drives_trash_and_nothing_else() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("dir/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    let id = rig.fake.named("a.txt")[0].id.clone();
    rig.fake.clear_log();
    rig.drive.delete(&p("dir/a.txt")).await.unwrap();
    let after = rig.fake.file(&id).unwrap();
    assert!(after.trashed, "still there, in the trash");
    assert_eq!(after.content, b"a");
    assert_eq!(rig.fake.count("DELETE", "/"), 0);
    assert_eq!(rig.fake.count("PATCH", &format!("/drive/v3/files/{id}")), 1);
    assert!(!rig.drive.exists(&p("dir/a.txt")).await.unwrap());

    // Only the owner can trash a file: reported, and left alone.
    rig.drive
        .write_bytes(&p("dir/theirs.txt"), Bytes::from_static(b"t"))
        .await
        .unwrap();
    let theirs = rig.fake.named("theirs.txt")[0].id.clone();
    rig.fake.set_owned(&theirs, false);
    let refused = rig.drive.delete(&p("dir/theirs.txt")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission);
    assert_eq!(refused.path(), Some(&p("dir/theirs.txt")));
    assert!(!refused.is_retryable());
    assert!(!rig.fake.file(&theirs).unwrap().trashed);
    let items = rig.drive.list_items(&p("dir")).await.unwrap();
    assert!(!items[0].can_trash);

    // A whole folder goes to the trash in one request, when asked to.
    rig.drive
        .write_bytes(&p("old/x/1"), Bytes::from_static(b"1"))
        .await
        .unwrap();
    rig.drive
        .write_bytes(&p("old/2"), Bytes::from_static(b"2"))
        .await
        .unwrap();
    assert_eq!(
        rig.drive.delete(&p("old")).await.unwrap_err().reason(),
        Some(Reason::FolderNotEmpty)
    );
    rig.fake.clear_log();
    rig.drive.trash(&p("old")).await.unwrap();
    assert_eq!(rig.fake.count("PATCH", "/drive/v3/files/"), 1);
    assert!(!rig.drive.exists(&p("old")).await.unwrap());
    assert!(!rig.drive.exists(&p("old/2")).await.unwrap());
    assert_eq!(
        rig.drive.trash(&p("")).await.unwrap_err().kind(),
        ErrorKind::Unsupported
    );
    rig.assert_nothing_destroyed();
}

#[tokio::test]
async fn a_move_and_rename_is_one_request_and_keeps_the_id() {
    let rig = Rig::new().await;
    let written = rig
        .drive
        .write_bytes(&p("in/draft.txt"), Bytes::from_static(b"words"))
        .await
        .unwrap();
    rig.drive.create_dir(&p("out")).await.unwrap();
    rig.fake.clear_log();
    let moved = rig
        .drive
        .rename(&p("in/draft.txt"), &p("out/final.txt"))
        .await
        .unwrap();
    assert_eq!(moved.store_id, written.store_id);
    assert_eq!(moved.version, written.version, "the content did not change");
    assert_eq!(moved.path, p("out/final.txt"));
    let patches: Vec<_> = rig
        .fake
        .log()
        .into_iter()
        .filter(|l| l.method == "PATCH")
        .collect();
    assert_eq!(patches.len(), 1, "one files.update");
    assert!(patches[0].query("addParents").is_some());
    assert!(patches[0].query("removeParents").is_some());
    assert_eq!(rig.fake.count("POST", "/"), 0, "nothing uploaded or copied");
    assert_eq!(
        rig.drive.read_all(&p("out/final.txt")).await.unwrap(),
        "words"
    );

    // A rename in place sends no parents at all.
    rig.fake.clear_log();
    rig.drive
        .rename(&p("out/final.txt"), &p("out/done.txt"))
        .await
        .unwrap();
    let patch = rig
        .fake
        .log()
        .into_iter()
        .find(|l| l.method == "PATCH")
        .unwrap();
    assert!(patch.query("addParents").is_none() && patch.query("removeParents").is_none());

    // A folder moves with everything in it, and what was remembered about
    // its old path is forgotten.
    rig.drive
        .write_bytes(&p("out/deep/er/f"), Bytes::from_static(b"f"))
        .await
        .unwrap();
    rig.drive
        .rename(&p("out"), &p("archive/2026"))
        .await
        .unwrap();
    assert_eq!(
        rig.drive
            .read_all(&p("archive/2026/deep/er/f"))
            .await
            .unwrap(),
        "f"
    );
    assert!(!rig.drive.exists(&p("out/deep/er/f")).await.unwrap());
    assert!(!rig.drive.exists(&p("out")).await.unwrap());
}

#[tokio::test]
async fn a_copy_is_made_by_drive_and_keeps_the_time() {
    let rig = Rig::new().await;
    let when = Timestamp::from_millis(1_650_000_000_123);
    let source = rig
        .drive
        .write(
            &p("a.bin"),
            Body::from("content"),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();
    assert_eq!(source.modified, Some(when));
    rig.fake.clear_log();
    let copy = rig
        .drive
        .copy(&p("a.bin"), &p("copies/b.bin"))
        .await
        .unwrap();
    assert_eq!(rig.fake.count("POST", "/copy"), 1);
    assert!(
        rig.fake
            .log()
            .iter()
            .all(|l| l.query("alt") != Some("media")),
        "not downloaded"
    );
    assert_eq!(copy.modified, Some(when));
    assert_ne!(copy.store_id, source.store_id);
    assert_eq!(copy.hash, source.hash);
    assert_eq!(
        rig.drive.read_all(&p("copies/b.bin")).await.unwrap(),
        "content"
    );
}

#[tokio::test]
async fn times_are_set_to_the_millisecond_on_upload_and_after() {
    let rig = Rig::new().await;
    let when = Timestamp::from_millis(1_234_567_890_123);
    let entry = rig
        .drive
        .write(
            &p("t.txt"),
            Body::from("x"),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();
    assert_eq!(entry.modified, Some(when));
    let id = entry.store_id.unwrap();
    assert_eq!(
        rig.fake.file(id.as_str()).unwrap().modified_ms,
        1_234_567_890_123
    );
    // Replacing it with a time sets that time too.
    let later = Timestamp::from_millis(1_300_000_000_001);
    let again = rig
        .drive
        .write(
            &p("t.txt"),
            Body::from("yy"),
            WriteOptions::new().modified(later),
        )
        .await
        .unwrap();
    assert_eq!((again.modified, again.size), (Some(later), Some(2)));
    assert_eq!(again.store_id.unwrap(), id, "the same file, new content");
    let touched = rig.drive.set_modified(&p("t.txt"), when).await.unwrap();
    assert_eq!(touched.modified, Some(when));
    assert_eq!(
        touched.version, again.version,
        "a new time is not new content"
    );
    // Folders take a time as well.
    rig.drive.create_dir(&p("d")).await.unwrap();
    assert_eq!(
        rig.drive
            .set_modified(&p("d"), when)
            .await
            .unwrap()
            .modified,
        Some(when)
    );
}

#[tokio::test]
async fn a_new_file_is_given_a_type_drive_can_preview() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("IMG_0001.JPG"), Bytes::from_static(b"jpeg"))
        .await
        .unwrap();
    rig.drive
        .write_bytes(&p("Makefile"), Bytes::from_static(b"all:"))
        .await
        .unwrap();
    assert_eq!(rig.fake.named("IMG_0001.JPG")[0].mime, "image/jpeg");
    assert_eq!(
        rig.fake.named("Makefile")[0].mime,
        "application/octet-stream"
    );
}

#[tokio::test]
async fn writes_into_one_new_folder_make_one_folder() {
    let rig = Rig::new().await;
    let writes = (0..12).map(|i| {
        let drive = rig.drive.clone();
        async move {
            drive
                .write_bytes(
                    &p(&format!("fresh/nested/f{}.txt", i % 6)),
                    Bytes::from(format!("{i}")),
                )
                .await
        }
    });
    for result in futures_util::future::join_all(writes).await {
        result.unwrap();
    }
    assert_eq!(rig.fake.named("fresh").len(), 1);
    assert_eq!(rig.fake.named("nested").len(), 1);
    for i in 0..6 {
        assert_eq!(
            rig.fake.named(&format!("f{i}.txt")).len(),
            1,
            "two writers, one file"
        );
    }
}

// ----- Reading -----

#[tokio::test]
async fn ranges_are_asked_of_drive_and_cut_here_if_drive_ignores_them() {
    let rig = Rig::new().await;
    let data = pattern(10_000);
    rig.drive
        .write_bytes(&p("r.bin"), Bytes::from(data.clone()))
        .await
        .unwrap();
    rig.fake.clear_log();
    let part = rig
        .drive
        .read_range(&p("r.bin"), ByteRange::new(100, 50))
        .await
        .unwrap();
    assert_eq!(part, &data[100..150]);
    let download = rig
        .fake
        .log()
        .into_iter()
        .find(|l| l.query("alt") == Some("media"))
        .unwrap();
    assert_eq!(download.header("range"), Some("bytes=100-149"));
    let tail = rig
        .drive
        .read_range(&p("r.bin"), ByteRange::from_offset(9_990))
        .await
        .unwrap();
    assert_eq!(tail, &data[9_990..]);
    // Past the end, and nothing at all: no bytes, no error.
    assert!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::new(10_000, 5))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::new(99_999, 5))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::new(5, 0))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::new(9_999, 500))
            .await
            .unwrap(),
        &data[9_999..]
    );

    rig.fake.lock().ignore_range = true;
    assert_eq!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::new(100, 50))
            .await
            .unwrap(),
        &data[100..150]
    );
    assert_eq!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::from_offset(9_000))
            .await
            .unwrap(),
        &data[9_000..]
    );
    assert!(
        rig.drive
            .read_range(&p("r.bin"), ByteRange::from_offset(10_000))
            .await
            .unwrap()
            .is_empty()
    );
}

// ----- Uploads -----

#[tokio::test]
async fn a_small_file_goes_in_one_request() {
    let rig = Rig::new().await;
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.clear_log();
    let entry = rig
        .drive
        .write_bytes(&p("small.txt"), Bytes::from_static(b"hello world"))
        .await
        .unwrap();
    let uploads: Vec<_> = rig
        .fake
        .log()
        .into_iter()
        .filter(|l| l.path.starts_with("/upload/"))
        .collect();
    assert_eq!(uploads.len(), 1);
    assert_eq!(uploads[0].method, "POST");
    assert_eq!(uploads[0].query("uploadType"), Some("multipart"));
    assert!(
        uploads[0]
            .header("content-type")
            .unwrap()
            .starts_with("multipart/related; boundary=")
    );
    // Drive's MD5 is the entry's hash, with no read (SPEC §8.5).
    assert_eq!(
        entry.hash.unwrap().to_hex(),
        "5eb63bbbe01eeed093cb22bb8f5acdc3"
    );
    // Replacing it is a PATCH to the same file.
    rig.fake.clear_log();
    rig.drive
        .write_bytes(&p("small.txt"), Bytes::from_static(b"bye"))
        .await
        .unwrap();
    let upload = rig
        .fake
        .log()
        .into_iter()
        .find(|l| l.path.starts_with("/upload/"))
        .unwrap();
    assert_eq!(upload.method, "PATCH");
    assert_eq!(rig.fake.named("small.txt").len(), 1);
}

#[tokio::test]
async fn a_large_file_goes_in_pieces_of_a_multiple_of_256_kib() {
    let rig = Rig::new().await;
    let data = pattern(700_000);
    rig.fake.clear_log();
    let entry = rig
        .drive
        .write(
            &p("big.bin"),
            Body::from(data.clone()),
            WriteOptions::new().expect_size(700_000),
        )
        .await
        .unwrap();
    assert_eq!(entry.size, Some(700_000));
    assert_eq!(rig.fake.named("big.bin")[0].content, data);
    let log = rig.fake.log();
    let open = log
        .iter()
        .find(|l| l.query("uploadType") == Some("resumable"))
        .unwrap();
    assert_eq!(open.header("x-upload-content-length"), Some("700000"));
    let ranges: Vec<&str> = log
        .iter()
        .filter(|l| l.method == "PUT")
        .map(|l| l.header("content-range").unwrap())
        .collect();
    assert_eq!(
        ranges,
        [
            "bytes 0-262143/700000",
            "bytes 262144-524287/700000",
            "bytes 524288-699999/700000"
        ]
    );
}

#[tokio::test]
async fn a_stream_of_unknown_length_uploads_without_knowing_its_size() {
    let rig = Rig::new().await;
    // Exactly two pieces: the end falls on a piece boundary, which is
    // where an off-by-one would lose or repeat a byte.
    for len in [
        0_usize, 1, 99_999, 100_000, 100_001, 262_144, 524_288, 524_289, 600_000,
    ] {
        let data = pattern(len);
        let path = p(&format!("unsized-{len}.bin"));
        let entry = rig
            .drive
            .write(&path, one_shot(&data, 7_919), WriteOptions::new())
            .await
            .unwrap();
        assert_eq!(entry.size, Some(len as u64), "{len}");
        assert_eq!(rig.drive.read_all(&path).await.unwrap(), data, "{len}");
    }
    let log = rig.fake.log();
    assert!(
        log.iter()
            .any(|l| l.header("content-range") == Some("bytes 0-262143/*"))
    );
    // An end on a piece boundary is seen by looking one bite ahead, so
    // the last piece says so itself.
    assert!(
        log.iter()
            .any(|l| l.header("content-range") == Some("bytes 262144-524287/524288"))
    );
}

#[tokio::test]
async fn a_piece_that_half_arrives_is_resumed_from_where_drive_got_to() {
    let rig = Rig::new().await;
    let data = pattern(700_000);
    // Drive keeps 100,000 bytes of the first piece and then fails.
    rig.fake.clear_log();
    let drive = rig.drive.clone();
    rig.fake.inject(Fault::PartialPiece { keep: 100_000 });
    let entry = drive
        .write(
            &p("resumed.bin"),
            one_shot(&data, 50_000),
            WriteOptions::new().expect_size(700_000),
        )
        .await
        .unwrap();
    assert_eq!(entry.size, Some(700_000));
    assert_eq!(
        rig.fake.named("resumed.bin")[0].content,
        data,
        "not a byte lost or repeated"
    );
    let ranges: Vec<String> = rig
        .fake
        .log()
        .iter()
        .filter(|l| l.method == "PUT")
        .map(|l| l.header("content-range").unwrap().to_owned())
        .collect();
    assert_eq!(
        ranges,
        [
            "bytes 0-262143/700000",      // kept in part, then 503
            "bytes */700000",             // how much do you have?
            "bytes 100000-362143/700000", // from there, another full piece
            "bytes 362144-624287/700000",
            "bytes 624288-699999/700000",
        ]
    );
    // The body could only be read once, and was: the upload was resumed,
    // not restarted.
    assert_eq!(rig.fake.count("POST", "/upload/"), 1);
}

#[tokio::test]
async fn a_dropped_connection_mid_piece_is_resumed_too() {
    for keep in [0_u64, 4_096, 262_144] {
        let rig = Rig::new().await;
        let data = pattern(600_000);
        rig.fake.inject(Fault::DroppedPiece { keep });
        let entry = rig
            .drive
            .write(
                &p("dropped.bin"),
                one_shot(&data, 30_000),
                WriteOptions::new().expect_size(600_000),
            )
            .await
            .unwrap();
        assert_eq!(entry.size, Some(600_000), "keep {keep}");
        assert_eq!(
            rig.fake.named("dropped.bin")[0].content,
            data,
            "keep {keep}"
        );
        assert_eq!(
            rig.fake.count("POST", "/upload/"),
            1,
            "one session, keep {keep}"
        );
        assert!(
            rig.fake
                .log()
                .iter()
                .any(|l| l.header("content-range") == Some("bytes */600000"))
        );
    }
}

#[tokio::test]
async fn an_upload_that_keeps_failing_gives_up_and_leaves_no_file() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("kept.bin"), Bytes::from(pattern(300_000)))
        .await
        .unwrap();
    let before = rig.fake.named("kept.bin")[0].clone();
    for _ in 0..12 {
        rig.fake.inject(Fault::Status {
            method: "PUT",
            path: "/upload/session/",
            status: 503,
            reason: "backendError",
            retry_after: None,
        });
    }
    let failed = rig
        .drive
        .write(
            &p("kept.bin"),
            one_shot(&pattern(600_000), 30_000),
            WriteOptions::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Unreachable, "waiting, not failed");
    assert!(failed.is_retryable());
    assert_eq!(failed.path(), Some(&p("kept.bin")));
    // Atomic: the old content is whole.
    assert_eq!(rig.fake.file(&before.id).unwrap().content, before.content);
    assert_eq!(rig.fake.named("kept.bin").len(), 1);
}

#[tokio::test]
async fn an_expired_session_starts_the_write_again_when_it_can() {
    let rig = Rig::new().await;
    let data = pattern(600_000);
    // Bare, the error says so and is retryable.
    rig.fake.inject(Fault::SessionGone);
    let gone = rig
        .drive
        .write(&p("s.bin"), Body::from(data.clone()), WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(gone.kind(), ErrorKind::Unreachable);
    assert!(gone.is_retryable());
    assert!(rig.fake.named("s.bin").is_empty());
    // Inside the layers, a body that can be produced again is sent again.
    let opened = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&opened);
    let chunks: Vec<Bytes> = data.chunks(40_000).map(Bytes::copy_from_slice).collect();
    let body = Body::restartable(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        bytes_stream(chunks.clone())
    })
    .with_size(600_000);
    rig.fake.inject(Fault::SessionGone);
    let entry = rig
        .stacked()
        .write(&p("s.bin"), body, WriteOptions::new())
        .await
        .unwrap();
    assert_eq!(entry.size, Some(600_000));
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    assert_eq!(rig.fake.named("s.bin")[0].content, data);
}

#[tokio::test]
async fn a_body_of_the_wrong_size_never_becomes_a_file() {
    let rig = Rig::new().await;
    for (said, real) in [
        (600_000_u64, 599_999_usize),
        (600_000, 600_001),
        (600_000, 300_000),
        (50_000, 49_999),
        (50_000, 50_001),
        (0, 1),
        (300_000, 0),
    ] {
        let path = p("wrong.bin");
        let failed = rig
            .drive
            .write(
                &path,
                one_shot(&pattern(real), 10_000),
                WriteOptions::new().expect_size(said),
            )
            .await
            .unwrap_err();
        assert_eq!(
            (failed.kind(), failed.reason()),
            (ErrorKind::Corrupt, Some(Reason::SizeMismatch)),
            "{said} {real}"
        );
        assert!(
            rig.fake.named("wrong.bin").is_empty(),
            "said {said}, was {real}"
        );
    }
    // A source that fails part-way is passed on as it is.
    let broken = Body::from_stream(futures_util::stream::iter([
        Ok(Bytes::from(pattern(300_000))),
        Err(Error::unreachable("the source went away")),
    ]));
    let failed = rig
        .drive
        .write(
            &p("wrong.bin"),
            broken,
            WriteOptions::new().expect_size(600_000),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.kind(), ErrorKind::Unreachable);
    assert!(failed.message().contains("the source went away"));
    assert!(rig.fake.named("wrong.bin").is_empty());
}

/// ARCHITECTURE §9.4, through the storage interface and its layers: the
/// two requests a system transfer is handed for Drive, each carried out
/// here the way the system would.
#[tokio::test]
async fn direct_requests_move_a_file_each_way_without_the_store() {
    use ferry_store::{Direct, layer};
    let rig = Rig::new().await;
    let stacked = layer::stack(Arc::new(rig.drive.clone()), &layer::LayerConfig::drive());
    let data = pattern(70_000);
    let when = Timestamp::from_millis(1_700_000_000_000);

    let up = stacked
        .direct_request(
            &p("bg/up.bin"),
            Direct::Upload {
                size: 70_000,
                modified: Some(when),
            },
        )
        .await
        .unwrap();
    assert_eq!(up.method, "PUT");
    assert!(!format!("{up:?}").contains("session-"), "{up:?}");
    assert!(
        !up.headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("authorization")),
        "the address is the permission: no token leaves with it"
    );
    assert!(rig.drive.try_stat(&p("bg/up.bin")).await.unwrap().is_none());
    let mut request = reqwest::Client::new().put(&up.url);
    for (name, value) in &up.headers {
        request = request.header(name, value);
    }
    let answer = request.body(data.clone()).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    let arrived = rig.drive.stat(&p("bg/up.bin")).await.unwrap();
    assert_eq!(arrived.size, Some(70_000));
    assert_eq!(arrived.modified, Some(when));

    let down = stacked
        .direct_request(&p("bg/up.bin"), Direct::Download)
        .await
        .unwrap();
    assert_eq!(down.method, "GET");
    assert!(!format!("{down:?}").contains("Bearer"), "{down:?}");
    let mut request = reqwest::Client::new().get(&down.url);
    for (name, value) in &down.headers {
        request = request.header(name, value);
    }
    let answer = request.send().await.unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.bytes().await.unwrap(), data);

    // What is not there, and what is not a plain file.
    assert_eq!(
        stacked
            .direct_request(&p("bg/absent.bin"), Direct::Download)
            .await
            .unwrap_err()
            .kind(),
        ferry_store::ErrorKind::NotFound
    );
    assert!(
        stacked
            .direct_request(&p("bg"), Direct::Download)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_session_can_be_opened_for_the_system_to_finish() {
    // ARCHITECTURE §9.4: iOS uploads to the session's address while the
    // app is suspended; the core asks afterwards whether it arrived.
    let rig = Rig::new().await;
    let data = pattern(300_000);
    let when = Timestamp::from_millis(1_700_000_000_000);
    let session = rig
        .drive
        .open_upload(&p("bg/photo.heic"), 300_000, Some(when))
        .await
        .unwrap();
    assert!(
        !format!("{session:?}").contains("session-"),
        "the address is not printed"
    );
    assert_eq!(
        rig.drive
            .upload_status(&session, Some(300_000))
            .await
            .unwrap(),
        UploadStatus::Incomplete { received: 0 }
    );
    // The system's part: a plain PUT of the whole file to the address.
    let answer = reqwest::Client::new()
        .put(session.address())
        .header("Content-Range", "bytes 0-299999/300000")
        .body(data.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    let UploadStatus::Complete { file_id } = rig
        .drive
        .upload_status(&session, Some(300_000))
        .await
        .unwrap()
    else {
        panic!("the upload should be complete");
    };
    let entry = rig.drive.stat(&p("bg/photo.heic")).await.unwrap();
    assert_eq!(entry.store_id.unwrap().as_str(), file_id);
    assert_eq!((entry.size, entry.modified), (Some(300_000), Some(when)));
    assert_eq!(rig.fake.file(&file_id).unwrap().mime, "image/heic");
}

// ----- Tokens -----

#[tokio::test]
async fn a_refused_token_is_replaced_and_the_request_sent_again() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    assert_eq!(
        rig.fake.lock().token_refreshes,
        1,
        "one token serves many requests"
    );
    rig.fake.expire_access_tokens();
    rig.fake.clear_log();
    assert_eq!(rig.drive.read_all(&p("a.txt")).await.unwrap(), "a");
    assert_eq!(rig.fake.lock().token_refreshes, 2);
    let log = rig.fake.log();
    // 401, the refresh, then the same request again and on with the work.
    assert_eq!(log[0].path, "/drive/v3/files");
    assert_eq!(log[1].path, "/token");
    assert_eq!(
        (log[2].path.as_str(), &log[2].query),
        ("/drive/v3/files", &log[0].query)
    );
    assert_ne!(
        log[0].header("authorization"),
        log[2].header("authorization")
    );

    // The same in the middle of an upload in pieces.
    let data = pattern(600_000);
    rig.fake.expire_access_tokens();
    rig.drive
        .write(&p("b.bin"), one_shot(&data, 50_000), WriteOptions::new())
        .await
        .unwrap();
    assert_eq!(rig.fake.named("b.bin")[0].content, data);
}

#[tokio::test]
async fn many_requests_at_once_share_one_refresh() {
    let rig = Rig::new().await;
    for i in 0..8 {
        rig.fake.add(ROOT_ID, &format!("f{i}"), "text/plain", b"x");
    }
    let stats = (0..8).map(|i| {
        let drive = rig.drive.clone();
        async move { drive.stat(&p(&format!("f{i}"))).await }
    });
    for result in futures_util::future::join_all(stats).await {
        result.unwrap();
    }
    assert_eq!(rig.fake.lock().token_refreshes, 1);
}

#[tokio::test]
async fn a_revoked_grant_is_an_auth_error_that_asks_for_sign_in() {
    let rig = Rig::new().await;
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.revoke_grant();
    let refused = rig.drive.stat(&p("anything")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth);
    assert!(!refused.is_retryable() && needs_sign_in(&refused));
    assert!(
        !refused.to_string().contains("fake-refresh-token"),
        "{refused}"
    );
    // The layers do not spin on it.
    rig.fake.clear_log();
    let refused = rig.stacked().stat(&p("anything")).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth);
    assert_eq!(rig.fake.count("POST", "/token"), 1);
    // The refresh token is the user's to remove, not the backend's.
    assert!(rig.tokens.peek().is_some());
    // A connection that never signed in says so without asking Google.
    rig.fake.clear_log();
    rig.drive.connection().authorizer().sign_out().await.ok();
    rig.fake.clear_log();
    let unsigned = rig.drive.stat(&p("")).await.unwrap_err();
    assert_eq!(unsigned.kind(), ErrorKind::Auth);
    assert!(rig.fake.log().is_empty());
}

#[tokio::test]
async fn signing_out_revokes_at_google_and_forgets_here() {
    let rig = Rig::new().await;
    rig.drive.stat(&p("")).await.unwrap();
    rig.drive
        .connection()
        .authorizer()
        .sign_out()
        .await
        .unwrap();
    assert_eq!(rig.fake.lock().revoked, ["1//fake-refresh-token"]);
    assert!(rig.tokens.peek().is_none());
    assert_eq!(
        rig.drive.stat(&p("")).await.unwrap_err().kind(),
        ErrorKind::Auth
    );
}

// ----- Limits and failures -----

#[tokio::test]
async fn slow_down_is_quota_and_the_retry_layer_waits_as_long_as_drive_asks() {
    let rig = Rig::new().await;
    rig.fake.add(ROOT_ID, "a", "text/plain", b"x");
    rig.drive.stat(&p("")).await.unwrap();

    // Bare: the kind, the flag and the wait.
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/drive/v3/files",
        status: 429,
        reason: "rateLimitExceeded",
        retry_after: Some(1),
    });
    let limited = rig.drive.stat(&p("a")).await.unwrap_err();
    assert_eq!(limited.kind(), ErrorKind::Quota);
    assert!(limited.is_retryable());
    assert_eq!(limited.retry_after(), Some(Duration::from_secs(1)));
    assert_eq!(limited.path(), Some(&p("a")));

    // Drive's older way of saying the same: a 403 with a reason.
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/drive/v3/files",
        status: 403,
        reason: "userRateLimitExceeded",
        retry_after: None,
    });
    let limited = rig.drive.stat(&p("a")).await.unwrap_err();
    assert_eq!(limited.kind(), ErrorKind::Quota);
    assert!(limited.is_retryable());

    // Inside the layers: backed off, for at least what Drive asked, then
    // answered. The caller never sees the limit.
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/drive/v3/files",
        status: 429,
        reason: "rateLimitExceeded",
        retry_after: Some(1),
    });
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/drive/v3/files",
        status: 403,
        reason: "userRateLimitExceeded",
        retry_after: None,
    });
    rig.fake.clear_log();
    let started = Instant::now();
    let entry = rig.stacked().stat(&p("a")).await.unwrap();
    assert_eq!(entry.size, Some(1));
    assert!(
        started.elapsed() >= Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(rig.fake.count("GET", "/drive/v3/files"), 3);
}

#[tokio::test]
async fn a_full_drive_is_quota_that_is_not_retried() {
    let rig = Rig::new().await;
    rig.fake.inject(Fault::Status {
        method: "POST",
        path: "/upload/",
        status: 403,
        reason: "storageQuotaExceeded",
        retry_after: None,
    });
    rig.fake.clear_log();
    let full = rig
        .stacked()
        .write(&p("f.txt"), Body::from("x"), WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(full.kind(), ErrorKind::Quota);
    assert!(!full.is_retryable());
    assert_eq!(rig.fake.count("POST", "/upload/"), 1, "sent once");
}

#[tokio::test]
async fn a_failing_server_is_unreachable_and_is_tried_again() {
    let rig = Rig::new().await;
    rig.fake.add(ROOT_ID, "a", "text/plain", b"x");
    rig.drive.stat(&p("")).await.unwrap();
    for status in [500, 502, 503, 504] {
        rig.fake.inject(Fault::Status {
            method: "GET",
            path: "/drive/v3/files",
            status,
            reason: "backendError",
            retry_after: None,
        });
        let down = rig
            .drive
            .list(&p(""))
            .await
            .unwrap()
            .next()
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(down.kind(), ErrorKind::Unreachable, "{status}");
        assert!(down.is_retryable() && down.kind().is_waiting());
    }
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/drive/v3/files",
        status: 503,
        reason: "backendError",
        retry_after: None,
    });
    assert_eq!(rig.stacked().read_all(&p("a")).await.unwrap(), "x");
}

#[tokio::test]
async fn a_server_that_is_not_there_is_unreachable() {
    use ferry_store::backend::drive::oauth::{Endpoints, MemoryTokenStore, OAuthConfig};
    use ferry_store::backend::drive::{DriveConnection, DriveStore};

    let rig = Rig::new().await;
    // Sign-in answers; Drive itself is a port nothing listens on.
    let dead = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let connection = DriveConnection::builder(
        OAuthConfig::new(CLIENT_ID).with_endpoints(Endpoints::under(&rig.server.uri())),
        Arc::new(MemoryTokenStore::with_token("1//fake-refresh-token")),
    )
    .base_urls(
        format!("{dead}/drive/v3"),
        format!("{dead}/upload/drive/v3"),
    )
    .build()
    .unwrap();
    let drive = DriveStore::new(connection, test_config());
    let gone = drive.stat(&p("a")).await.unwrap_err();
    assert_eq!(gone.kind(), ErrorKind::Unreachable);
    assert!(gone.is_retryable() && gone.kind().is_waiting());
    assert_eq!(gone.path(), Some(&p("a")));
    assert!(
        !gone.to_string().contains("127.0.0.1"),
        "no address in the message: {gone}"
    );

    // And when sign-in itself cannot be reached, that is unreachable too,
    // never "sign in again".
    let connection = DriveConnection::builder(
        OAuthConfig::new(CLIENT_ID).with_endpoints(Endpoints::under(&dead)),
        Arc::new(MemoryTokenStore::with_token("1//fake-refresh-token")),
    )
    .build()
    .unwrap();
    let offline = DriveStore::new(connection, test_config())
        .stat(&p("a"))
        .await
        .unwrap_err();
    assert_eq!(offline.kind(), ErrorKind::Unreachable);
    assert!(!needs_sign_in(&offline));
}

// ----- Space -----

#[tokio::test]
async fn usage_comes_from_about() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("a"), Bytes::from(vec![0_u8; 1_000]))
        .await
        .unwrap();
    let usage = rig.drive.usage().await.unwrap();
    let total = 15 * 1024 * 1024 * 1024;
    assert_eq!(
        (usage.used, usage.total, usage.available),
        (Some(1_000), Some(total), Some(total - 1_000))
    );
    let account = rig.drive.account().await.unwrap();
    assert_eq!(account.email.as_deref(), Some("tester@example.com"));
    // An account with no limit has no total and nothing "available".
    rig.fake.lock().quota_limit = None;
    let usage = rig.drive.usage().await.unwrap();
    assert_eq!(
        (usage.used, usage.total, usage.available),
        (Some(1_000), None, None)
    );
    // An account over its limit still reports used ≤ total.
    rig.fake.lock().quota_limit = Some(10);
    let usage = rig.drive.usage().await.unwrap();
    assert_eq!(
        (usage.used, usage.total, usage.available),
        (Some(10), Some(10), Some(0))
    );
}

// ----- The change feed -----

async fn drain(store: &dyn Store, cursor: &mut ferry_store::ChangeCursor) -> Vec<Change> {
    let mut all = Vec::new();
    loop {
        let page = store.changes(Some(cursor)).await.unwrap();
        assert!(!page.reset);
        all.extend(page.changes);
        *cursor = page.cursor;
        if !page.more {
            return all;
        }
    }
}

#[tokio::test]
async fn the_change_feed_reports_what_others_did() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("docs/a.txt"), Bytes::from_static(b"a"))
        .await
        .unwrap();
    rig.drive
        .write_bytes(&p("docs/b.txt"), Bytes::from_static(b"b"))
        .await
        .unwrap();
    rig.drive
        .write_bytes(&p("docs/c.txt"), Bytes::from_static(b"c"))
        .await
        .unwrap();
    let a = rig.fake.named("a.txt")[0].id.clone();
    let b = rig.fake.named("b.txt")[0].id.clone();
    let c = rig.fake.named("c.txt")[0].id.clone();
    let docs = rig.fake.named("docs")[0].id.clone();
    let first = rig.drive.changes(None).await.unwrap();
    assert!(first.changes.is_empty() && !first.more && !first.reset);
    let mut cursor = first.cursor;
    assert!(drain(&rig.drive, &mut cursor).await.is_empty());

    // Someone else: adds a file, renames one, trashes one, deletes one for
    // good, all in Drive's own apps.
    let added = rig.fake.add(&docs, "new.txt", "text/plain", b"new");
    rig.fake.rename(&a, "a-renamed.txt", None);
    rig.fake.trash(&b);
    rig.fake.purge(&c);

    let changes = drain(&rig.drive, &mut cursor).await;
    let upserted: Vec<(String, String)> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Upserted(entry) => Some((
                entry.path.to_string(),
                entry.store_id.as_ref().unwrap().as_str().to_owned(),
            )),
            _ => None,
        })
        .collect();
    let removed: Vec<(String, String)> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Removed { path, store_id } => Some((
                path.to_string(),
                store_id.as_ref().unwrap().as_str().to_owned(),
            )),
            _ => None,
        })
        .collect();
    assert!(
        upserted.contains(&("docs/new.txt".to_owned(), added.clone())),
        "{changes:?}"
    );
    // A rename is the old path gone and the same ID at the new one, which
    // is how the engine pairs them (SPEC §6.4).
    assert!(
        upserted.contains(&("docs/a-renamed.txt".to_owned(), a.clone())),
        "{changes:?}"
    );
    assert!(
        removed.contains(&("docs/a.txt".to_owned(), a.clone())),
        "{changes:?}"
    );
    assert!(
        removed.contains(&("docs/b.txt".to_owned(), b.clone())),
        "{changes:?}"
    );
    // Deleted for good: Drive names only the ID; the store saw it earlier
    // and so knows where it was.
    assert!(
        removed.contains(&("docs/c.txt".to_owned(), c.clone())),
        "{changes:?}"
    );
    assert!(
        drain(&rig.drive, &mut cursor).await.is_empty(),
        "a quiet feed is empty"
    );
}

/// SPEC §6.23: Drive names a deleted item by its ID and nothing else. A
/// store that listed the item knows where it was. One that never did
/// (the app was started since) cannot, and passes the ID on: whoever
/// keeps a listing finds the path. Saying nothing would be a deletion
/// nobody ever hears of.
#[tokio::test]
async fn the_change_feed_names_by_id_what_went_before_this_store_saw_it() {
    let rig = Rig::new().await;
    let inside = rig.drive.subfolder(&p("Synced")).await.unwrap();
    let synced = rig.fake.named("Synced")[0].id.clone();
    let elsewhere = rig.fake.add_folder(ROOT_ID, "Elsewhere");
    // Three files this store has never listed.
    let purged = rig.fake.add(&synced, "purged.txt", "text/plain", b"1");
    let moved_out = rig.fake.add(&synced, "moved-out.txt", "text/plain", b"2");
    let trashed = rig.fake.add(&synced, "trashed.txt", "text/plain", b"3");
    let mut cursor = inside.changes(None).await.unwrap().cursor;

    rig.fake.purge(&purged);
    rig.fake
        .rename(&moved_out, "moved-out.txt", Some(&elsewhere));
    rig.fake.trash(&trashed);

    let changes = drain(&inside, &mut cursor).await;
    let gone: BTreeSet<String> = changes
        .iter()
        .filter_map(|change| match change {
            Change::Gone { store_id } => Some(store_id.as_str().to_owned()),
            _ => None,
        })
        .collect();
    assert!(gone.contains(&purged), "deleted for good: {changes:?}");
    assert!(
        gone.contains(&moved_out),
        "moved out of the location: {changes:?}"
    );
    // In Drive's trash the item still says where it is, so the path is
    // known without having listed it.
    assert!(
        changes.iter().any(|change| matches!(
            change,
            Change::Removed { path, store_id }
                if path == &p("trashed.txt") && store_id.as_ref().is_some_and(|id| id.as_str() == trashed)
        )),
        "{changes:?}"
    );
    assert!(
        !changes
            .iter()
            .any(|change| matches!(change, Change::Upserted(_))),
        "{changes:?}"
    );
}

#[tokio::test]
async fn the_change_feed_is_paged_and_filtered_to_the_location() {
    let rig = Rig::with(test_config().with_page_size(2)).await;
    let inside = rig.drive.subfolder(&p("Synced")).await.unwrap();
    let synced = rig.fake.named("Synced")[0].id.clone();
    let first = inside.changes(None).await.unwrap();
    let mut cursor = first.cursor;

    // Five changes inside, in a folder this store has never listed, and
    // three elsewhere in the account.
    let deep = rig.fake.add_folder(&synced, "deep");
    let deeper = rig.fake.add_folder(&deep, "er");
    for i in 0..3 {
        rig.fake
            .add(&deeper, &format!("in{i}.txt"), "text/plain", b"i");
    }
    let elsewhere = rig.fake.add_folder(ROOT_ID, "Elsewhere");
    rig.fake.add(&elsewhere, "out.txt", "text/plain", b"o");
    rig.fake.add(ROOT_ID, "top.txt", "text/plain", b"t");

    let mut pages = 0;
    let mut outside = 0;
    let mut paths = BTreeSet::new();
    loop {
        let page = inside.changes(Some(&cursor)).await.unwrap();
        pages += 1;
        for change in &page.changes {
            match change {
                Change::Upserted(entry) => {
                    paths.insert(entry.path.to_string());
                }
                // What changed elsewhere in the account has no path
                // here. Its ID is passed on, in case it was here before
                // (SPEC §6.23); to a listing that never held it, that
                // says nothing.
                Change::Gone { .. } => outside += 1,
                other => panic!("{other:?}"),
            }
        }
        cursor = page.cursor;
        if !page.more {
            break;
        }
    }
    assert_eq!(pages, 4, "eight changes at two a page");
    assert_eq!(outside, 3, "the three changes elsewhere");
    assert_eq!(
        paths.into_iter().collect::<Vec<_>>(),
        [
            "deep",
            "deep/er",
            "deep/er/in0.txt",
            "deep/er/in1.txt",
            "deep/er/in2.txt"
        ]
    );
    // A cursor Drive does not know is answered with "scan in full".
    let lost = inside
        .changes(Some(&ferry_store::ChangeCursor::new("not-a-token")))
        .await
        .unwrap();
    assert!(lost.reset && lost.changes.is_empty());
    assert!(
        inside
            .changes(Some(&lost.cursor))
            .await
            .unwrap()
            .changes
            .is_empty()
    );
}

#[tokio::test]
async fn a_change_to_a_duplicate_reports_what_the_path_now_means() {
    let rig = Rig::new().await;
    let old = rig.fake.add(ROOT_ID, "n.txt", "text/plain", b"old");
    let new = rig.fake.add(ROOT_ID, "n.txt", "text/plain", b"newer");
    rig.fake.set_modified(&old, 1_700_000_000_000);
    rig.fake.set_modified(&new, 1_700_000_500_000);
    rig.drive.list_all(&p("")).await.unwrap();
    let mut cursor = rig.drive.changes(None).await.unwrap().cursor;
    // The newest goes to the trash: the path is not gone, it now means the
    // other file.
    rig.fake.trash(&new);
    let changes = drain(&rig.drive, &mut cursor).await;
    assert_eq!(changes.len(), 1, "{changes:?}");
    let Change::Upserted(entry) = &changes[0] else {
        panic!("{changes:?}")
    };
    assert_eq!(entry.store_id.as_ref().unwrap().as_str(), old);
    assert_eq!(entry.size, Some(3));
}

#[tokio::test]
async fn a_folder_renamed_elsewhere_is_noticed_through_the_feed() {
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("Old Name/f.txt"), Bytes::from_static(b"f"))
        .await
        .unwrap();
    let folder = rig.fake.named("Old Name")[0].id.clone();
    let mut cursor = rig.drive.changes(None).await.unwrap().cursor;
    rig.fake.rename(&folder, "New Name", None);
    // Until told otherwise the store may still answer from memory...
    let changes = drain(&rig.drive, &mut cursor).await;
    let paths: BTreeSet<String> = changes
        .iter()
        .filter_map(|c| c.path().map(ToString::to_string))
        .collect();
    assert_eq!(
        paths,
        BTreeSet::from(["New Name".to_owned(), "Old Name".to_owned()])
    );
    // ...and after the feed it does not.
    assert!(!rig.drive.exists(&p("Old Name/f.txt")).await.unwrap());
    assert_eq!(rig.drive.read_all(&p("New Name/f.txt")).await.unwrap(), "f");
}

#[tokio::test]
async fn folder_memory_saves_requests_and_expires() {
    // Remembered: with the default five minutes, a stat three folders down
    // is one request.
    let rig = Rig::new().await;
    rig.drive
        .write_bytes(&p("a/b/c/f.txt"), Bytes::from_static(b"f"))
        .await
        .unwrap();
    rig.fake.clear_log();
    rig.drive.stat(&p("a/b/c/f.txt")).await.unwrap();
    assert_eq!(
        rig.fake.log().len(),
        1,
        "the folders are remembered; the file is asked for"
    );

    // Expired: someone renames a folder on the way, and once the memory is
    // older than its limit the truth is found. (No assertion depends on
    // being quick, so a busy machine cannot fail this.)
    let rig = Rig::with(test_config().with_folder_cache(Duration::from_millis(100))).await;
    rig.drive
        .write_bytes(&p("a/b/c/f.txt"), Bytes::from_static(b"f"))
        .await
        .unwrap();
    let b = rig.fake.named("b")[0].id.clone();
    rig.fake.rename(&b, "B2", None);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(!rig.drive.exists(&p("a/b/c/f.txt")).await.unwrap());
    assert!(rig.drive.exists(&p("a/B2/c/f.txt")).await.unwrap());
}

// ----- Drive's own thumbnails (SPEC §9.6) -----

/// The first bytes of a JPEG, and enough after them to tell two apart.
fn jpeg(mark: u8, len: usize) -> Vec<u8> {
    let mut picture = vec![0xFF, 0xD8, 0xFF, 0xE0, mark];
    picture.resize(len.max(5), mark);
    picture
}

#[tokio::test]
async fn drives_own_picture_of_a_file_is_fetched_at_the_size_asked_for() {
    let rig = Rig::new().await;
    let id = rig
        .fake
        .add(ROOT_ID, "holiday.jpg", "image/jpeg", &pattern(900_000));
    rig.fake.set_thumbnail(&id, &jpeg(7, 4_000));
    assert!(rig.drive.abilities().thumbnails, "Drive says it has them");
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.clear_log();

    let picture = rig
        .drive
        .thumbnail(&p("holiday.jpg"), 256)
        .await
        .unwrap()
        .expect("Drive drew one");
    assert_eq!(picture.extension, "jpg");
    assert_eq!(&picture.bytes[..], &jpeg(7, 4_000)[..]);

    let log = rig.fake.log();
    // The link is asked for by name, for this file alone, and then
    // followed once at the size wanted with the account's token.
    let asked = log
        .iter()
        .find(|l| l.path == format!("/drive/v3/files/{id}"))
        .expect("files.get");
    assert_eq!(asked.query("fields"), Some("hasThumbnail,thumbnailLink"));
    let fetched: Vec<_> = log
        .iter()
        .filter(|l| l.path.starts_with("/thumb/"))
        .collect();
    assert_eq!(fetched.len(), 1, "{log:?}");
    assert_eq!(fetched[0].path, format!("/thumb/{id}=s256"));
    assert!(
        fetched[0]
            .header("authorization")
            .unwrap()
            .starts_with("Bearer ")
    );
    // The file itself was never downloaded for it.
    assert!(
        log.iter().all(|l| l.query("alt") != Some("media")),
        "{log:?}"
    );

    // The large size is the same link at another size.
    rig.fake.clear_log();
    rig.drive.thumbnail(&p("holiday.jpg"), 1024).await.unwrap();
    assert_eq!(rig.fake.count("GET", &format!("/thumb/{id}=s1024")), 1);
}

#[tokio::test]
async fn a_listing_never_asks_for_thumbnail_links() {
    let rig = Rig::new().await;
    let id = rig.fake.add(ROOT_ID, "a.jpg", "image/jpeg", b"x");
    rig.fake.set_thumbnail(&id, &jpeg(1, 100));
    rig.fake.clear_log();
    rig.drive.list_all(&p("")).await.unwrap();
    rig.drive.stat(&p("a.jpg")).await.unwrap();
    for request in rig.fake.log() {
        let fields = request.query("fields").unwrap_or_default();
        assert!(!fields.contains("thumbnail"), "{request:?}");
        assert!(!request.path.starts_with("/thumb/"), "{request:?}");
    }
}

#[tokio::test]
async fn a_file_drive_drew_nothing_for_has_no_thumbnail_and_that_is_not_an_error() {
    let rig = Rig::new().await;
    rig.fake
        .add(ROOT_ID, "notes.bin", "application/octet-stream", b"x");
    rig.fake.add_folder(ROOT_ID, "Pictures");
    let target = rig.fake.add(ROOT_ID, "real.jpg", "image/jpeg", b"x");
    rig.fake.set_thumbnail(&target, &jpeg(2, 64));
    rig.fake.add_shortcut(ROOT_ID, "link.jpg", &target);
    rig.drive.stat(&p("")).await.unwrap();
    rig.fake.clear_log();

    assert_eq!(
        rig.drive.thumbnail(&p("notes.bin"), 256).await.unwrap(),
        None
    );
    assert_eq!(rig.fake.count("GET", "/thumb/"), 0, "no link, no fetch");
    // A folder and a shortcut are not even asked about.
    rig.fake.clear_log();
    assert_eq!(
        rig.drive.thumbnail(&p("Pictures"), 256).await.unwrap(),
        None
    );
    assert_eq!(
        rig.drive.thumbnail(&p("link.jpg"), 256).await.unwrap(),
        None
    );
    assert!(
        rig.fake
            .log()
            .iter()
            .all(|l| l.query("fields") != Some("hasThumbnail,thumbnailLink")),
        "{:?}",
        rig.fake.log()
    );
    // What is not there is not there.
    let missing = rig.drive.thumbnail(&p("gone.jpg"), 256).await.unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

#[tokio::test]
async fn a_google_document_has_drives_picture_though_it_has_no_bytes() {
    let rig = Rig::new().await;
    let id = rig.fake.add(ROOT_ID, "Plan", DOCUMENT, b"");
    rig.fake.set_thumbnail(&id, &jpeg(3, 300));
    let listed = rig.drive.list_all(&p("")).await.unwrap();
    let name = listed[0].name().to_owned();
    let picture = rig.drive.thumbnail(&p(&name), 256).await.unwrap();
    assert_eq!(picture.map(|p| p.bytes.len()), Some(300));
}

#[tokio::test]
async fn what_comes_back_must_be_a_small_picture_or_it_is_nothing() {
    let rig = Rig::new().await;
    // Larger than a thumbnail may be: that is the picture itself.
    let big = rig.fake.add(ROOT_ID, "big.jpg", "image/jpeg", b"x");
    rig.fake.set_thumbnail(&big, &jpeg(4, 1024 * 1024 + 1));
    assert_eq!(rig.drive.thumbnail(&p("big.jpg"), 256).await.unwrap(), None);
    // A page of words with a success status.
    let page = rig.fake.add(ROOT_ID, "page.jpg", "image/jpeg", b"x");
    rig.fake
        .set_thumbnail(&page, b"<html>Sign in to continue</html>");
    assert_eq!(
        rig.drive.thumbnail(&p("page.jpg"), 256).await.unwrap(),
        None
    );
    // A link that has expired: the fake has no picture behind it.
    let stale = rig.fake.add(ROOT_ID, "stale.jpg", "image/jpeg", b"x");
    let link = format!("{}/thumb/nothing-here=s220", rig.server.uri());
    rig.fake.lock().thumbnail_links.insert(stale, link);
    assert_eq!(
        rig.drive.thumbnail(&p("stale.jpg"), 256).await.unwrap(),
        None
    );
    // Exactly at the limit is still a thumbnail.
    let edge = rig.fake.add(ROOT_ID, "edge.jpg", "image/jpeg", b"x");
    rig.fake.set_thumbnail(&edge, &jpeg(5, 1024 * 1024));
    assert!(
        rig.drive
            .thumbnail(&p("edge.jpg"), 256)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn the_accounts_token_is_never_sent_where_a_link_says_to() {
    let rig = Rig::new().await;
    // Somewhere that is neither the API's own address nor Google's.
    let elsewhere = crate::own_server().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_raw(jpeg(9, 50), "image/jpeg"))
        .mount(&elsewhere)
        .await;
    let id = rig.fake.add(ROOT_ID, "a.jpg", "image/jpeg", b"x");
    rig.fake
        .lock()
        .thumbnail_links
        .insert(id, format!("{}/steal=s220", elsewhere.uri()));
    // Not HTTPS and not trusted: it is not asked at all.
    assert_eq!(rig.drive.thumbnail(&p("a.jpg"), 256).await.unwrap(), None);
    let received = elsewhere.received_requests().await.unwrap();
    assert!(received.is_empty(), "{received:?}");
    // Nor is a link that is no address.
    let other = rig.fake.add(ROOT_ID, "b.jpg", "image/jpeg", b"x");
    rig.fake
        .lock()
        .thumbnail_links
        .insert(other, "not an address".to_owned());
    assert_eq!(rig.drive.thumbnail(&p("b.jpg"), 256).await.unwrap(), None);
}

#[tokio::test]
async fn a_thumbnail_goes_through_the_layers_like_any_request() {
    let rig = Rig::new().await;
    let id = rig.fake.add(ROOT_ID, "a.jpg", "image/jpeg", b"x");
    rig.fake.set_thumbnail(&id, &jpeg(6, 500));
    let stacked = rig.stacked();
    assert!(stacked.abilities().thumbnails, "the layers pass it on");
    // A server that stumbles once is asked again by the retry layer.
    rig.fake.inject(Fault::Status {
        method: "GET",
        path: "/thumb/",
        status: 503,
        reason: "backendError",
        retry_after: None,
    });
    let picture = stacked.thumbnail(&p("a.jpg"), 256).await.unwrap().unwrap();
    assert_eq!(picture.bytes.len(), 500);
    assert_eq!(rig.fake.count("GET", "/thumb/"), 2);
    // Dropping the call abandons it: nothing is owed afterwards.
    let path = p("a.jpg");
    drop(stacked.thumbnail(&path, 256));
    assert!(stacked.thumbnail(&p("a.jpg"), 256).await.unwrap().is_some());
}
