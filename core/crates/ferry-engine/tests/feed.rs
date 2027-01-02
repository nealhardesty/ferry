//! Scanning from a change feed, end to end (SPEC §6.23): what it saves,
//! and that a feed which says too little or too much costs a listing and
//! never a file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{Setup, World, p, put, text, trash_files, user_files};
use ferry_db::{RunResult, SyncMode};
use ferry_store::backend::sim::{Op, SimStore};
use ferry_store::{Abilities, Ability};

const WEEK_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// How many times a store was listed from the top.
fn walks(store: &SimStore) -> usize {
    store
        .log()
        .iter()
        .filter(|call| call.op == Op::Walk && call.path.is_root())
        .count()
}

fn done(report: &ferry_engine::RunReport) -> bool {
    matches!(
        report.run.result,
        Some(RunResult::Done | RunResult::DoneWithIssues)
    )
}

/// A two-way sync of two remote folders, in step, with the first runs
/// (which create Ferry's own folders, and so are listed in full) behind
/// it.
async fn settled() -> World {
    let w = Setup::new(SyncMode::TwoWay).remote().build();
    for n in 0..8 {
        put(&w.hub, &format!("docs/{n}.txt"), &format!("file {n}"));
    }
    put(&w.hub, "top.txt", "top");
    w.first_run().await;
    assert!(done(&w.run_yes().await));
    assert!(done(&w.run_yes().await));
    assert_eq!(user_files(&w.hub), user_files(w.target()));
    w
}

/// Changes the store without the feed hearing of it: a feed that says
/// too little.
fn silently(store: &SimStore, change: impl FnOnce(&SimStore)) {
    store.set_ability(Ability::ChangeFeed, false);
    change(store);
    store.set_ability(Ability::ChangeFeed, true);
}

#[tokio::test]
async fn spec_6_23_a_side_with_a_feed_is_not_listed_again_to_find_a_changed_file() {
    let w = settled().await;
    let (hub, target) = (walks(&w.hub), walks(w.target()));

    // Nothing changed: nothing is listed.
    assert!(done(&w.run_yes().await));
    // A new file and a changed file on the target; a changed file on the
    // hub.
    put(w.target(), "docs/new.txt", "new");
    put(w.target(), "docs/1.txt", "one, edited there");
    put(&w.hub, "docs/2.txt", "two, edited here");
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.hub, "docs/new.txt").as_deref(), Some("new"));
    assert_eq!(
        text(&w.hub, "docs/1.txt").as_deref(),
        Some("one, edited there")
    );
    assert_eq!(
        text(w.target(), "docs/2.txt").as_deref(),
        Some("two, edited here")
    );
    // What the run itself wrote comes back through the feed, and is
    // seen to be in step.
    let report = w.run_yes().await;
    assert!(done(&report));
    assert_eq!(report.pairs[0].done, 0, "{report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));

    assert_eq!(
        (walks(&w.hub), walks(w.target())),
        (hub, target),
        "three runs, and neither side was listed from the top"
    );
    assert!(w.target().count(Op::Changes) > 0);
}

#[tokio::test]
async fn spec_6_23_the_listing_is_kept_across_a_restart() {
    let mut w = settled().await;
    let (hub, target) = (walks(&w.hub), walks(w.target()));
    w.restart();
    put(w.target(), "docs/after.txt", "after");
    assert!(done(&w.run_yes().await));
    assert_eq!(text(&w.hub, "docs/after.txt").as_deref(), Some("after"));
    assert_eq!((walks(&w.hub), walks(w.target())), (hub, target));
}

#[tokio::test]
async fn spec_6_23_nothing_is_removed_on_the_word_of_a_feed() {
    let w = settled().await;
    let (hub, target) = (walks(&w.hub), walks(w.target()));
    // A true deletion. The feed reports it; the plan would trash the
    // hub's copy; so both sides are listed in full first.
    w.target().remove(&p("docs/3.txt"));
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert!(text(&w.hub, "docs/3.txt").is_none(), "it was deleted");
    assert_eq!(trash_files(&w.hub).len(), 1, "into the sync trash");
    assert!(walks(&w.hub) > hub && walks(w.target()) > target);
}

#[tokio::test]
async fn spec_6_23_a_feed_that_reports_a_deletion_that_is_not_one_costs_no_file() {
    let w = settled().await;
    // The feed says the file went. It then came back, and the feed never
    // said so: what is kept no longer has a file that is there.
    w.target().remove(&p("docs/4.txt"));
    silently(w.target(), |store| {
        put(store, "docs/4.txt", "back, and different")
    });
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(
        text(&w.hub, "docs/4.txt").as_deref(),
        Some("back, and different"),
        "the hub's copy was not deleted: the full listing found the file"
    );
    assert_eq!(
        text(w.target(), "docs/4.txt").as_deref(),
        Some("back, and different")
    );
    // The older content went to the trash as an overwrite does; nothing
    // was trashed as deleted.
    assert_eq!(user_files(&w.hub), user_files(w.target()));
    assert_eq!(user_files(&w.hub).len(), 9);
}

#[tokio::test]
async fn spec_6_23_a_feed_that_misses_a_deletion_is_caught_by_the_next_full_listing() {
    let w = settled().await;
    silently(w.target(), |store| {
        store.remove(&p("docs/5.txt"));
    });
    // Nothing says it went, so for now nothing happens. Nothing is lost.
    let report = w.run_yes().await;
    assert!(done(&report));
    assert_eq!(report.pairs[0].done, 0);
    assert_eq!(text(&w.hub, "docs/5.txt").as_deref(), Some("file 5"));

    // A week on, the side is listed in full whatever the feed says.
    w.clock.advance(WEEK_MS);
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert!(text(&w.hub, "docs/5.txt").is_none());
    assert_eq!(trash_files(&w.hub).len(), 1);
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

#[tokio::test]
async fn spec_6_23_a_stale_listing_is_dropped_when_a_file_is_not_as_it_says() {
    let w = settled().await;
    let target = walks(w.target());
    // Gone from the target, unknown to the feed; and edited on the hub.
    silently(w.target(), |store| {
        store.remove(&p("docs/6.txt"));
    });
    put(&w.hub, "docs/6.txt", "six, edited");
    // The plan is to replace the target's copy. Before anything is
    // written the target's file is looked at, is not as listed, and the
    // pair is planned again from a full listing: an edit beats a delete.
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.hub, "docs/6.txt").as_deref(), Some("six, edited"));
    assert_eq!(
        text(w.target(), "docs/6.txt").as_deref(),
        Some("six, edited")
    );
    assert!(walks(w.target()) > target, "listed in full again");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

#[tokio::test]
async fn spec_6_23_a_feed_the_store_forgot_and_a_moved_folder_mean_a_full_listing() {
    let w = settled().await;
    let target = walks(w.target());
    w.target().expire_feed();
    put(w.target(), "docs/late.txt", "late");
    assert!(done(&w.run_yes().await));
    assert_eq!(text(&w.hub, "docs/late.txt").as_deref(), Some("late"));
    let after_reset = walks(w.target());
    assert!(after_reset > target);

    // Settle, then a folder is made and filled on the target.
    assert!(done(&w.run_yes().await));
    let before = walks(w.target());
    put(w.target(), "album/one.jpg", "1");
    put(w.target(), "album/two.jpg", "2");
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.hub, "album/two.jpg").as_deref(), Some("2"));
    assert!(walks(w.target()) > before);
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

#[tokio::test]
async fn spec_6_23_only_a_remote_location_has_a_listing_kept() {
    // The same stores, as folders on this device: listed every time,
    // nothing kept.
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "a");
    w.first_run().await;
    let target = walks(w.target());
    assert!(done(&w.run_yes().await));
    assert!(walks(w.target()) > target);
    assert_eq!(w.target().count(Op::Changes), 0);
    for location in [w.hub_location, w.target_locations[0]] {
        assert!(w.db.scan_state(location).unwrap().is_none());
        assert!(w.db.load_scan(location).unwrap().is_empty());
    }

    // And a remote one has: every entry, Ferry's own folders included.
    let w = settled().await;
    let kept = w.db.load_scan(w.target_locations[0]).unwrap();
    assert!(kept.iter().any(|row| row.path == "docs/7.txt"));
    assert!(w.db.scan_state(w.target_locations[0]).unwrap().is_some());
}

/// On a store that takes one spelling of a name for another, a program
/// removes `docs` and calls it `Docs`, and that is what the feed says. The
/// run after it knows that the folder is gone: it does not say "done" with
/// the folder still on the other side.
#[tokio::test]
async fn spec_6_23_a_folder_removed_by_another_spelling_is_gone() {
    let loose = Abilities::all().without(Ability::CaseSensitive);
    let w = Setup::new(SyncMode::TwoWay)
        .hub(loose)
        .target(loose)
        .remote()
        .build();
    put(&w.hub, "docs/a.txt", "a");
    for n in 0..8 {
        put(&w.hub, &format!("{n}.txt"), &format!("file {n}"));
    }
    w.first_run().await;
    assert!(done(&w.run_yes().await));
    assert!(done(&w.run_yes().await));
    w.hub.remove(&p("Docs"));
    let report = w.run_yes().await;
    assert_eq!(report.run.result, Some(RunResult::Done));
    assert_eq!(text(w.target(), "docs/a.txt"), None, "{report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

/// A store that holds no empty folders loses one with the last thing in it,
/// and its feed speaks of the thing alone. A file that then has the folder's
/// name meets no folder (in an add-only sync, which would not remove one).
#[tokio::test]
async fn spec_6_23_a_folder_that_lost_its_last_file_is_gone() {
    let bare = Abilities::all().without(Ability::EmptyFolders);
    let w = Setup::new(SyncMode::AddOnly)
        .hub(bare)
        .target(bare)
        .remote()
        .build();
    put(&w.hub, "thing/inner.txt", "a");
    for n in 0..8 {
        put(&w.hub, &format!("{n}.txt"), &format!("file {n}"));
    }
    w.first_run().await;
    assert!(done(&w.run_yes().await));
    assert!(done(&w.run_yes().await));
    for side in [&w.hub, w.target()] {
        side.remove(&p("thing/inner.txt"));
    }
    put(&w.hub, "thing", "a file now");
    let report = w.run_yes().await;
    assert_eq!(report.run.result, Some(RunResult::Done), "{report:?}");
    assert_eq!(text(w.target(), "thing").as_deref(), Some("a file now"));
}
