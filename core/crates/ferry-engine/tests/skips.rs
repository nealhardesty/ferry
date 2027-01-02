//! Folders skipped by a `.syncignore` file in them (SPEC §6.14, §6.15),
//! on simulated stores: the cases with an exact answer. The generated
//! histories of `scenarios.rs` play the rest.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::{Setup, World, p, put, text, trash_files, user_files};
use ferry_db::{RunResult, Side, SyncMode, SyncSpec};
use ferry_engine::filter::{SKIP_COMMENT, skip_text};
use ferry_engine::{Error, RunReport};
use ferry_store::backend::sim::{Fault, Op, SimStore, injected};
use ferry_store::{Abilities, Ability, ErrorKind};

const FILE: &str = "d/.syncignore";

fn done(report: &RunReport) -> bool {
    report.run.result == Some(RunResult::Done)
}

fn code<T>(result: Result<T, Error>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(Error::Invalid { code, .. }) => code.to_owned(),
        Err(other) => other.to_string(),
    }
}

/// Two files in `d`, one beside it, synced.
async fn synced(setup: Setup) -> World {
    let w = setup.build();
    put(&w.hub, "d/x.txt", "x");
    put(&w.hub, "d/deep/y.txt", "y");
    put(&w.hub, "beside.txt", "b");
    w.first_run().await;
    tick(&w);
    w
}

/// Time passes, so that an edit is not within the tolerance of the last.
fn tick(w: &World) {
    w.hub.advance_clock(600_000);
    for target in &w.targets {
        target.advance_clock(600_000);
    }
    w.clock.advance(600_000);
}

fn issues(w: &World) -> Vec<(String, String)> {
    w.db.issues(w.sync, ferry_db::PageRequest::first(100))
        .unwrap()
        .items
        .into_iter()
        .map(|issue| (issue.path, issue.code))
        .collect()
}

fn rows(w: &World) -> Vec<String> {
    w.db.load_snapshot(w.pair())
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect()
}

#[tokio::test]
async fn spec_6_15_a_skipped_folder_stops_syncing_and_nothing_is_deleted() {
    let w = synced(Setup::new(SyncMode::TwoWay).targets(2)).await;
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    // One small file on the hub, and nothing else changed anywhere.
    assert_eq!(text(&w.hub, FILE).unwrap(), format!("{SKIP_COMMENT}\n*\n"));
    let known = w.engine.skipped_folders(w.sync).unwrap();
    assert_eq!(known.len(), 2, "in both pairs, before any run");
    assert!(
        known
            .iter()
            .all(|k| k.side == Side::Hub && k.path == "d" && !k.gone)
    );

    put(&w.hub, "d/x.txt", "x, changed on the hub");
    w.targets[0].remove(&p("d/deep/y.txt"));
    put(&w.targets[1], "d/new.txt", "new on the second");
    put(&w.hub, "beside.txt", "b, changed");
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.targets[0], "d/x.txt").as_deref(), Some("x"));
    assert_eq!(text(&w.hub, "d/deep/y.txt").as_deref(), Some("y"));
    assert_eq!(text(&w.hub, "d/new.txt"), None);
    for target in &w.targets {
        assert_eq!(text(target, FILE), None, "the file does not travel");
        assert_eq!(text(target, "beside.txt").as_deref(), Some("b, changed"));
        let trash = trash_files(target);
        assert!(
            trash.keys().all(|path| path.ends_with("beside.txt")),
            "{trash:?}"
        );
    }
    assert_eq!(rows(&w), ["beside.txt"], "the snapshot forgot the folder");
}

#[tokio::test]
async fn spec_6_15_deleting_the_file_resumes_and_a_deletion_made_meanwhile_is_not_carried() {
    for by_hand in [true, false] {
        let w = synced(Setup::new(SyncMode::TwoWay)).await;
        w.engine.skip_folder(w.sync, None, "d").await.unwrap();
        assert!(done(&w.run().await));
        tick(&w);
        w.hub.remove(&p("d/x.txt"));
        put(w.target(), "d/deep/y.txt", "y, changed on the target");
        put(&w.hub, "d/new.txt", "n");
        if by_hand {
            // Any program on any device.
            w.hub.remove(&p(FILE));
        } else {
            let back = w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
            assert_eq!((back.files, back.inside), (1, None));
            assert_eq!(text(&w.hub, FILE), None);
        }
        let report = w.run_yes().await;
        assert!(report.run.result.is_some(), "{report:?}");
        // What was deleted on one side comes back from the other, and the
        // two versions of one file are both kept.
        assert_eq!(text(&w.hub, "d/x.txt").as_deref(), Some("x"));
        assert_eq!(text(w.target(), "d/new.txt").as_deref(), Some("n"));
        for store in [&w.hub, w.target()] {
            let all: Vec<String> = user_files(store)
                .into_values()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .collect();
            assert!(all.contains(&"y".to_owned()), "{all:?}");
            assert!(
                all.contains(&"y, changed on the target".to_owned()),
                "{all:?}"
            );
        }
        assert!(w.engine.skipped_folders(w.sync).unwrap().is_empty());
    }
}

#[tokio::test]
async fn spec_6_15_a_folder_unskipped_before_any_run_saw_it_forgets_too() {
    // Skipped and synced again with no run between: what the snapshot
    // says of the folder is still not believed.
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    w.hub.remove(&p("d/x.txt"));
    w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
    w.run_yes().await;
    assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"));
    assert_eq!(text(&w.hub, "d/x.txt").as_deref(), Some("x"));
}

#[tokio::test]
async fn spec_6_14_a_file_on_a_target_is_about_that_target_alone() {
    let w = synced(Setup::new(SyncMode::TwoWay).targets(2)).await;
    w.engine
        .skip_folder(w.sync, Some(w.pairs[0]), "d")
        .await
        .unwrap();
    assert_eq!(text(&w.hub, FILE), None);
    put(&w.hub, "d/x.txt", "x, changed");
    assert!(done(&w.run().await));
    assert_eq!(text(&w.targets[0], "d/x.txt").as_deref(), Some("x"));
    assert_eq!(
        text(&w.targets[1], "d/x.txt").as_deref(),
        Some("x, changed")
    );
    assert_eq!(text(&w.targets[1], FILE), None);
    let known = w.engine.skipped_folders(w.sync).unwrap();
    assert_eq!((known.len(), known[0].side), (1, Side::Target));
}

#[tokio::test]
async fn spec_6_14_no_deletion_passes_into_a_skipped_folder() {
    // Its parent, or the folder itself, goes from the side with the file:
    // the other side keeps it. The same when it is renamed.
    for (skipped, gone) in [("d", "d"), ("d/deep", "d")] {
        for rename in [false, true] {
            for side in [Side::Hub, Side::Target] {
                let w = synced(Setup::new(SyncMode::TwoWay)).await;
                let pair = (side == Side::Target).then_some(w.pair());
                w.engine.skip_folder(w.sync, pair, skipped).await.unwrap();
                assert!(done(&w.run().await));
                tick(&w);
                let (mine, other): (&SimStore, &SimStore) = match side {
                    Side::Hub => (&w.hub, w.target()),
                    Side::Target => (w.target(), &w.hub),
                };
                if rename {
                    use ferry_store::Store as _;
                    mine.rename(&p(gone), &p("elsewhere")).await.unwrap();
                } else {
                    mine.remove(&p(gone));
                }
                for _ in 0..3 {
                    w.run_yes().await;
                    assert_eq!(
                        text(other, "d/deep/y.txt").as_deref(),
                        Some("y"),
                        "{skipped} on {side}, {gone} gone (renamed: {rename})"
                    );
                    assert_eq!(text(mine, "d/deep/y.txt"), None, "nor brought back");
                }
                let known = w.engine.skipped_folders(w.sync).unwrap();
                assert!(known.iter().any(|k| k.path == skipped && k.gone));
                // Sync This Again: it comes back from the side that has it.
                w.engine.unskip_folder(w.sync, None, skipped).await.unwrap();
                w.run_yes().await;
                assert_eq!(text(mine, "d/deep/y.txt").as_deref(), Some("y"));
            }
        }
    }
}

#[tokio::test]
async fn spec_6_14_a_file_that_cannot_be_read_holds_its_folder_and_is_said() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    assert!(done(&w.run().await));
    put(&w.hub, "d/x.txt", "x, changed");
    let unreadable: [&dyn Fn(); 4] = [
        &|| put(&w.hub, FILE, "*\n\0"),
        &|| drop(w.hub.put(&p(FILE), vec![0xE9, b'*']).unwrap()),
        &|| drop(w.hub.put(&p(FILE), vec![b'a'; 1024 * 1024 + 1]).unwrap()),
        &|| {
            put(&w.hub, FILE, "*\n");
            w.hub.inject(
                Fault::fail(injected(ErrorKind::Permission))
                    .on(Op::Read)
                    .at(&p(FILE)),
            );
        },
    ];
    for (i, spoil) in unreadable.into_iter().enumerate() {
        tick(&w);
        spoil();
        let report = w.run().await;
        assert_eq!(report.run.result, Some(RunResult::DoneWithIssues), "{i}");
        assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"), "{i}");
        assert_eq!(
            issues(&w),
            [(FILE.to_owned(), "ignore_unreadable".to_owned())],
            "{i}"
        );
    }
    w.hub.clear_faults();
    // Readable again, and synced again: the folder catches up.
    w.hub.remove(&p(FILE));
    w.run_yes().await;
    assert!(issues(&w).is_empty());
    let all = user_files(w.target());
    assert!(all.values().any(|bytes| &bytes[..] == b"x, changed"));
}

#[tokio::test]
async fn spec_6_14_a_held_folder_keeps_its_snapshot() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    put(&w.hub, FILE, "\0");
    w.hub.remove(&p("d/x.txt"));
    w.run().await;
    assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"), "held");
    assert!(rows(&w).contains(&"d/x.txt".to_owned()));
    // It was never skipped, so the deletion is one, and is carried once
    // the file is out of the way.
    w.hub.remove(&p(FILE));
    w.run_yes().await;
    assert_eq!(text(w.target(), "d/x.txt"), None);
}

#[tokio::test]
async fn spec_6_14_an_unreadable_file_at_the_top_fails_the_pair() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    put(&w.hub, ".syncignore", "*.txt\0");
    put(&w.hub, "beside.txt", "b, changed");
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Failed), "{report:?}");
    assert_eq!(
        report.pairs[0].detail.as_deref(),
        Some("ignore_unreadable:hub")
    );
    assert_eq!(text(w.target(), "beside.txt").as_deref(), Some("b"));
}

#[tokio::test]
async fn spec_6_14_a_folder_skipped_while_a_run_is_at_work_loses_nothing() {
    // The hub's file is gone and the target's copy is to go to trash. The
    // target is slow to say how much space it has, which is asked once it
    // is listed; meanwhile the folder is skipped there.
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.hub.remove(&p("d/x.txt"));
    put(&w.hub, "new.txt", "new");
    w.target()
        .inject(Fault::delay(Duration::from_millis(80)).on(Op::Usage).once());
    let target = w.target().clone();
    let racer = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        put(&target, FILE, "*\n");
    });
    let report = w.run_yes().await;
    racer.await.unwrap();
    assert_eq!(
        text(w.target(), "new.txt").as_deref(),
        Some("new"),
        "{report:?}"
    );
    assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"));
    assert!(trash_files(w.target()).is_empty());
}

#[tokio::test]
async fn spec_6_14_a_partial_file_travels_and_the_side_that_changed_it_is_heard() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    put(&w.hub, FILE, "*.log\n");
    put(&w.hub, "d/a.log", "a");
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), FILE).as_deref(), Some("*.log\n"));
    assert_eq!(text(w.target(), "d/a.log"), None);
    // Its copy does not go on speaking once the original is gone, and is
    // not taken for a new file either.
    tick(&w);
    w.target().remove(&p(FILE));
    w.run_yes().await;
    assert_eq!(text(&w.hub, FILE), None);
    assert_eq!(text(w.target(), "d/a.log").as_deref(), Some("a"));
}

#[tokio::test]
async fn spec_6_14_in_a_mirror_a_targets_own_file_is_its_own() {
    let w = synced(Setup::new(SyncMode::Mirror)).await;
    put(w.target(), "beside/.syncignore", "x\n");
    put(w.target(), FILE, "x.txt\n");
    put(&w.hub, FILE, "deep/\n");
    put(&w.hub, "d/x.txt", "x, changed");
    put(&w.hub, "d/deep/y.txt", "y, changed");
    let report = w.run_yes().await;
    assert!(done(&report), "{report:?}");
    // Both are heard, and neither replaces the other.
    assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"));
    assert_eq!(text(w.target(), "d/deep/y.txt").as_deref(), Some("y"));
    assert_eq!(text(w.target(), FILE).as_deref(), Some("x.txt\n"));
    assert_eq!(text(&w.hub, FILE).as_deref(), Some("deep/\n"));
}

#[tokio::test]
async fn spec_6_15_lines_of_the_users_stay() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    put(&w.hub, FILE, "# mine\n*.log\n");
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    assert_eq!(
        text(&w.hub, FILE).unwrap(),
        skip_text(Some("# mine\n*.log\n"))
    );
    // Asked twice, it is written once.
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    assert_eq!(
        text(&w.hub, FILE).unwrap(),
        skip_text(Some("# mine\n*.log\n"))
    );
    w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
    assert_eq!(text(&w.hub, FILE).as_deref(), Some("# mine\n*.log\n"));
}

#[tokio::test]
async fn spec_6_15_a_side_without_atomic_writes_gets_the_file_whole() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    let w = synced(Setup::new(SyncMode::TwoWay).hub(plain)).await;
    put(&w.hub, FILE, "*.log\n");
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    assert_eq!(text(&w.hub, FILE).unwrap(), skip_text(Some("*.log\n")));
    let left: Vec<String> = w
        .hub
        .files()
        .into_keys()
        .filter(|f| f.contains(".~"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn spec_6_15_what_cannot_be_skipped_is_refused_by_name() {
    let read_only = Abilities::all().without(Ability::Write);
    let w = Setup::new(SyncMode::Mirror).hub(read_only).build();
    put(&w.hub, "d/x.txt", "x");
    w.first_run().await;
    let skip = |path: &'static str| w.engine.skip_folder(w.sync, None, path);
    assert_eq!(code(skip("d").await), "skip.read-only");
    assert_eq!(code(skip("").await), "skip.top");
    assert_eq!(code(skip("d/x.txt").await), "skip.not-a-folder");
    put(&w.hub, FILE, "\0");
    assert_eq!(code(skip("d").await), "skip.unreadable");
    assert!(w.engine.skipped_folders(w.sync).unwrap().is_empty());
    // A store that says no only when asked.
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.hub
        .inject(Fault::fail(injected(ErrorKind::Permission)).on(Op::Write));
    assert_eq!(
        code(w.engine.skip_folder(w.sync, None, "d").await),
        "skip.read-only"
    );
    assert_eq!(text(&w.hub, FILE), None);
}

#[tokio::test]
async fn spec_6_15_syncing_again_takes_back_an_exclusion_and_names_a_folder_above() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.engine
        .exclude(w.sync, None, "d/deep", true, false)
        .await
        .unwrap();
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    let back = w
        .engine
        .unskip_folder(w.sync, None, "d/deep")
        .await
        .unwrap();
    assert_eq!((back.files, back.exclusions), (0, 1));
    assert_eq!(back.inside.as_deref(), Some("d"));
    let back = w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
    assert_eq!((back.files, back.inside), (1, None));
}

#[tokio::test]
async fn spec_6_15_copies_are_removed_only_where_the_hub_has_them() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    let refused = w.engine.remove_skipped_copies(w.sync, None, "d").await;
    assert_eq!(code(refused), "skip.not-skipped");
    // Skipped from the target, a run gone by, so the snapshot knows
    // nothing of the folder and both files are read.
    w.engine
        .skip_folder(w.sync, Some(w.pair()), "d")
        .await
        .unwrap();
    assert!(done(&w.run().await));
    put(w.target(), "d/deep/y.txt", "z");
    put(w.target(), "d/mine.txt", "only here");
    let hub = user_files(&w.hub);
    let report = w
        .engine
        .remove_skipped_copies(w.sync, None, "d")
        .await
        .unwrap();
    assert_eq!((report.removed, report.freed), (1, 1), "{report:?}");
    assert_eq!(report.kept, ["d/deep/y.txt", "d/mine.txt"]);
    assert_eq!(user_files(&w.hub), hub);
    assert!(text(w.target(), FILE).is_some(), "still skipped");
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "d/x.txt"), None, "and not brought back");
    assert_eq!(user_files(&w.hub), hub);
    // Synced again, it is fetched again, and the hub loses nothing.
    w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
    w.run_yes().await;
    assert_eq!(text(w.target(), "d/x.txt").as_deref(), Some("x"));
    assert_eq!(text(&w.hub, "d/x.txt").as_deref(), Some("x"));
}

#[tokio::test]
async fn spec_6_15_copies_removed_right_after_skipping_are_never_a_deletion() {
    // No run between the three: the snapshot must not take the removed
    // copies for files deleted on the target.
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    w.engine.skip_folder(w.sync, None, "d").await.unwrap();
    let report = w
        .engine
        .remove_skipped_copies(w.sync, None, "d")
        .await
        .unwrap();
    assert_eq!((report.removed, report.kept.len()), (2, 0));
    w.engine.unskip_folder(w.sync, None, "d").await.unwrap();
    w.run_yes().await;
    assert_eq!(text(&w.hub, "d/x.txt").as_deref(), Some("x"));
    assert_eq!(text(w.target(), "d/deep/y.txt").as_deref(), Some("y"));
}

/// A world whose sync is thrown away, to make another over its stores.
fn bare(hub: Abilities) -> (World, SyncSpec) {
    let w = Setup::new(SyncMode::TwoWay).hub(hub).build();
    put(&w.hub, "d/x.txt", "x");
    put(&w.hub, "e/y.txt", "y");
    put(&w.hub, "e/.syncignore", "*.log\n");
    let spec = w.db.sync(w.sync).unwrap().spec;
    w.db.delete_sync(w.sync).unwrap();
    (w, spec)
}

#[tokio::test]
async fn spec_6_15_a_new_sync_can_have_folders_skipped_from_the_start() {
    let (w, spec) = bare(Abilities::all());
    let skip = ["d".to_owned(), "e".to_owned()];
    let made = w
        .engine
        .create_sync_skipping(&spec, &w.target_locations, &skip)
        .await
        .unwrap();
    assert_eq!(made.by_file, skip);
    assert!(made.by_exclusion.is_empty());
    let sync = made.created.sync.id;
    assert_eq!(w.engine.skipped_folders(sync).unwrap().len(), 2);
    let report = w
        .engine
        .run(sync, ferry_engine::RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&report), "{report:?}");
    assert!(
        user_files(w.target()).is_empty(),
        "nothing was copied first"
    );

    // The hub cannot be written to: the database holds them instead.
    let (w, spec) = bare(Abilities::all().without(Ability::Write));
    let made = w
        .engine
        .create_sync_skipping(&spec, &w.target_locations, &skip[..1])
        .await
        .unwrap();
    assert_eq!((made.by_file.len(), made.by_exclusion.len()), (0, 1));
    let sync = made.created.sync.id;
    assert_eq!(w.db.exclusions(sync).unwrap()[0].path, "d");
}

#[tokio::test]
async fn spec_6_15_a_sync_that_is_not_made_leaves_no_file_behind() {
    let (w, spec) = bare(Abilities::all());
    let before = w.hub.files();
    // The third folder is not there, so nothing is made.
    let skip = ["d".to_owned(), "e".to_owned(), "nowhere".to_owned()];
    let made = w
        .engine
        .create_sync_skipping(&spec, &w.target_locations, &skip)
        .await;
    assert!(made.is_err());
    assert_eq!(w.hub.files(), before);
    // Its folders overlap: refused before anything is written.
    let made = w
        .engine
        .create_sync_skipping(&spec, &[w.hub_location], &skip[..1])
        .await;
    assert_eq!(code(made), "overlap");
    assert_eq!(w.hub.files(), before);
    let among = w
        .engine
        .skipped_among(w.hub_location, &["d".to_owned(), "e".to_owned()])
        .await
        .unwrap();
    assert!(among.is_empty(), "{among:?}");
}

#[tokio::test]
async fn spec_6_14_a_file_is_read_once_and_a_sync_without_one_costs_nothing() {
    let w = synced(Setup::new(SyncMode::TwoWay)).await;
    let reads = || (w.hub.count(Op::Read), w.hub.count(Op::Stat));
    w.hub.take_log();
    assert!(done(&w.run().await));
    assert_eq!(reads().0, 0, "nothing is read where no listing shows one");
    put(&w.hub, FILE, "*.log\n");
    assert!(done(&w.run().await));
    tick(&w);
    assert!(done(&w.run().await));
    w.hub.take_log();
    assert!(done(&w.run().await));
    assert_eq!(reads().0, 0, "the same file is not read again");
}

#[tokio::test]
async fn spec_6_14_a_pair_that_ignores_case_ignores_it_here_too() {
    let flat = Abilities::all().without(Ability::CaseSensitive);
    let w = Setup::new(SyncMode::TwoWay).target(flat).build();
    put(&w.hub, "Films/a.mkv", "a");
    w.first_run().await;
    tick(&w);
    put(w.target(), "films/.SyncIgnore", "*\n");
    put(&w.hub, "Films/a.mkv", "a, changed");
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "Films/a.mkv").as_deref(), Some("a"));
}

#[tokio::test]
async fn spec_6_14_a_file_goes_to_a_side_without_its_folder_only_along_with_something() {
    // The folder is deleted on the target. The hub's file leaves out one
    // thing in it, so both stay on the hub, and the folder does not come
    // back on the target for the file alone.
    let w = Setup::new(SyncMode::TwoWay).build();
    put(&w.hub, FILE, "*.log\n");
    put(&w.hub, "d/a.log", "a");
    put(&w.hub, "d/x.txt", "x");
    put(&w.hub, "beside.txt", "b");
    w.first_run().await;
    tick(&w);
    w.target().remove(&p("d"));
    for _ in 0..2 {
        assert!(done(&w.run_yes().await));
        assert_eq!(text(&w.hub, "d/x.txt"), None, "a deletion is carried");
        assert_eq!(text(&w.hub, "d/a.log").as_deref(), Some("a"));
        assert!(text(&w.hub, FILE).is_some());
        assert!(
            user_files(w.target())
                .keys()
                .all(|path| !path.starts_with("d/"))
        );
    }
    // Something new in the folder brings it back, with its file, and the
    // file is not taken for one deleted on the target.
    put(&w.hub, "d/new.txt", "n");
    for _ in 0..2 {
        assert!(done(&w.run_yes().await));
        assert_eq!(text(w.target(), "d/new.txt").as_deref(), Some("n"));
        assert_eq!(text(w.target(), FILE).as_deref(), Some("*.log\n"));
        assert_eq!(text(&w.hub, FILE).as_deref(), Some("*.log\n"));
        assert_eq!(text(w.target(), "d/a.log"), None);
    }
}

#[tokio::test]
async fn spec_6_15_a_file_where_the_skipped_folder_would_be_is_not_a_copy_of_it() {
    // The target has a file of the folder's name. Freeing the space of the
    // folder's copies looks for folders that emptied, and must not take
    // the file for one.
    for by_file in [true, false] {
        let w = Setup::new(SyncMode::AddOnly).build();
        put(&w.hub, "d/x.txt", "x");
        put(w.target(), "d", "a file of my own");
        if by_file {
            w.engine.skip_folder(w.sync, None, "d").await.unwrap();
            let report = w
                .engine
                .remove_skipped_copies(w.sync, None, "d")
                .await
                .unwrap();
            assert_eq!(report.removed, 0);
        } else {
            w.engine
                .exclude(w.sync, None, "d", true, true)
                .await
                .unwrap();
        }
        assert_eq!(text(w.target(), "d").as_deref(), Some("a file of my own"));
    }
}

#[tokio::test]
async fn spec_6_14_an_emptied_file_does_not_outvote_the_one_with_patterns() {
    let w = Setup::new(SyncMode::TwoWay).build();
    put(&w.hub, FILE, "*.log\n");
    put(&w.hub, "d/a.log", "a");
    put(&w.hub, "d/x.txt", "x");
    w.first_run().await;
    tick(&w);
    put(w.target(), FILE, "");
    w.run_yes().await;
    assert_eq!(text(w.target(), "d/a.log"), None, "still left out");
    assert_eq!(text(&w.hub, FILE).as_deref(), Some("*.log\n"));
}

#[tokio::test]
async fn spec_6_14_a_copy_speaks_until_the_file_that_was_edited_replaces_it() {
    // The target's file is edited so that it leaves itself out. It will
    // not reach the hub, so the hub's stays, and so does what it says.
    let w = Setup::new(SyncMode::TwoWay).build();
    put(&w.hub, FILE, "a.txt\n");
    put(&w.hub, "d/x.txt", "x");
    w.first_run().await;
    tick(&w);
    put(w.target(), "d/a.txt", "a");
    put(w.target(), FILE, "*.log\n.syncignore\n");
    for _ in 0..2 {
        assert!(done(&w.run_yes().await));
        assert_eq!(text(&w.hub, "d/a.txt"), None);
        assert_eq!(text(&w.hub, FILE).as_deref(), Some("a.txt\n"));
    }
}

/// The file is deleted on the hub, and written again on the second target.
/// The first target's copy is then silent, though the same words come back to
/// it before the run ends: what it left out is settled as on a first run, and
/// both versions are kept.
#[tokio::test]
async fn spec_6_14_a_silent_copy_is_silent_though_its_words_come_back() {
    let w = Setup::new(SyncMode::TwoWay).targets(2).build();
    put(&w.hub, FILE, "*.txt\n");
    put(&w.hub, "d/b.md", "b");
    w.first_run().await;
    tick(&w);
    put(&w.hub, "d/c.txt", "the hub's");
    put(&w.targets[0], "d/c.txt", "the first target's");
    assert!(done(&w.run().await));
    assert_eq!(text(&w.hub, "d/c.txt").as_deref(), Some("the hub's"));

    tick(&w);
    w.hub.remove(&p(FILE));
    put(&w.targets[1], FILE, "*.txt\n");
    w.run_yes().await;
    let both = ["the first target's", "the hub's"];
    for side in [&w.hub, &w.targets[0]] {
        let files = user_files(side);
        let mut kept: Vec<&str> = files
            .iter()
            .filter(|(path, _)| path.starts_with("d/c"))
            .map(|(_, bytes)| std::str::from_utf8(bytes).unwrap())
            .collect();
        kept.sort_unstable();
        assert_eq!(kept, both);
        assert_eq!(text(side, FILE).as_deref(), Some("*.txt\n"));
    }
    assert_eq!(text(&w.targets[1], "d/c.txt"), None);
    assert!(done(&w.run().await));
}

/// A store that does what it is asked and says it did not: the folder is
/// skipped, its file is whole and under its own name, and nothing of it is
/// left aside.
#[tokio::test(start_paused = true)]
async fn spec_6_15_a_file_that_was_written_unheard_counts() {
    use ferry_store::backend::sim::When;
    for abilities in [
        Abilities::all(),
        Abilities::all().without(Ability::AtomicWrites),
    ] {
        for op in [Op::Write, Op::Rename] {
            for before in [None, Some("*.log\n")] {
                let w = synced(Setup::new(SyncMode::TwoWay).target(abilities)).await;
                if let Some(text) = before {
                    put(w.target(), FILE, text);
                }
                w.target().inject(
                    Fault::fail(injected(ErrorKind::Unreachable))
                        .on(op)
                        .when(When::After),
                );
                let skipped = w.engine.skip_folder(w.sync, Some(w.pair()), "d").await;
                w.target().clear_faults();
                let now = text(w.target(), FILE);
                if skipped.is_ok() {
                    assert_eq!(now.unwrap(), skip_text(before));
                } else {
                    assert_eq!(now.as_deref(), before, "refused, and as it was");
                }
                let beside = w.target().files();
                assert!(beside.keys().all(|path| !path.contains(".~")), "{beside:?}");
            }
        }
    }
}

/// A `.syncignore` that brings names back goes with its folder, and is the
/// last of it to go: a run that is cut off before leaves nothing behind that
/// only this file brought into the sync.
#[tokio::test(start_paused = true)]
async fn spec_6_14_the_file_that_brings_names_back_goes_last() {
    for cut in [Op::Rename, Op::Write] {
        let w = Setup::new(SyncMode::TwoWay).filter("*.log\n").build();
        put(&w.hub, "d/.syncignore", "!*.log\n");
        put(&w.hub, "d/a.log", "a log");
        put(&w.hub, "pad.txt", "pad");
        w.first_run().await;
        assert_eq!(text(w.target(), "d/a.log").as_deref(), Some("a log"));
        // The folder goes on the target. In the second round its file was
        // changed on the hub, and comes back.
        for path in ["d/a.log", "d/.syncignore", "d"] {
            w.target().remove(&p(path));
        }
        if cut == Op::Write {
            put(&w.hub, "d/a.log", "a longer log");
        }
        let store = if cut == Op::Write { w.target() } else { &w.hub };
        store.inject(Fault::fail(injected(ErrorKind::Corrupt)).on(cut));
        w.run().await;
        store.clear_faults();
        assert!(text(&w.hub, FILE).is_some(), "{cut:?}: it waits");
        w.run().await;
        assert_eq!(text(&w.hub, FILE), None, "{cut:?}");
        let log = (cut == Op::Write).then_some("a longer log");
        assert_eq!(text(&w.hub, "d/a.log").as_deref(), log);
        assert_eq!(text(w.target(), "d/a.log").as_deref(), log);
    }
}
