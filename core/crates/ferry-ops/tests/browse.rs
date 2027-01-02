//! Browse: listing, sorting, the cache, view settings, the overlay,
//! recents and favourites, opening and saving, and the immediate
//! operations.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use ferry_db::{FolderView, SortKey, ViewKind};
use ferry_ops::{
    ErrorKind, FileStamp, ItemKind, ItemRef, ListMode, ListRequest, Mark, OpsEvent, Overlay,
    OverlayEntry, Placeholder, SaveMode, SaveOutcome, SortSpec,
};
use ferry_store::backend::sim::{Fault, Op, SimStore};
use ferry_store::{Abilities, Ability, CancelToken, Timestamp};

fn names(listing: &ferry_ops::Listing) -> Vec<&str> {
    listing
        .items
        .iter()
        .map(|item| item.name.as_str())
        .collect()
}

fn sort(key: SortKey, descending: bool, folders_first: bool) -> SortSpec {
    SortSpec {
        key,
        descending,
        folders_first,
    }
}

fn folder(w: &World) {
    w.sa.put_at(
        &p("d/File 10.txt"),
        "ten ten ten",
        Timestamp::from_millis(3_000),
    )
    .unwrap();
    w.sa.put_at(&p("d/file 2.TXT"), "two", Timestamp::from_millis(9_000))
        .unwrap();
    w.sa.put_at(&p("d/Éclair.pdf"), "eclair!", Timestamp::from_millis(5_000))
        .unwrap();
    w.sa.put_at(&p("d/apple.md"), "a", Timestamp::from_millis(7_000))
        .unwrap();
    w.sa.put_at(&p("d/.hidden"), "h", Timestamp::from_millis(1_000))
        .unwrap();
    w.sa.mkdir(&p("d/zebra")).unwrap();
    w.sa.mkdir(&p("d/Alpha")).unwrap();
}

#[tokio::test]
async fn names_sort_the_way_people_read_them() {
    let w = World::new();
    folder(&w);
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "d").hidden(false))
        .await
        .unwrap();
    // Folders first; numbers by value; case and accents do not matter.
    assert_eq!(
        names(&listing),
        [
            "Alpha",
            "zebra",
            "apple.md",
            "Éclair.pdf",
            "file 2.TXT",
            "File 10.txt"
        ]
    );
    assert_eq!((listing.total, listing.hidden_count), (6, 1));
    assert!(!listing.from_cache);
    assert_eq!(listing.items[4].extension, "txt");
    assert_eq!(listing.items[0].kind, ItemKind::Folder);
}

#[tokio::test]
async fn every_sort_order_and_direction() {
    let w = World::new();
    folder(&w);
    let (ops, a) = (&w.ops, w.a);
    let list = |spec| async move {
        let listing = ops
            .list(ListRequest::new(a, "d").sorted(spec).hidden(false))
            .await
            .unwrap();
        listing
            .items
            .into_iter()
            .map(|item| item.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        list(sort(SortKey::Name, true, false)).await,
        [
            "zebra",
            "File 10.txt",
            "file 2.TXT",
            "Éclair.pdf",
            "apple.md",
            "Alpha"
        ]
    );
    assert_eq!(
        list(sort(SortKey::Size, true, true)).await[2..],
        ["File 10.txt", "Éclair.pdf", "file 2.TXT", "apple.md"]
    );
    assert_eq!(
        list(sort(SortKey::Date, false, true)).await[2..],
        ["File 10.txt", "Éclair.pdf", "apple.md", "file 2.TXT"]
    );
    assert_eq!(
        list(sort(SortKey::Kind, false, true)).await[2..],
        ["apple.md", "Éclair.pdf", "file 2.TXT", "File 10.txt"]
    );
    // Folders stay first whatever the direction.
    assert_eq!(
        list(sort(SortKey::Date, true, true)).await[..2],
        ["Alpha", "zebra"]
    );
}

#[tokio::test]
async fn hidden_files_follow_the_switch() {
    let w = World::new();
    folder(&w);
    // Shown unless switched off (SPEC §17.4), and marked so they can be
    // drawn dimmed.
    let shown = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert_eq!((shown.total, shown.hidden_count), (7, 0));
    assert!(
        shown
            .items
            .iter()
            .any(|item| item.name == ".hidden" && item.hidden)
    );
    // The location's switch is remembered and inherited by its folders.
    w.ops.set_show_hidden(w.a, false).unwrap();
    let without = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert_eq!((without.total, without.hidden_count), (6, 1));
    assert!(!w.ops.view(w.a, "d").unwrap().show_hidden);
    assert!(
        w.ops.view(w.b, "").unwrap().show_hidden,
        "another location keeps its own"
    );
}

#[tokio::test]
async fn a_folder_remembers_its_view_and_a_new_folder_takes_the_defaults() {
    let w = World::new();
    folder(&w);
    let view = FolderView {
        view: Some(ViewKind::Icons),
        sort_key: Some(SortKey::Size),
        sort_descending: Some(true),
        ..FolderView::default()
    };
    w.ops.set_folder_view(w.a, "d", &view).unwrap();
    let resolved = w.ops.view(w.a, "d").unwrap();
    assert_eq!(resolved.view, ViewKind::Icons);
    assert_eq!(resolved.sort, sort(SortKey::Size, true, true));
    assert_eq!(w.ops.folder_view(w.a, "d").unwrap(), view);
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "d").hidden(false))
        .await
        .unwrap();
    assert_eq!(listing.items[2].name, "File 10.txt");
    // Another folder is untouched.
    let other = w.ops.view(w.a, "d/zebra").unwrap();
    assert_eq!(other.view, ViewKind::List);
    assert_eq!(other.sort, SortSpec::default());
}

#[tokio::test]
async fn pages_cover_the_list_exactly_once() {
    let w = World::new();
    for n in 0..25 {
        put(&w.sa, &format!("d/f{n:02}.txt"), "x");
    }
    w.sa.take_log();
    let mut seen = Vec::new();
    let mut offset = Some(0);
    while let Some(at) = offset {
        let page = w
            .ops
            .list(ListRequest::new(w.a, "d").page(at, 10))
            .await
            .unwrap();
        assert_eq!(page.total, 25);
        seen.extend(page.items.into_iter().map(|item| item.name));
        offset = page.next_offset;
    }
    assert_eq!(seen.len(), 25);
    assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(
        w.sa.count(Op::List),
        1,
        "paging does not go back to the store"
    );
}

// --------------------------------------------------------------- the cache

#[tokio::test]
async fn a_cached_folder_answers_at_once_and_is_checked_behind() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| {
        c.fresh_for = Duration::ZERO
    });
    put(&w.sa, "d/one.txt", "1");
    let first = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(!first.from_cache && !first.refreshing);
    assert_eq!(w.ops.cached_at(w.a, "d").unwrap(), Some(first.listed_at));

    // The store changes behind our back, and is slow.
    put(&w.sa, "d/two.txt", "2");
    w.sa.inject(Fault::delay(Duration::from_millis(40)).on(Op::List));
    let mut events = w.ops.subscribe();
    let started = std::time::Instant::now();
    let second = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(30),
        "answered from the cache"
    );
    assert!(second.from_cache && second.refreshing);
    assert_eq!(names(&second), ["one.txt"]);
    // Then the event, and the next list has the new file.
    let event = events.next().await.unwrap();
    assert_eq!(
        event,
        OpsEvent::ListingRefreshed {
            location: w.a,
            path: "d".into(),
            changed: true
        }
    );
    w.sa.clear_faults();
    let third = w
        .ops
        .list(ListRequest::new(w.a, "d").mode(ListMode::CacheOnly))
        .await
        .unwrap();
    assert_eq!(names(&third), ["one.txt", "two.txt"]);
}

#[tokio::test]
async fn a_fresh_cache_is_not_checked_again() {
    let w = World::new(); // fresh for five seconds
    put(&w.sa, "d/one.txt", "1");
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    let again = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(again.from_cache && !again.refreshing);
    assert_eq!(w.sa.count(Op::List), 1);
}

#[tokio::test]
async fn an_unreachable_store_still_shows_the_cached_folder() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| {
        c.fresh_for = Duration::ZERO
    });
    put(&w.sa, "d/one.txt", "1");
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    w.sa.inject(Fault::transient());
    // Pull to refresh: the cached list, with the reason for the banner.
    let pulled = w
        .ops
        .list(ListRequest::new(w.a, "d").mode(ListMode::Refresh))
        .await
        .unwrap();
    assert!(pulled.from_cache);
    assert_eq!(
        pulled.refresh_error.as_ref().unwrap().kind,
        ErrorKind::Unreachable
    );
    assert_eq!(names(&pulled), ["one.txt"]);
    // The ordinary list: the cache, and an event saying the check failed.
    let mut events = w.ops.subscribe();
    let listed = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(listed.refreshing);
    assert!(matches!(
        events.next().await.unwrap(),
        OpsEvent::ListingRefreshFailed { error, .. } if error.kind == ErrorKind::Unreachable
    ));
    // A folder never listed has nothing to show.
    let never = w
        .ops
        .list(ListRequest::new(w.a, "elsewhere"))
        .await
        .unwrap_err();
    assert_eq!(never.kind, ErrorKind::Unreachable);
    assert!(never.retryable);
    assert_eq!(never.location, Some(w.a));
}

#[tokio::test]
async fn the_cache_survives_a_restart() {
    let w = World::new();
    folder(&w);
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    let relaunched = w.relaunch();
    w.sa.inject(Fault::transient());
    let listing = relaunched
        .list(
            ListRequest::new(w.a, "d")
                .mode(ListMode::CacheOnly)
                .hidden(false),
        )
        .await
        .unwrap();
    assert_eq!(listing.total, 6);
    assert_eq!(listing.items[2].size, Some(1));
    assert_eq!(listing.items[5].modified, Some(3_000));
}

#[tokio::test]
async fn what_this_crate_changes_is_seen_at_once() {
    let w = World::new();
    folder(&w);
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    let mut events = w.ops.subscribe();
    w.ops.new_folder(w.a, "d", "Brand new").await.unwrap();
    assert_eq!(
        events.try_next(),
        Some(OpsEvent::FolderChanged {
            location: w.a,
            path: "d".into()
        })
    );
    // Well inside the five seconds a cached list counts as fresh.
    let listing = w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(names(&listing).contains(&"Brand new"));
}

#[tokio::test]
async fn temporary_files_are_never_listed() {
    let w = World::new();
    put(&w.sa, "d/real.txt", "r");
    put(&w.sa, "d/.real.txt.~tmp-1f-2", "half");
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "d").hidden(true))
        .await
        .unwrap();
    assert_eq!(names(&listing), ["real.txt"]);
}

#[tokio::test]
async fn a_file_stranded_by_a_cut_off_replace_gets_its_name_back_when_listed() {
    let w = World::new();
    put(&w.sa, "d/.notes.md.~old-job7", "the old notes");
    put(&w.sa, "d/.done.md.~old-job7", "replaced already");
    put(&w.sa, "d/done.md", "the new one");
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "d").hidden(true))
        .await
        .unwrap();
    assert_eq!(names(&listing), ["done.md", "notes.md"]);
    assert_eq!(text(&w.sa, "d/notes.md").as_deref(), Some("the old notes"));
    assert_eq!(text(&w.sa, "d/done.md").as_deref(), Some("the new one"));
    assert_eq!(files(&w.sa).len(), 2);
}

/// SPEC §9.7: a job's temporary file that nobody is left to remove (the
/// app was killed mid-write and the job never resumed) goes when its
/// folder is listed, once it is a day old. A younger one may be another
/// device's job at work, and stays; so does a temporary file that is not
/// a job's (a sync's run removes its own, SPEC §6.6).
#[tokio::test]
async fn a_jobs_orphaned_temporary_file_is_removed_by_a_listing_after_a_day() {
    let w = World::new();
    let now = ferry_store::Timestamp::now().as_millis();
    let hours_ago = |h: i64| ferry_store::Timestamp::from_millis(now - h * 3_600_000);
    put(&w.sa, "d/kept.txt", "a real file");
    for (path, age) in [
        ("d/.movie.mkv.~tmp-job4", 25),
        ("d/.fresh.mkv.~tmp-job5", 1),
        ("d/.synced.txt.~tmp-1a-2b", 25),
        ("d/.saved.txt.~tmp-18f0c-3", 25),
    ] {
        w.sa.put_at(&p(path), "part of it", hours_ago(age)).unwrap();
    }
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "d").hidden(true))
        .await
        .unwrap();
    assert_eq!(names(&listing), ["kept.txt"], "none of them is ever shown");
    assert_eq!(
        files(&w.sa).into_keys().collect::<Vec<_>>(),
        [
            "d/.fresh.mkv.~tmp-job5",
            "d/.saved.txt.~tmp-18f0c-3",
            "d/.synced.txt.~tmp-1a-2b",
            "d/kept.txt"
        ]
    );
}

#[tokio::test]
async fn a_large_folder_streams_and_is_cached_when_it_ends() {
    let w = World::new();
    for n in 0..1200 {
        put(&w.sa, &format!("big/f{n:04}.txt"), "x");
    }
    put(&w.sa, "big/.x.~tmp-1", "x");
    let mut stream = w.ops.open_listing(w.a, "big").await.unwrap();
    let mut count = 0;
    let mut batches = 0;
    while let Some(batch) = stream.next_batch().await.unwrap() {
        count += batch.len();
        batches += 1;
    }
    assert_eq!(count, 1200);
    assert!(batches > 1);
    w.sa.take_log();
    let listing = w
        .ops
        .list(ListRequest::new(w.a, "big").page(0, 50))
        .await
        .unwrap();
    assert!(listing.from_cache);
    assert_eq!(listing.total, 1200);
    assert_eq!(w.sa.count(Op::List), 0);
}

// -------------------------------------------------------------- the overlay

#[tokio::test]
async fn an_overlay_adds_marks_and_placeholders() {
    let w = World::new();
    put(&w.sa, "t/here.txt", "here");
    put(&w.sa, "t/Cafe\u{301}.txt", "decomposed on disk");
    let source = ItemRef::new(w.b, "hub/elsewhere.mov");
    let overlay = Overlay {
        entries: vec![
            OverlayEntry {
                name: "here.txt".into(),
                mark: Mark::Synced,
                placeholder: None,
            },
            // The hub writes the name composed; the device holds it
            // decomposed. One file, one row (SPEC §6.5).
            OverlayEntry {
                name: "Caf\u{e9}.txt".into(),
                mark: Mark::Conflict,
                placeholder: None,
            },
            OverlayEntry {
                name: "elsewhere.mov".into(),
                mark: Mark::NotOnThisDevice,
                placeholder: Some(Placeholder {
                    kind: ItemKind::File,
                    size: Some(4_000_000_000),
                    modified: Some(42),
                    source: source.clone(),
                }),
            },
            // Gone from both sides: nothing to show.
            OverlayEntry {
                name: "ghost.txt".into(),
                mark: Mark::Synced,
                placeholder: None,
            },
        ],
    };
    let listing = w
        .ops
        .list(
            ListRequest::new(w.a, "t")
                .overlay(overlay)
                .sorted(sort(SortKey::Size, true, true)),
        )
        .await
        .unwrap();
    assert_eq!(listing.total, 3);
    let placeholder = &listing.items[0];
    assert_eq!(placeholder.name, "elsewhere.mov");
    assert!(placeholder.is_placeholder());
    assert_eq!(placeholder.source.as_ref(), Some(&source));
    assert_eq!(placeholder.mark, Some(Mark::NotOnThisDevice));
    assert_eq!(placeholder.extension, "mov");
    let by_name = |name: &str| listing.items.iter().find(|item| item.name == name).unwrap();
    assert_eq!(by_name("here.txt").mark, Some(Mark::Synced));
    assert_eq!(by_name("Cafe\u{301}.txt").mark, Some(Mark::Conflict));
    // Without the overlay the same folder is just its two files.
    assert_eq!(
        w.ops.list(ListRequest::new(w.a, "t")).await.unwrap().total,
        2
    );
}

// --------------------------------------------------- recents and favourites

#[tokio::test]
async fn recents_and_favourites() {
    let w = World::new();
    folder(&w);
    assert!(w.ops.note_recent(w.a, "d/apple.md", false).unwrap());
    assert!(w.ops.note_recent(w.a, "d", true).unwrap());
    assert_eq!(w.ops.recents(None, 10).unwrap().len(), 2);
    let files_only = w.ops.recents(Some(false), 10).unwrap();
    assert_eq!(files_only.len(), 1);
    assert_eq!(files_only[0].path, "d/apple.md");
    // Switched off, nothing is listed; switched on, it is there again.
    for on in [false, true] {
        w.db.set_setting(&ferry_db::keys::RECENTS_ENABLED, &on, 1)
            .unwrap();
        let listed = w.ops.recents(None, 10).unwrap().len();
        assert_eq!(listed, if on { 2 } else { 0 });
    }
    assert!(w.ops.remove_recent(w.a, "d").unwrap());
    w.ops.clear_recents().unwrap();
    assert!(w.ops.recents(None, 10).unwrap().is_empty());

    let one = w.ops.add_favourite(w.a, "d").await.unwrap();
    let two = w.ops.add_favourite(w.a, "d/apple.md").await.unwrap();
    assert_eq!(
        w.ops.add_favourite(w.a, "nope").await.unwrap_err().kind,
        ErrorKind::NotFound
    );
    w.ops.reorder_favourites(&[two.id, one.id]).unwrap();
    let order: Vec<_> = w
        .ops
        .favourites()
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(order, ["d/apple.md", "d"]);
    // A rename carries the favourite with it.
    w.ops.rename(w.a, "d/apple.md", "pear.md").await.unwrap();
    assert!(w.ops.is_favourite(w.a, "d/pear.md").unwrap());
    assert!(w.ops.remove_favourite(w.a, "d").unwrap());
}

// ------------------------------------------------------ immediate operations

#[tokio::test]
async fn rename_new_folder_and_new_file_refuse_a_taken_name() {
    let w = World::new();
    folder(&w);
    let renamed = w.ops.rename(w.a, "d/apple.md", "pear.md").await.unwrap();
    assert_eq!(renamed.path, "d/pear.md");
    let taken = w.ops.rename(w.a, "d/pear.md", "zebra").await.unwrap_err();
    assert_eq!(taken.code, "conflict.already_exists");
    // Changing only the case of a name is a rename, not a clash.
    assert_eq!(
        w.ops
            .rename(w.a, "d/pear.md", "Pear.md")
            .await
            .unwrap()
            .name,
        "Pear.md"
    );
    for bad in ["", "a/b", "..", "."] {
        assert_eq!(
            w.ops.rename(w.a, "d/Pear.md", bad).await.unwrap_err().code,
            "unsupported.invalid_path",
            "{bad:?}"
        );
    }
    assert_eq!(
        w.ops.rename(w.a, "", "x").await.unwrap_err().kind,
        ErrorKind::Unsupported
    );

    assert!(
        w.ops
            .new_folder(w.a, "d", "Made")
            .await
            .unwrap()
            .is_folder()
    );
    assert_eq!(
        w.ops.new_folder(w.a, "d", "Made").await.unwrap_err().code,
        "conflict.already_exists"
    );
    let made = w
        .ops
        .new_file(w.a, "d/Made", "notes.md", b"# hi".to_vec())
        .await
        .unwrap();
    assert_eq!(made.size, Some(4));
    assert_eq!(text(&w.sa, "d/Made/notes.md").as_deref(), Some("# hi"));
    assert_eq!(
        w.ops
            .new_file(w.a, "d/Made", "notes.md", vec![])
            .await
            .unwrap_err()
            .code,
        "conflict.already_exists"
    );
    assert_eq!(text(&w.sa, "d/Made/notes.md").as_deref(), Some("# hi"));
    // Pages taken out of a PDF come as bytes too, and are not small.
    let big = "x".repeat(5 * 1024 * 1024);
    let made = w
        .ops
        .new_file(w.a, "d", "big.pdf", big.clone().into_bytes())
        .await
        .unwrap();
    assert_eq!(made.size, Some(big.len() as u64));
    assert!(text(&w.sa, "d/big.pdf").as_deref() == Some(&*big));
    let sum = w
        .ops
        .checksum(w.a, "d/Made/notes.md", &CancelToken::new())
        .await
        .unwrap();
    // SHA-256 of "# hi", as `printf '# hi' | shasum -a 256` gives it.
    assert_eq!(
        sum,
        "8a5d8b28d66ae90b5876fe0337b963d9f66ab1047f8c866ff4646b73a8a3aa41"
    );
}

// ----------------------------------------------------- opening and saving

#[tokio::test]
async fn a_file_is_fetched_once_edited_and_saved_back() {
    let w = World::new();
    put(&w.sa, "d/notes.md", "first draft");
    let mut events = w.ops.subscribe();
    let task = w.ops.open_file(w.a, "d/notes.md");
    let task_id = task.id();
    let copy = task.finish().await.unwrap();
    assert!(!copy.in_place && !copy.edited);
    assert_eq!(
        std::fs::read_to_string(&copy.local_path).unwrap(),
        "first draft"
    );
    assert_eq!(copy.local_path.file_name().unwrap(), "notes.md");
    let mut progressed = false;
    while let Some(event) = events.try_next() {
        if let OpsEvent::OpenProgress {
            task,
            bytes_done,
            bytes_total,
        } = event
        {
            assert_eq!((task, bytes_total), (task_id, Some(11)));
            progressed |= bytes_done == 11;
        }
    }
    assert!(progressed);

    // Opening again does not fetch again.
    w.sa.take_log();
    let again = w.ops.open_file(w.a, "d/notes.md").finish().await.unwrap();
    assert_eq!(again.id, copy.id);
    assert_eq!(w.sa.count(Op::Read), 0);

    // An edit, saved back.
    std::fs::write(&copy.local_path, "second draft, longer").unwrap();
    assert!(w.ops.working_copy(&copy.id).await.unwrap().edited);
    let saved = w
        .ops
        .save_working_copy(&copy.id, SaveMode::IfUnchanged)
        .await
        .unwrap();
    assert!(matches!(&saved, SaveOutcome::Saved(item) if item.size == Some(20)));
    assert_eq!(
        text(&w.sa, "d/notes.md").as_deref(),
        Some("second draft, longer")
    );
    // Saved: the copy now stands on the new version, and can be saved again.
    assert!(!w.ops.working_copy(&copy.id).await.unwrap().edited);
    std::fs::write(&copy.local_path, "third").unwrap();
    w.ops
        .save_working_copy(&copy.id, SaveMode::IfUnchanged)
        .await
        .unwrap();
    assert_eq!(text(&w.sa, "d/notes.md").as_deref(), Some("third"));
    assert_eq!(w.ops.working_copies().await.len(), 1);
    w.ops.discard_working_copy(&copy.id).await.unwrap();
    assert!(w.ops.working_copies().await.is_empty());
    assert!(!copy.local_path.exists());
}

#[tokio::test]
async fn a_save_never_overwrites_a_file_that_changed_underneath() {
    for abilities in [
        Abilities::all(),
        // No preconditions, no atomic writes: the look-before-write path.
        Abilities::all()
            .without(Ability::WriteIfVersion)
            .without(Ability::WriteIfAbsent)
            .without(Ability::AtomicWrites),
    ] {
        let w = World::with(SimStore::with_abilities(abilities), SimStore::new(), |_| {});
        put(&w.sa, "d/notes.md", "as opened");
        let copy = w.ops.open_file(w.a, "d/notes.md").finish().await.unwrap();
        std::fs::write(&copy.local_path, "my edit").unwrap();
        // Someone else saves first.
        put(&w.sa, "d/notes.md", "their edit, made meanwhile");

        let outcome = w
            .ops
            .save_working_copy(&copy.id, SaveMode::IfUnchanged)
            .await
            .unwrap();
        let SaveOutcome::Changed { current } = outcome else {
            panic!("expected Changed, got {outcome:?}");
        };
        assert_eq!(current.unwrap().size, Some(26));
        assert_eq!(
            text(&w.sa, "d/notes.md").as_deref(),
            Some("their edit, made meanwhile")
        );
        // The edit is still there to be saved another way.
        assert!(w.ops.working_copy(&copy.id).await.unwrap().edited);

        // Keep both (the default of SPEC §9.3).
        let outcome = w
            .ops
            .save_working_copy(&copy.id, SaveMode::ConflictCopy)
            .await
            .unwrap();
        let SaveOutcome::SavedAsCopy(item) = outcome else {
            panic!("expected a conflict copy, got {outcome:?}");
        };
        assert!(item.name.starts_with("notes (conflict, "), "{}", item.name);
        assert!(item.name.ends_with(").md"));
        assert_eq!(text(&w.sa, &item.path).as_deref(), Some("my edit"));
        assert_eq!(
            text(&w.sa, "d/notes.md").as_deref(),
            Some("their edit, made meanwhile")
        );
        assert_eq!(files(&w.sa).len(), 2);
    }
}

#[tokio::test]
async fn overwrite_is_there_for_when_the_user_says_so() {
    let w = World::new();
    put(&w.sa, "notes.md", "as opened");
    let copy = w.ops.open_file(w.a, "notes.md").finish().await.unwrap();
    std::fs::write(&copy.local_path, "mine wins").unwrap();
    put(&w.sa, "notes.md", "theirs");
    let outcome = w
        .ops
        .save_working_copy(&copy.id, SaveMode::Overwrite)
        .await
        .unwrap();
    assert!(matches!(outcome, SaveOutcome::Saved(_)));
    assert_eq!(text(&w.sa, "notes.md").as_deref(), Some("mine wins"));
}

#[tokio::test]
async fn an_edited_copy_is_never_fetched_over() {
    let w = World::new();
    put(&w.sa, "notes.md", "as opened");
    let copy = w.ops.open_file(w.a, "notes.md").finish().await.unwrap();
    std::fs::write(&copy.local_path, "unsaved work").unwrap();
    put(&w.sa, "notes.md", "changed on the server");
    let again = w.ops.open_file(w.a, "notes.md").finish().await.unwrap();
    assert!(again.edited);
    assert_eq!(
        std::fs::read_to_string(&again.local_path).unwrap(),
        "unsaved work"
    );
}

#[tokio::test]
async fn a_fetch_can_be_cancelled_and_a_failed_one_leaves_nothing() {
    let w = World::new();
    put(&w.sa, "big.bin", &"x".repeat(100_000));
    w.sa.set_chunk_size(1_000);
    w.sa.inject(Fault::delay(Duration::from_millis(200)).on(Op::Read));
    let task = w.ops.open_file(w.a, "big.bin");
    let cancel = task.canceller();
    tokio::time::sleep(Duration::from_millis(20)).await;
    cancel.cancel();
    assert!(task.finish().await.unwrap_err().is_cancelled());
    w.sa.clear_faults();

    w.sa.inject(
        Fault::transient()
            .on(Op::Read)
            .when(ferry_store::backend::sim::When::Mid(5_000)),
    );
    let failed = w.ops.open_file(w.a, "big.bin").finish().await.unwrap_err();
    assert_eq!(failed.kind, ErrorKind::Unreachable);
    assert!(w.ops.working_copies().await.is_empty());
    // No partial file is left where a viewer could open it.
    let config = w.ops.config();
    let leftovers = [walk(&config.work_dir), walk(&config.scratch_dir)].concat();
    assert!(
        leftovers.iter().all(|path| !path.ends_with("big.bin")),
        "{leftovers:?}"
    );
    assert_eq!(
        w.ops
            .open_file(w.a, "missing")
            .finish()
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        if entry.path().is_dir() {
            found.extend(walk(&entry.path()));
        } else {
            found.push(entry.path().to_string_lossy().into_owned());
        }
    }
    found
}

#[tokio::test]
async fn small_files_cross_as_bytes_and_save_with_the_same_guard() {
    let w = World::new();
    put(&w.sa, "note.txt", "small");
    put(&w.sa, "big.bin", &"x".repeat(1024 * 1024 + 1));
    let small = w.ops.read_small(w.a, "note.txt").await.unwrap();
    assert_eq!(small.bytes, b"small");
    assert_eq!(
        w.ops.read_small(w.a, "big.bin").await.unwrap_err().code,
        "unsupported.too_large"
    );
    let saved = w
        .ops
        .write_small(
            w.a,
            "note.txt",
            b"edited".to_vec(),
            &small.stamp,
            SaveMode::IfUnchanged,
        )
        .await
        .unwrap();
    assert!(matches!(saved, SaveOutcome::Saved(_)));
    // The old stamp no longer matches.
    let stale = w
        .ops
        .write_small(
            w.a,
            "note.txt",
            b"late".to_vec(),
            &small.stamp,
            SaveMode::IfUnchanged,
        )
        .await
        .unwrap();
    assert!(matches!(stale, SaveOutcome::Changed { .. }));
    assert_eq!(text(&w.sa, "note.txt").as_deref(), Some("edited"));
    let _ = FileStamp::default();
}

#[tokio::test]
async fn old_working_copies_are_cleaned_but_unsaved_edits_are_kept() {
    let w = World::new();
    put(&w.sa, "old.txt", "old");
    put(&w.sa, "edited.txt", "edited");
    let old = w.ops.open_file(w.a, "old.txt").finish().await.unwrap();
    let edited = w.ops.open_file(w.a, "edited.txt").finish().await.unwrap();
    std::fs::write(&edited.local_path, "unsaved").unwrap();
    assert_eq!(
        w.ops.clean_working_copies().unwrap(),
        0,
        "nothing is seven days old"
    );
    // Eight days later.
    let later = ferry_ops::system_clock()() + 8 * ferry_db::DAY_MS;
    let ops = ferry_ops::Ops::with_clock(
        w.db.clone(),
        w.stores.clone(),
        ferry_ops::Config::new(w.dir.path()),
        std::sync::Arc::new(move || later),
    );
    assert_eq!(ops.clean_working_copies().unwrap(), 1);
    assert!(!old.local_path.exists());
    assert_eq!(
        std::fs::read_to_string(&edited.local_path).unwrap(),
        "unsaved"
    );
}

#[tokio::test]
async fn a_listing_read_while_its_folder_was_changing_is_not_kept() {
    // The store is asked for a folder; before it answers, something
    // changes the folder and says so. The answer may be from before the
    // change, so it must not become the cached list.
    let w = World::new();
    folder(&w);
    w.sa.inject(Fault::delay(Duration::from_millis(150)).on(Op::List));
    let ops = w.ops.clone();
    let location = w.a;
    let listing = tokio::spawn(async move {
        ops.list(ListRequest::new(location, "d").mode(ListMode::Refresh))
            .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    // As a sync's run does when it has written into the folder.
    w.ops.forget_folder(w.a, "d", false);
    let listing = listing.await.unwrap().unwrap();
    assert!(!listing.from_cache);
    assert_eq!(
        w.ops.cached_at(w.a, "d").unwrap(),
        None,
        "the list read across the change was kept"
    );
    // The next one asks the store, and that one is kept.
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    assert!(w.ops.cached_at(w.a, "d").unwrap().is_some());
}

#[tokio::test]
async fn forgetting_one_folder_leaves_the_folders_below_it_cached() {
    let w = World::new();
    folder(&w);
    put(&w.sa, "d/zebra/stripe.txt", "s");
    w.ops.list(ListRequest::new(w.a, "d")).await.unwrap();
    w.ops.list(ListRequest::new(w.a, "d/zebra")).await.unwrap();
    w.ops.forget_folder(w.a, "d", false);
    assert_eq!(w.ops.cached_at(w.a, "d").unwrap(), None);
    assert!(w.ops.cached_at(w.a, "d/zebra").unwrap().is_some());
    w.ops.forget_folder(w.a, "", true);
    assert_eq!(w.ops.cached_at(w.a, "d/zebra").unwrap(), None);
}
