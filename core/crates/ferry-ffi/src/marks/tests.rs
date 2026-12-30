//! Sync marks from the snapshot, and the favourite flag, on Browse's rows.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;
use crate::events::{Definition, Event};
use crate::ops::{BrowseMode, BrowseRequest};
use crate::sync_runs::{RunOutcome, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

async fn folder(core: &Core, name: &str, path: &Path) -> i64 {
    core.add_location(device_draft(name, path, true))
        .await
        .unwrap()
        .id
}

async fn run(core: &Core, sync: i64) -> RunOutcome {
    let first = core
        .start_sync(sync, RunTrigger::Manual)
        .unwrap()
        .wait()
        .await
        .unwrap();
    if !first.needs_approval {
        return first;
    }
    core.approve_run(first.run.id)
        .unwrap()
        .wait()
        .await
        .unwrap()
}

/// The rows of a folder, by name. `mode` decides whether a store is
/// asked: `CacheOnly` never asks one.
async fn rows(core: &Core, location: i64, path: &str, mode: BrowseMode) -> Vec<BrowseItem> {
    core.browse(BrowseRequest {
        location_id: location,
        path: path.into(),
        sort: None,
        show_hidden: Some(true),
        mode,
        offset: 0,
        limit: 200,
    })
    .await
    .unwrap()
    .items
}

fn mark_of(rows: &[BrowseItem], name: &str) -> Option<ItemMark> {
    rows.iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no row {name}"))
        .mark
}

#[test]
fn rows_of_a_hub_and_a_target_say_synced_waiting_skipped_and_conflict() {
    let (core, dir) = started();
    let (a, b, plain) = (
        dir.path().join("a"),
        dir.path().join("b"),
        dir.path().join("plain"),
    );
    write(&a, "docs/one.txt", b"one");
    write(&a, "two.txt", b"two");
    write(&a, "both.txt", b"as it began");
    write(&plain, "x.txt", b"x");
    runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        let other = folder(&core, "Plain", &plain).await;
        let mut draft = new_sync_draft("Pair".into(), hub, vec![target], SyncMode::TwoWay);
        draft.filter_text = "*.tmp\n".into();
        let sync = core.add_sync(draft).await?.sync.sync.id;

        // A folder that is in no sync has no marks at all.
        let bare = rows(&core, other, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&bare, "x.txt"), None);

        // Before the first run nothing is recorded: everything waits.
        let before = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&before, "two.txt"), Some(ItemMark::WaitingToUpload));
        assert_eq!(mark_of(&before, "docs"), Some(ItemMark::WaitingToUpload));

        run(&core, sync).await;
        for (location, name) in [(hub, "hub"), (target, "target")] {
            let now = rows(&core, location, "", BrowseMode::Refresh).await;
            assert_eq!(mark_of(&now, "two.txt"), Some(ItemMark::Synced), "{name}");
            assert_eq!(mark_of(&now, "docs"), Some(ItemMark::Synced), "{name}");
            let inside = rows(&core, location, "docs", BrowseMode::Refresh).await;
            assert_eq!(
                mark_of(&inside, "one.txt"),
                Some(ItemMark::Synced),
                "{name}"
            );
        }

        // Changed and new on the hub; new on the target; a file the
        // filter leaves out. Each side says so about its own rows.
        write(&a, "two.txt", b"two, edited and longer");
        write(&a, "new on hub.txt", b"n");
        write(&a, "scratch.tmp", b"t");
        write(&b, "new on target.txt", b"n");
        let on_hub = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&on_hub, "two.txt"), Some(ItemMark::WaitingToUpload));
        assert_eq!(
            mark_of(&on_hub, "new on hub.txt"),
            Some(ItemMark::WaitingToUpload)
        );
        assert_eq!(mark_of(&on_hub, "scratch.tmp"), Some(ItemMark::Skipped));
        assert_eq!(mark_of(&on_hub, "both.txt"), Some(ItemMark::Synced));
        let on_target = rows(&core, target, "", BrowseMode::Refresh).await;
        assert_eq!(
            mark_of(&on_target, "new on target.txt"),
            Some(ItemMark::WaitingToUpload)
        );
        assert_eq!(mark_of(&on_target, "both.txt"), Some(ItemMark::Synced));
        // What the hub has and this side has not is the overlay's to show.
        assert_eq!(
            mark_of(&on_target, "new on hub.txt"),
            Some(ItemMark::WaitingToDownload)
        );

        // The marks come from the database: with the cache as the only
        // source of rows, no store is asked, and they are the same.
        let cached = rows(&core, hub, "", BrowseMode::CacheOnly).await;
        assert_eq!(mark_of(&cached, "two.txt"), Some(ItemMark::WaitingToUpload));
        assert_eq!(mark_of(&cached, "both.txt"), Some(ItemMark::Synced));
        assert_eq!(mark_of(&cached, "scratch.tmp"), Some(ItemMark::Skipped));

        run(&core, sync).await;
        let settled = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&settled, "two.txt"), Some(ItemMark::Synced));
        assert_eq!(
            mark_of(&settled, "new on target.txt"),
            Some(ItemMark::Synced)
        );
        assert_eq!(mark_of(&settled, "scratch.tmp"), Some(ItemMark::Skipped));

        // Both sides change the same file: after the run it is a conflict
        // on the row that has it open.
        write(&a, "both.txt", b"the hub's edit, at some length");
        write(&b, "both.txt", b"the target's edit");
        let outcome = run(&core, sync).await;
        if outcome.pairs[0].open_conflicts > 0 {
            let conflicted = rows(&core, hub, "", BrowseMode::Refresh).await;
            assert_eq!(mark_of(&conflicted, "both.txt"), Some(ItemMark::Conflict));
        } else {
            // Keep-both settles it by a copy: both names are in sync.
            let kept = rows(&core, hub, "", BrowseMode::Refresh).await;
            assert_eq!(mark_of(&kept, "both.txt"), Some(ItemMark::Synced));
            assert!(kept.iter().any(|row| row.name.contains("conflict")));
        }
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_mirrors_target_says_what_the_hub_will_replace_and_leaves_its_own_files_bare() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    write(&a, "film.txt", b"the film");
    runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        let sync = core
            .add_sync(new_sync_draft(
                "M".into(),
                hub,
                vec![target],
                SyncMode::Mirror,
            ))
            .await?
            .sync
            .sync
            .id;
        run(&core, sync).await;
        write(&b, "film.txt", b"edited where it should not be");
        write(&b, "mine.txt", b"only here");
        let on_target = rows(&core, target, "", BrowseMode::Refresh).await;
        assert_eq!(
            mark_of(&on_target, "film.txt"),
            Some(ItemMark::WaitingToDownload),
            "the hub's copy will replace it"
        );
        assert_eq!(
            mark_of(&on_target, "mine.txt"),
            None,
            "a mirror leaves it alone"
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_hub_with_two_targets_shows_the_most_urgent_mark() {
    let (core, dir) = started();
    let a = dir.path().join("a");
    write(&a, "f.txt", b"f");
    runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let one = folder(&core, "B", &dir.path().join("b")).await;
        let two = folder(&core, "C", &dir.path().join("c")).await;
        let made = core
            .add_sync(new_sync_draft(
                "Star".into(),
                hub,
                vec![one, two],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        run(&core, sync).await;
        let synced = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&synced, "f.txt"), Some(ItemMark::Synced));

        // One target is switched off and the file changes: the other
        // target still waits for it. Both off: nobody has a say.
        write(&a, "f.txt", b"f, edited to be longer");
        core.set_sync_target_enabled(made.sync.targets[0].pair_id, false)
            .await?;
        let waiting = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&waiting, "f.txt"), Some(ItemMark::WaitingToUpload));
        core.set_sync_target_enabled(made.sync.targets[1].pair_id, false)
            .await?;
        let nobody = rows(&core, hub, "", BrowseMode::Refresh).await;
        assert_eq!(mark_of(&nobody, "f.txt"), None);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_row_says_whether_it_is_a_favourite() {
    let (core, dir) = started();
    let a = dir.path().join("a");
    write(&a, "docs/one.txt", b"one");
    write(&a, "two.txt", b"two");
    runtime::block_on(async {
        let location = folder(&core, "A", &a).await;
        let none = rows(&core, location, "", BrowseMode::Refresh).await;
        assert!(none.iter().all(|row| !row.is_favourite));
        assert!(!core.is_favourite(location, "docs".into()).await?);

        core.add_favourite(location, "docs".into()).await?;
        core.add_favourite(location, "docs/one.txt".into()).await?;
        let top = rows(&core, location, "", BrowseMode::Refresh).await;
        let flags: Vec<(&str, bool)> = top
            .iter()
            .map(|row| (row.name.as_str(), row.is_favourite))
            .collect();
        assert_eq!(flags, [("docs", true), ("two.txt", false)]);
        let inside = rows(&core, location, "docs", BrowseMode::CacheThenRefresh).await;
        assert!(inside[0].is_favourite);
        assert!(core.is_favourite(location, "docs/one.txt".into()).await?);
        assert!(
            core.is_favourite(location, "/docs/".into()).await?,
            "slashes are forgiven"
        );
        assert!(!core.is_favourite(location, "two.txt".into()).await?);
        assert!(
            !core.is_favourite(9_999, "docs".into()).await?,
            "nowhere is no favourite"
        );

        core.remove_favourite(location, "docs".into()).await?;
        let after = rows(&core, location, "", BrowseMode::Refresh).await;
        assert!(after.iter().all(|row| !row.is_favourite));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_change_of_favourites_is_announced() {
    let (core, dir) = started();
    let a = dir.path().join("a");
    write(&a, "docs/one.txt", b"one");
    let recorder = Arc::new(Recorder::default());
    let _subscription = core.subscribe(recorder.clone()).unwrap();
    runtime::block_on(async {
        let location = folder(&core, "A", &a).await;
        let one = core.add_favourite(location, "docs".into()).await?;
        let two = core.add_favourite(location, "docs/one.txt".into()).await?;
        core.reorder_favourites(vec![two.id, one.id]).await?;
        assert!(core.remove_favourite(location, "docs".into()).await?);
        // Not a favourite any more: nothing changes, and nothing is said.
        assert!(!core.remove_favourite(location, "docs".into()).await?);
        core.stop().await;
        Ok::<(), FerryError>(())
    })
    .unwrap();
    let told = recorder
        .events()
        .into_iter()
        .filter(|event| {
            *event
                == Event::DefinitionsChanged {
                    what: Definition::Favourites,
                }
        })
        .count();
    assert_eq!(told, 4, "two added, one reorder, one removed");
}

async fn finished(recorder: &Recorder, job: i64) {
    recorder
        .wait_for(|event| {
            matches!(event, Event::TransferChanged { transfer }
                if transfer.id == job && transfer.state == crate::ops::TransferState::Done)
        })
        .await;
}

/// By every call the apps make: the rename, the queue's move and delete.
#[test]
fn favourites_follow_a_rename_and_a_move_and_the_lists_are_told_each_time() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(a.join("Notes/deep")).unwrap();
    std::fs::create_dir_all(a.join("Notes 2")).unwrap();
    std::fs::write(a.join("Notes/deep/x.txt"), "x").unwrap();
    let recorder = Arc::new(Recorder::default());
    let _subscription = core.subscribe(recorder.clone()).unwrap();
    let told = || {
        let what = Definition::Favourites;
        let one = Event::DefinitionsChanged { what };
        recorder.events().into_iter().filter(|e| *e == one).count()
    };
    runtime::block_on(async {
        let first = folder(&core, "A", &a).await;
        let second = folder(&core, "B", &b).await;
        for path in ["Notes", "Notes/deep/x.txt", "Notes 2"] {
            core.add_favourite(first, path.into()).await?;
        }
        let shown = async || {
            let all = core.favourites().await.unwrap();
            all.into_iter()
                .map(|f| (f.location_id, f.path, f.name))
                .collect::<Vec<_>>()
        };
        let row = |at: i64, path: &str, name: &str| (at, path.to_owned(), name.to_owned());

        core.rename(first, "Notes".into(), "Papers".into()).await?;
        assert_eq!(
            shown().await,
            [
                row(first, "Papers", "Papers"),
                row(first, "Papers/deep/x.txt", "x.txt"),
                row(first, "Notes 2", "Notes 2")
            ]
        );
        // Events arrive on their own.
        let tells = async |more_than: usize, what: &str| {
            for _ in 0..200 {
                if told() > more_than {
                    return told();
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            panic!("{what} was not announced");
        };
        let before = tells(3, "the rename").await;

        let job = core.queue_move(
            first,
            vec!["Papers".into()],
            second,
            String::new(),
            crate::ops::ClashPolicy::Ask,
        )?;
        finished(&recorder, job.id).await;
        assert_eq!(
            shown().await[..2],
            [
                row(second, "Papers", "Papers"),
                row(second, "Papers/deep/x.txt", "x.txt")
            ]
        );
        let before = tells(before, "the move").await;

        let job = core.queue_delete(second, vec!["Papers".into()])?;
        finished(&recorder, job.id).await;
        assert_eq!(shown().await, [row(first, "Notes 2", "Notes 2")]);
        tells(before, "the deletion").await;
        core.stop().await;
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_folder_is_placed_in_the_sides_that_hold_it() {
    let (core, dir) = started();
    runtime::block_on(async {
        let location = folder(&core, "A", &dir.path().join("a")).await;
        let shared = &core.shared;
        assert_eq!(
            shared.sides_at(location, "x/y"),
            [SideAt {
                location: LocationId(location),
                dir: "x/y".into()
            }]
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}
