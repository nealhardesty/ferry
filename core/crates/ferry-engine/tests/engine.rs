//! The engine end to end against simulated stores: one test per rule of
//! SPEC §5.5, §6.6–§6.19 that needs a run to show it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};

use common::{MeddlingStores, Setup, World, engine_config, p, put, text, trash_files, user_files};
use ferry_db::{
    ConflictKind, ConflictRule, ItemFilter, ItemState, PageRequest, RunResult, Side, SyncMode,
};
use ferry_engine::plan::Guard;
use ferry_engine::{Approval, ConflictChoice, Engine, Event, Presence, RunOptions, RunReport};
use ferry_store::backend::sim::{Fault, Op, OpSet, When};
use ferry_store::{Abilities, Ability, CancelToken, Error as StoreError, Reason, RelPath};

fn done(report: &ferry_engine::RunReport) -> bool {
    report.run.result == Some(RunResult::Done)
}

// ---- SPEC §6.10: the first run ----------------------------------------------

/// A first run that only copies what a side lacks, and notes what is
/// already the same, applies without asking: in every mode, started by
/// hand or by a schedule.
#[tokio::test]
async fn spec_6_10_a_first_run_that_is_plainly_safe_applies_without_asking() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly] {
        for trigger in [
            ferry_db::RunTrigger::Manual,
            ferry_db::RunTrigger::Scheduled,
        ] {
            let w = World::new(mode);
            put(&w.hub, "a.txt", "alpha");
            put(&w.hub, "docs/b.txt", "beta");
            put(&w.hub, "same.txt", "same");
            put(w.target(), "same.txt", "same");
            let sync = w.db.sync(w.sync).unwrap();
            assert!(!sync.needs_preview && !sync.review_first_run);
            assert!(w.db.pair(w.pair()).unwrap().is_first_run());
            let report = w
                .engine
                .run(w.sync, RunOptions::new(trigger))
                .await
                .unwrap();
            assert!(done(&report), "{mode:?} {trigger:?}: {report:?}");
            assert!(report.pairs[0].guards.is_empty());
            assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
            assert_eq!(text(w.target(), "docs/b.txt").as_deref(), Some("beta"));
            assert_eq!(user_files(&w.hub).len(), 3);
            assert_eq!(user_files(w.target()).len(), 3);
            assert!(trash_files(&w.hub).is_empty() && trash_files(w.target()).is_empty());
            // The first run is over: the snapshot is trusted, and a
            // second run does nothing (P3).
            assert!(!w.db.pair(w.pair()).unwrap().is_first_run());
            let again = w.run().await;
            assert!(done(&again));
            assert_eq!(again.pairs[0].summary.changes, 0);
        }
    }
    // A two-way sync whose hub is the empty side brings everything in.
    let w = World::new(SyncMode::TwoWay);
    put(w.target(), "a.txt", "alpha");
    assert!(done(&w.run().await));
    assert_eq!(text(&w.hub, "a.txt").as_deref(), Some("alpha"));
    // Two empty folders: nothing to ask about, and the pair is settled.
    let w = World::new(SyncMode::TwoWay);
    assert!(done(&w.run().await));
    assert!(!w.db.pair(w.pair()).unwrap().is_first_run());
}

/// With several targets, each pair's first run is judged by itself, and
/// one that must ask holds the whole run before anything is applied
/// (SPEC §6.20, 20).
#[tokio::test]
async fn spec_6_10_one_risky_target_holds_the_first_run_of_all() {
    let w = Setup::new(SyncMode::TwoWay).targets(2).build();
    put(&w.hub, "a.txt", "alpha");
    put(&w.targets[1], "a.txt", "something else altogether");
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert!(stopped.pairs[0].guards.is_empty());
    assert_eq!(
        stopped.pairs[1].guards,
        [Guard::FirstRunConflicts { conflicts: 1 }]
    );
    assert_eq!(text(&w.targets[0], "a.txt"), None, "nothing was applied");
    // Without the difference, both targets are filled without a question.
    let w = Setup::new(SyncMode::TwoWay).targets(2).build();
    put(&w.hub, "a.txt", "alpha");
    put(&w.targets[1], "a.txt", "alpha");
    assert!(done(&w.run().await));
    assert_eq!(text(&w.targets[0], "a.txt").as_deref(), Some("alpha"));
}

#[tokio::test]
async fn spec_6_10_a_first_run_that_would_raise_a_conflict_asks_and_changes_nothing() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly] {
        for rule in [
            ConflictRule::KeepBoth,
            ConflictRule::HubWins,
            ConflictRule::TargetWins,
            ConflictRule::NewestWins,
        ] {
            let w = Setup::new(mode).rule(rule).build();
            put(&w.hub, "a.txt", "alpha");
            put(&w.hub, "both.txt", "hub version");
            put(w.target(), "both.txt", "target version!");
            let (hub, target) = (w.hub.files(), w.target().files());
            // Nobody is there to ask: it waits all the same.
            let report = w
                .engine
                .run(w.sync, RunOptions::new(ferry_db::RunTrigger::Scheduled))
                .await
                .unwrap();
            assert_eq!(
                report.run.result,
                Some(RunResult::StoppedByGuard),
                "{mode:?} {rule:?}"
            );
            assert_eq!(
                report.pairs[0].guards,
                [Guard::FirstRunConflicts { conflicts: 1 }],
                "{mode:?} {rule:?}"
            );
            assert_eq!(report.run.detail.as_deref(), Some("first_run_conflicts"));
            assert_eq!((w.hub.files(), w.target().files()), (hub, target));
            assert!(w.db.pair(w.pair()).unwrap().is_first_run());
            // What stopped it is kept with the run (SPEC §6.9).
            let kept = w.engine.pair_outcomes(report.run.id).unwrap();
            assert_eq!(kept[0].guards, report.pairs[0].guards);
            // Approved, it goes ahead and loses nothing (P1, P8).
            let approved = w
                .engine
                .approve(&report, RunOptions::manual())
                .await
                .unwrap();
            assert!(
                matches!(
                    approved.run.result,
                    Some(RunResult::Done | RunResult::DoneWithIssues)
                ),
                "{mode:?} {rule:?}: {approved:?}"
            );
            let everything: Vec<String> = [&w.hub, w.target()]
                .into_iter()
                .flat_map(|store| {
                    user_files(store)
                        .into_values()
                        .chain(trash_files(store).into_values())
                })
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                .collect();
            for content in ["alpha", "hub version", "target version!"] {
                assert!(
                    everything.iter().any(|c| c == content),
                    "{mode:?} {rule:?}: {content} is gone"
                );
            }
        }
    }
}

#[tokio::test]
async fn spec_6_10_a_first_run_between_two_unrelated_folders_asks_and_changes_nothing() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    put(w.target(), "b.txt", "beta");
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::StoppedByGuard));
    assert_eq!(
        report.pairs[0].guards,
        [Guard::UnrelatedFolders {
            to_hub: 1,
            to_target: 1
        }]
    );
    assert_eq!(report.run.detail.as_deref(), Some("unrelated_folders"));
    assert_eq!(user_files(&w.hub).len(), 1);
    assert_eq!(user_files(w.target()).len(), 1);
    // The plan is kept for the preview.
    let items =
        w.db.run_items(
            report.run.id,
            ItemFilter::default(),
            PageRequest::first(100),
        )
        .unwrap()
        .items;
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.state == ItemState::Planned));
    // Approved, the two are merged.
    let approved = w
        .engine
        .approve(&report, RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&approved), "{approved:?}");
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
    assert_eq!(text(&w.hub, "b.txt").as_deref(), Some("beta"));

    // An add-only sync puts the hub's files beside what the target holds
    // and changes nothing that is there: it does not ask.
    let w = World::new(SyncMode::AddOnly);
    put(&w.hub, "a.txt", "alpha");
    put(w.target(), "b.txt", "beta");
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
    assert_eq!(text(&w.hub, "b.txt"), None);
}

/// The per-sync setting "review the first run before it applies": every
/// first run shows its plan and waits, as all did before D-19.
#[tokio::test]
async fn spec_6_10_a_sync_set_to_review_its_first_run_always_asks() {
    let w = Setup::new(SyncMode::TwoWay).review_first_run().build();
    put(&w.hub, "a.txt", "alpha");
    let report = w
        .engine
        .run(w.sync, RunOptions::new(ferry_db::RunTrigger::Scheduled))
        .await
        .unwrap();
    assert_eq!(report.run.result, Some(RunResult::StoppedByGuard));
    assert_eq!(report.pairs[0].guards, [Guard::FirstRun]);
    assert_eq!(report.run.detail.as_deref(), Some("first_run"));
    assert_eq!(text(w.target(), "a.txt"), None);
    let approved = w
        .engine
        .approve(&report, RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&approved));
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
    // It is about the first run: the next one goes ahead.
    put(&w.hub, "b.txt", "beta");
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "b.txt").as_deref(), Some("beta"));
}

/// A first run that went ahead unasked is still a first run (P8): killed
/// at any store call, what it left in the snapshot is not believed, and
/// nothing is deleted on its word. Nor does the run that finishes it
/// find anything to ask about.
#[tokio::test]
async fn spec_6_10_a_first_run_nobody_approved_deletes_nothing_when_killed_anywhere() {
    let build = || {
        let w = World::new(SyncMode::TwoWay);
        for i in 0..6 {
            put(&w.hub, &format!("d/f{i}.txt"), &format!("file {i}"));
        }
        put(&w.hub, "same.txt", "same");
        put(w.target(), "same.txt", "same");
        put(w.target(), "theirs.txt", "the target's");
        w
    };
    let calls = {
        let w = build();
        let before = w.gate.calls();
        assert!(done(&w.run().await));
        w.gate.calls() - before
    };
    assert!(calls > 12, "{calls}");
    let mut still_first = 0;
    for cut in 0..=calls {
        for after in [false, true] {
            let mut w = build();
            w.gate.arm(cut, after);
            {
                let run = w.engine.run(w.sync, RunOptions::manual());
                tokio::pin!(run);
                tokio::select! {
                    biased;
                    _ = &mut run => {}
                    () = w.gate.tripped() => {}
                }
            }
            w.restart();
            let what = format!("killed at call {cut}, after it: {after}");
            // A file that had arrived is removed from the target. A run
            // that trusted the rows written so far would take that for a
            // deletion and remove it from the hub.
            let first = w.db.pair(w.pair()).unwrap().is_first_run();
            let arrived = user_files(w.target())
                .into_keys()
                .find(|path| path.starts_with("d/"));
            if let (true, Some(path)) = (first, arrived) {
                still_first += 1;
                w.target().remove(&p(&path));
            }
            let mut quiet = false;
            for _ in 0..4 {
                let report = w.run().await;
                assert!(done(&report), "{what}: {report:?}");
                if report.pairs[0].summary.changes == 0 {
                    quiet = true;
                    break;
                }
            }
            assert!(quiet, "{what}: the sync never settled");
            assert_eq!(user_files(&w.hub).len(), 8, "{what}");
            assert_eq!(user_files(&w.hub), user_files(w.target()), "{what}");
            assert!(
                trash_files(&w.hub).is_empty() && trash_files(w.target()).is_empty(),
                "{what}"
            );
            assert!(w.open_conflicts().is_empty(), "{what}");
        }
    }
    assert!(still_first > 5, "the kills never fell inside the first run");
}

/// SPEC §6.9: the first listing of a newly picked folder on iOS can come
/// back empty though the folder is full. A first run made from such a
/// listing goes ahead unasked, since all it plans is copies to a side
/// that "lacks" the files. It must overwrite nothing: every copy checks
/// that its destination is still absent (SPEC §6.6).
#[tokio::test]
async fn spec_6_10_a_first_run_from_a_wrongly_empty_listing_overwrites_nothing() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly] {
        let w = World::new(mode);
        put(&w.hub, "a.txt", "the hub's own a");
        put(&w.hub, "only-hub.txt", "hub only");
        put(w.target(), "a.txt", "the target's a, another file");
        put(w.target(), "only-target.txt", "target only");
        let hub_before = user_files(&w.hub);
        w.hub_blind.store(true, std::sync::atomic::Ordering::SeqCst);
        let blind = w.run().await;
        // What the hub held is exactly as it was, whatever the run made
        // of it, and nothing of the target's is gone.
        for (path, content) in &hub_before {
            assert_eq!(
                user_files(&w.hub).get(path),
                Some(content),
                "{mode:?}: {path} on the hub, after {blind:?}"
            );
        }
        assert!(trash_files(&w.hub).is_empty(), "{mode:?}");
        assert!(trash_files(w.target()).is_empty(), "{mode:?}");
        assert_eq!(
            text(w.target(), "a.txt").as_deref(),
            Some("the target's a, another file"),
            "{mode:?}"
        );
        assert_eq!(
            text(w.target(), "only-target.txt").as_deref(),
            Some("target only"),
            "{mode:?}"
        );
        // Listed truthfully, the next run sees the two versions of a.txt
        // for the conflict they are, and loses neither.
        w.hub_blind
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let mut report = w.run().await;
        if report.run.result == Some(RunResult::StoppedByGuard) {
            report = w
                .engine
                .approve(&report, RunOptions::manual())
                .await
                .unwrap();
        }
        assert!(
            matches!(
                report.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "{mode:?}: {report:?}"
        );
        let everything: Vec<String> = [&w.hub, w.target()]
            .into_iter()
            .flat_map(|store| {
                user_files(store)
                    .into_values()
                    .chain(trash_files(store).into_values())
            })
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .collect();
        for content in [
            "the hub's own a",
            "hub only",
            "the target's a, another file",
            "target only",
        ] {
            assert!(
                everything.iter().any(|c| c == content),
                "{mode:?}: {content} is gone"
            );
        }
    }
}

#[tokio::test]
async fn spec_6_10_approved_first_run_merges_and_never_deletes() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    put(&w.hub, "same.txt", "same");
    put(w.target(), "b.txt", "beta");
    put(w.target(), "same.txt", "same");
    put(&w.hub, "both.txt", "hub version");
    put(w.target(), "both.txt", "target version!");
    let stopped = w.run().await;
    let report = w
        .engine
        .approve(&stopped, RunOptions::manual())
        .await
        .unwrap();
    assert_eq!(
        report.run.result,
        Some(RunResult::DoneWithIssues),
        "{report:?}"
    );
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
    assert_eq!(text(&w.hub, "b.txt").as_deref(), Some("beta"));
    // Differing files on both sides: a conflict, keep both.
    assert_eq!(text(&w.hub, "both.txt").as_deref(), Some("hub version"));
    assert_eq!(text(w.target(), "both.txt").as_deref(), Some("hub version"));
    let copies: Vec<_> = user_files(&w.hub)
        .into_iter()
        .filter(|(path, _)| path.contains("conflict"))
        .collect();
    assert_eq!(copies.len(), 1, "{:?}", user_files(&w.hub));
    assert_eq!(&copies[0].1[..], b"target version!");
    // Nothing went to trash: a first run never deletes (P2).
    assert!(trash_files(&w.hub).is_empty());
    assert!(trash_files(w.target()).is_empty());
    assert_eq!(user_files(&w.hub), user_files(w.target()));
    // And the next run has nothing to do (P3).
    let again = w.run().await;
    assert!(done(&again), "{again:?}");
    assert_eq!(again.pairs[0].summary.changes, 0);
}

#[tokio::test]
async fn spec_6_10_mirror_first_run_leaves_the_targets_own_files() {
    let w = World::new(SyncMode::Mirror);
    put(&w.hub, "a.txt", "alpha");
    put(w.target(), "mine.txt", "only here");
    w.first_run().await;
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
    assert_eq!(text(w.target(), "mine.txt").as_deref(), Some("only here"));
    assert_eq!(
        text(&w.hub, "mine.txt"),
        None,
        "a mirror never changes the hub"
    );
}

// ---- SPEC §6.2: the modes, through a run -------------------------------------

#[tokio::test]
async fn spec_6_2_two_way_carries_edits_and_deletions_both_ways() {
    let w = World::new(SyncMode::TwoWay);
    for name in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"] {
        put(&w.hub, &format!("{name}.txt"), name);
    }
    w.first_run().await;
    put(&w.hub, "a.txt", "a edited in hub");
    put(w.target(), "b.txt", "b edited in target");
    w.hub.remove(&p("c.txt"));
    w.target().remove(&p("d.txt"));
    put(w.target(), "new.txt", "new");
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(
        text(w.target(), "a.txt").as_deref(),
        Some("a edited in hub")
    );
    assert_eq!(text(&w.hub, "b.txt").as_deref(), Some("b edited in target"));
    assert_eq!(text(w.target(), "c.txt"), None);
    assert_eq!(text(&w.hub, "d.txt"), None);
    assert_eq!(text(&w.hub, "new.txt").as_deref(), Some("new"));
    assert_eq!(user_files(&w.hub), user_files(w.target()));
    // Every replaced or deleted version is in trash (P1).
    let hub_trash: Vec<_> = trash_files(&w.hub).into_values().collect();
    let target_trash: Vec<_> = trash_files(w.target()).into_values().collect();
    assert!(hub_trash.iter().any(|b| &b[..] == b"b"));
    assert!(hub_trash.iter().any(|b| &b[..] == b"d"));
    assert!(target_trash.iter().any(|b| &b[..] == b"a"));
    assert!(target_trash.iter().any(|b| &b[..] == b"c"));
    assert_eq!(w.trash(w.pair()).len(), 4);
    let again = w.run().await;
    assert!(done(&again));
    assert_eq!(again.pairs[0].summary.changes, 0);
}

#[tokio::test]
async fn spec_6_2_mirror_never_changes_the_hub() {
    let w = World::new(SyncMode::Mirror);
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), &format!("file {i}"));
    }
    w.first_run().await;
    let hub_before = w.hub.files();
    put(w.target(), "f1.txt", "changed in target");
    w.target().remove(&p("f2.txt"));
    put(w.target(), "extra.txt", "extra");
    let calls = w.hub.count(Op::Write) + w.hub.count(Op::Delete) + w.hub.count(Op::Rename);
    let report = w.run().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    assert_eq!(w.hub.files(), hub_before, "P5");
    assert_eq!(
        w.hub.count(Op::Write) + w.hub.count(Op::Delete) + w.hub.count(Op::Rename),
        calls,
        "P5: no change was even attempted on the hub"
    );
    // The target is made like the hub again; its own version is in trash.
    assert_eq!(text(w.target(), "f1.txt").as_deref(), Some("file 1"));
    assert_eq!(text(w.target(), "f2.txt").as_deref(), Some("file 2"));
    assert!(
        trash_files(w.target())
            .values()
            .any(|b| &b[..] == b"changed in target")
    );
}

#[tokio::test]
async fn spec_6_2_add_only_never_deletes_or_overwrites() {
    let w = World::new(SyncMode::AddOnly);
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), &format!("file {i}"));
    }
    w.first_run().await;
    w.hub.remove(&p("f1.txt"));
    put(&w.hub, "f2.txt", "edited in hub");
    put(&w.hub, "new.txt", "new");
    put(w.target(), "f3.txt", "edited in target");
    let report = w.run().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    // The hub's deletion does not reach the target (P6).
    assert_eq!(text(w.target(), "f1.txt").as_deref(), Some("file 1"));
    // The hub's edit does, and the version it replaces is in trash.
    assert_eq!(text(w.target(), "f2.txt").as_deref(), Some("edited in hub"));
    assert_eq!(
        trash_files(w.target()).into_values().collect::<Vec<_>>(),
        vec![ferry_store::Bytes::from_static(b"file 2")]
    );
    // The target's own edit is left, and nothing flows back (P5).
    assert_eq!(
        text(w.target(), "f3.txt").as_deref(),
        Some("edited in target")
    );
    assert_eq!(text(&w.hub, "f3.txt").as_deref(), Some("file 3"));
    assert_eq!(text(w.target(), "new.txt").as_deref(), Some("new"));
    assert_eq!(w.target().count(Op::Delete), 0);
    // Deleting the hub's copy later still leaves the target's.
    w.hub.remove(&p("f2.txt"));
    w.run().await;
    assert_eq!(text(w.target(), "f2.txt").as_deref(), Some("edited in hub"));
}

// ---- SPEC §6.7: conflicts -----------------------------------------------------

#[tokio::test]
async fn spec_6_7_both_changed_keeps_both() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "doc.txt", "original");
    w.first_run().await;
    put(&w.hub, "doc.txt", "hub edit");
    put(w.target(), "doc.txt", "target edit!");
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some("hub edit"));
    assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("hub edit"));
    let hub_files = user_files(&w.hub);
    let copy = hub_files
        .iter()
        .find(|(path, _)| path.contains("(conflict"))
        .expect("a conflict copy");
    assert_eq!(&copy.1[..], b"target edit!");
    assert!(
        copy.0.ends_with(".txt"),
        "the extension is kept: {}",
        copy.0
    );
    assert_eq!(hub_files, user_files(w.target()));
    // Recorded, already settled.
    assert!(w.open_conflicts().is_empty());
    assert_eq!(report.pairs[0].conflicts, 1);
    assert!(done(&w.run().await));
}

#[tokio::test]
async fn spec_6_7_newest_wins_puts_the_loser_in_trash() {
    let w = Setup::new(SyncMode::TwoWay)
        .rule(ConflictRule::NewestWins)
        .build();
    put(&w.hub, "doc.txt", "original");
    w.first_run().await;
    put(&w.hub, "doc.txt", "hub edit");
    w.target().advance_clock(3_600_000);
    put(w.target(), "doc.txt", "target edit, later");
    let report = w.run().await;
    assert_eq!(
        report.run.result,
        Some(RunResult::DoneWithIssues),
        "{report:?}"
    );
    assert_eq!(
        text(&w.hub, "doc.txt").as_deref(),
        Some("target edit, later")
    );
    assert!(trash_files(&w.hub).values().any(|b| &b[..] == b"hub edit"));
}

#[tokio::test]
async fn spec_6_7_edit_against_delete_keeps_the_edit() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "doc.txt", "original");
    put(&w.hub, "other.txt", "other");
    w.first_run().await;
    w.hub.remove(&p("doc.txt"));
    put(w.target(), "doc.txt", "edited after all");
    let report = w.run().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some("edited after all"));
    assert_eq!(
        text(w.target(), "doc.txt").as_deref(),
        Some("edited after all")
    );
}

#[tokio::test]
async fn spec_6_7_an_empty_replacement_asks_and_the_inbox_settles_it() {
    for choice in [
        ConflictChoice::KeepHub,
        ConflictChoice::KeepTarget,
        ConflictChoice::KeepBoth,
    ] {
        let w = World::new(SyncMode::TwoWay);
        put(&w.hub, "doc.txt", "original");
        w.first_run().await;
        // A failed write elsewhere, usually: the file is suddenly empty.
        put(&w.hub, "doc.txt", "");
        let report = w.run().await;
        assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
        assert_eq!(report.pairs[0].open_conflicts, 1);
        // Nothing moved.
        assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some(""));
        assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("original"));
        let open = w.open_conflicts();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].kind, ConflictKind::EmptyReplacement);
        // A second run meets the same conflict and does not raise another.
        w.run().await;
        assert_eq!(w.open_conflicts().len(), 1);
        assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("original"));

        assert!(w.engine.resolve_conflict(open[0].id, choice).await.unwrap());
        assert!(w.open_conflicts().is_empty(), "{choice:?}");
        match choice {
            ConflictChoice::KeepHub => {
                assert_eq!(text(w.target(), "doc.txt").as_deref(), Some(""));
                assert!(
                    trash_files(w.target())
                        .values()
                        .any(|b| &b[..] == b"original")
                );
            }
            ConflictChoice::KeepTarget => {
                assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some("original"));
                assert_eq!(trash_files(&w.hub).len(), 1);
            }
            ConflictChoice::KeepBoth => {
                assert!(
                    user_files(w.target())
                        .iter()
                        .any(|(path, b)| path.contains("(conflict") && &b[..] == b"original")
                );
            }
        }
        let after = w.run().await;
        assert!(
            matches!(
                after.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "{choice:?}: {after:?}"
        );
        assert_eq!(user_files(&w.hub), user_files(w.target()), "{choice:?}");
        assert!(w.open_conflicts().is_empty(), "{choice:?}");
        let quiet = w.run().await;
        assert!(done(&quiet), "{choice:?}: {quiet:?}");
    }
}

// ---- SPEC §6.9: guards --------------------------------------------------------

#[tokio::test]
async fn spec_6_9_too_many_deletions_stop_the_run_until_approved() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..40 {
        put(&w.hub, &format!("f{i:02}.txt"), &format!("file {i}"));
    }
    w.first_run().await;
    for i in 0..20 {
        w.hub.remove(&p(&format!("f{i:02}.txt")));
    }
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert!(matches!(
        stopped.pairs[0].guards[0],
        Guard::TooManyDeletes {
            side: Side::Target,
            removes: 20,
            ..
        }
    ));
    assert_eq!(user_files(w.target()).len(), 40, "nothing was applied");

    // More deletions since the plan was shown: approval does not cover them.
    w.hub.remove(&p("f20.txt"));
    let again = w
        .engine
        .approve(&stopped, RunOptions::manual())
        .await
        .unwrap();
    assert_eq!(again.run.result, Some(RunResult::StoppedByGuard));
    assert_eq!(user_files(w.target()).len(), 40);

    let report = w
        .engine
        .approve(&again, RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&report), "{report:?}");
    assert_eq!(user_files(w.target()).len(), 19);
    assert_eq!(trash_files(w.target()).len(), 21);
}

#[tokio::test]
async fn spec_6_9_an_empty_side_stops_the_run() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..5 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    // The hub comes back empty, and it is the same folder: someone
    // emptied it. Not a question of which folder it is (SPEC §6.19).
    for path in w.hub.files().keys() {
        w.hub.remove(&p(path));
    }
    let report = w.run().await;
    assert_eq!(
        report.run.result,
        Some(RunResult::StoppedByGuard),
        "{report:?}"
    );
    assert_eq!(
        report.pairs[0].guards,
        [Guard::EmptySide { side: Side::Hub }],
        "{report:?}"
    );
    assert_eq!(user_files(w.target()).len(), 5);
    assert!(trash_files(w.target()).is_empty());
}

#[tokio::test]
async fn spec_6_19_a_replaced_folder_is_noticed_and_never_deletes() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..5 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    // Another folder altogether now answers at the target's address.
    w.target().replace_root();
    for path in w.target().files().keys() {
        w.target().remove(&p(path));
    }
    put(w.target(), "stranger.txt", "not ours");
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert!(
        stopped.pairs[0]
            .guards
            .contains(&Guard::Identity { side: Side::Target }),
        "{stopped:?}"
    );
    // Approved, it is a first run: it merges, it does not delete.
    let report = w
        .engine
        .approve(&stopped, RunOptions::manual())
        .await
        .unwrap();
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    assert_eq!(user_files(&w.hub).len(), 6);
    assert_eq!(user_files(w.target()).len(), 6);
    assert!(trash_files(&w.hub).is_empty());
    // Approving took the folder that is there for the sync's own: the
    // next run has nothing to ask.
    assert!(done(&w.run().await));
}

/// What the database remembers of each top folder of the one pair.
fn remembered(w: &World) -> (Option<String>, Option<String>) {
    let pair = w.db.pair(w.pair()).unwrap();
    (pair.hub_marker, pair.target_marker)
}

/// Every path a store holds, folders included.
fn everything(store: &ferry_store::backend::sim::SimStore) -> Vec<String> {
    store
        .tree()
        .keys()
        .map(|path| path.as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn spec_6_19_a_sync_writes_nothing_of_its_own_to_either_folder() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    put(w.target(), "b.txt", "beta");
    assert!(remembered(&w) == (None, None));
    w.first_run().await;
    assert!(done(&w.run().await));
    // Two files went in; each side holds those two and nothing else.
    for store in [&w.hub, w.target()] {
        assert_eq!(everything(store), ["a.txt", "b.txt"]);
    }
    // The database holds the ID of each top folder, and says of each
    // location that it is recognised by one.
    let (hub, target) = remembered(&w);
    assert!(hub.is_some() && target.is_some(), "{hub:?} {target:?}");
    for location in w.db.locations().unwrap() {
        let marker = location.marker.expect("an ID for each side");
        assert_eq!(marker.kind, ferry_db::MarkerKind::StoreId);
    }
    // Reset forgets them with the snapshot; the next first run reads
    // them again.
    w.engine.reset_sync(w.sync).unwrap();
    assert!(remembered(&w) == (None, None));
    w.first_run().await;
    assert_eq!(remembered(&w), (hub, target));
}

/// An unmounted share: the server answers with the empty folder the
/// share was mounted on. It lists, it is empty, and it is another folder.
#[tokio::test]
async fn spec_6_19_an_unmounted_share_is_another_folder_and_nothing_is_deleted() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
        let w = World::new(mode);
        for i in 0..8 {
            put(&w.hub, &format!("f{i}.txt"), "x");
        }
        w.first_run().await;
        w.hub.replace_root();
        for path in w.hub.files().keys() {
            w.hub.remove(&p(path));
        }
        let stopped = w.run().await;
        assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
        assert!(
            stopped.pairs[0]
                .guards
                .contains(&Guard::Identity { side: Side::Hub }),
            "{stopped:?}"
        );
        assert_eq!(user_files(w.target()).len(), 8, "{mode:?}");
        // Even approved, the run is a first run: it copies back, it does
        // not carry the emptiness across (P8).
        let report = w
            .engine
            .approve(&stopped, RunOptions::manual())
            .await
            .unwrap();
        // (A mirror keeps what its target holds and raises it, SPEC §6.20, 7.)
        assert!(
            matches!(
                report.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "{report:?}"
        );
        assert_eq!(user_files(w.target()).len(), 8, "{mode:?}");
        assert!(trash_files(w.target()).is_empty());
    }
}

/// The same folder with other content is not another folder: nothing is
/// asked about identity, and the ordinary rules apply.
#[tokio::test]
async fn spec_6_19_the_same_folder_changed_is_not_another_folder() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..8 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    w.hub.remove(&p("f0.txt"));
    put(&w.hub, "new.txt", "n");
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(user_files(w.target()).len(), 8);
    assert!(w.target().get(&p("f0.txt")).is_none());
}

/// A store that gave IDs and gives them no longer cannot vouch for the
/// folder: the run asks. Approved, the side has no ID from then on.
#[tokio::test]
async fn spec_6_19_a_store_that_stops_giving_ids_is_asked_about_once() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..5 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    w.target().set_ability(Ability::StableIds, false);
    let stopped = w.run().await;
    assert_eq!(
        stopped.pairs[0].guards,
        [Guard::Identity { side: Side::Target }],
        "{stopped:?}"
    );
    let report = w
        .engine
        .approve(&stopped, RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&report), "{report:?}");
    let (hub, target) = remembered(&w);
    assert!(hub.is_some() && target.is_none());
    assert!(done(&w.run().await));
    assert_eq!(user_files(w.target()).len(), 5);
    // And one that begins to give them is remembered without a question:
    // the snapshot was trusted already.
    w.target().set_ability(Ability::StableIds, true);
    assert!(done(&w.run().await));
    assert!(remembered(&w).1.is_some());
    w.target().replace_root();
    let stopped = w.run().await;
    assert_eq!(
        stopped.pairs[0].guards,
        [Guard::Identity { side: Side::Target }]
    );
}

/// A sync from before this rule has a trusted snapshot and no ID
/// remembered. Its next run remembers the IDs and asks nothing.
#[tokio::test]
async fn spec_6_19_a_sync_with_no_id_remembered_takes_the_folder_it_finds() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..5 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    let before = remembered(&w);
    w.db.establish_snapshot(w.pair(), None, None, 9).unwrap();
    assert!(!w.db.pair(w.pair()).unwrap().is_first_run());
    w.hub.remove(&p("f0.txt"));
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert!(w.target().get(&p("f0.txt")).is_none());
    assert_eq!(remembered(&w), before);
    // A preview remembers nothing: it changes nothing at all.
    w.db.establish_snapshot(w.pair(), None, None, 9).unwrap();
    w.engine
        .preview(w.sync, &ferry_engine::trigger::Environment::default())
        .await
        .unwrap();
    assert!(remembered(&w) == (None, None));
}

/// A side whose store keeps no IDs (WebDAV, S3) has nothing to be
/// recognised by. What protects it is SPEC §6.9 alone, and this is
/// exactly how far that goes.
#[tokio::test]
async fn spec_6_19_a_side_with_no_id_is_guarded_by_the_deletion_rules_alone() {
    let build = || async {
        let mut abilities = Abilities::all();
        abilities.set(Ability::StableIds, false);
        let w = Setup::new(SyncMode::TwoWay).target(abilities).build();
        for i in 0..20 {
            put(&w.hub, &format!("f{i:02}.txt"), "x");
        }
        w.first_run().await;
        assert!(remembered(&w).1.is_none());
        assert_eq!(everything(w.target()).len(), 20);
        w
    };
    // Swapped for an empty folder: stopped, as an empty side.
    let w = build().await;
    w.target().replace_root();
    for path in w.target().files().keys() {
        w.target().remove(&p(path));
    }
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert!(
        stopped.pairs[0]
            .guards
            .contains(&Guard::EmptySide { side: Side::Target }),
        "{stopped:?}"
    );
    assert_eq!(user_files(&w.hub).len(), 20);

    // Swapped for a folder of other files: stopped, as too many deletions.
    let w = build().await;
    for path in w.target().files().keys() {
        w.target().remove(&p(path));
    }
    put(w.target(), "stranger.txt", "not ours");
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert!(
        stopped.pairs[0].guards.iter().any(|guard| matches!(
            guard,
            Guard::TooManyDeletes {
                side: Side::Hub,
                ..
            }
        )),
        "{stopped:?}"
    );
    assert_eq!(user_files(&w.hub).len(), 20);

    // What it lacks: a folder swapped for one that holds nearly the same
    // files (an older copy, say) is not noticed. The few files it lacks
    // are taken for deleted, under the limit, and go to trash on the
    // other side. Nothing is destroyed (P1); nothing is asked either.
    let w = build().await;
    w.target().replace_root();
    w.target().remove(&p("f00.txt"));
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert!(w.hub.get(&p("f00.txt")).is_none());
    assert_eq!(trash_files(&w.hub).len(), 1);
}

// ---- SPEC §6.6, §6.13: interruption and failure --------------------------------

#[tokio::test]
async fn spec_6_13_a_run_cut_off_anywhere_is_finished_by_the_next() {
    // Find how many calls a whole run makes, then cut it after every
    // possible number of them (P4).
    let build = || {
        let w = World::new(SyncMode::TwoWay);
        for i in 0..6 {
            put(
                &w.hub,
                &format!("dir/f{i}.txt"),
                &format!("file {i} original"),
            );
        }
        w
    };
    let change = |w: &World| {
        put(&w.hub, "dir/f0.txt", "hub edit");
        put(w.target(), "dir/f1.txt", "target edit");
        w.hub.remove(&p("dir/f2.txt"));
        put(&w.hub, "new/deep/n.txt", "new file");
        put(&w.hub, "dir/f3.txt", "both hub");
        put(w.target(), "dir/f3.txt", "both target!");
    };
    let reference = {
        let w = build();
        w.first_run().await;
        change(&w);
        let before = w.target().calls();
        let report = w.run().await;
        assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
        (w.target().calls() - before, user_files(&w.hub))
    };
    let (calls, expected) = reference;
    assert!(calls > 10);
    for cut in 0..=calls {
        let w = build();
        w.first_run().await;
        change(&w);
        w.target()
            .fail_after(cut, StoreError::unreachable("the network went away"));
        let broken = w.run().await;
        assert_ne!(broken.run.result, None);
        w.target().clear_faults();
        w.engine.recover().unwrap();
        let mut last = None;
        for _ in 0..4 {
            let report = w.run().await;
            let quiet = done(&report) && report.pairs[0].summary.changes == 0;
            last = Some(report);
            if quiet {
                break;
            }
        }
        let last = last.unwrap();
        assert!(done(&last), "cut {cut}: {last:?}");
        assert_eq!(user_files(&w.hub), user_files(w.target()), "cut {cut}");
        assert_eq!(
            user_files(&w.hub).keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "cut {cut}"
        );
        // No temporary file is left anywhere.
        for store in [&w.hub, w.target()] {
            assert!(
                !store.files().keys().any(|path| path.contains(".~tmp-")),
                "cut {cut}: {:?}",
                store.files().keys().collect::<Vec<_>>()
            );
        }
    }
}

#[tokio::test]
async fn spec_6_13_an_unreachable_target_is_waiting_not_failed() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    put(&w.hub, "b.txt", "beta");
    w.stores.set_down(w.target_locations[0], true);
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    w.stores.set_down(w.target_locations[0], false);
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "b.txt").as_deref(), Some("beta"));
}

#[tokio::test]
async fn spec_6_13_five_unreachable_items_in_a_row_pause_the_run() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    for i in 0..30 {
        put(&w.hub, &format!("n{i:02}.txt"), "new");
    }
    w.target()
        .inject(Fault::fail(StoreError::unreachable("gone")).on(Op::Write));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    assert!(report.pairs[0].failed >= 5 && report.pairs[0].failed < 30);
    w.target().clear_faults();
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

#[tokio::test]
async fn spec_6_13_a_transient_error_is_retried() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    put(&w.hub, "b.txt", "beta");
    w.target().inject(Fault::transient().on(Op::Write).times(2));
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(w.target(), "b.txt").as_deref(), Some("beta"));
}

/// A server says "conflict" also of a file that somebody has open (SMB's
/// sharing violation). That is a file to come back to, and never two
/// versions of one: no conflict, no copy beside it, nothing trashed.
#[tokio::test]
async fn spec_6_13_a_file_that_is_open_elsewhere_makes_no_conflict_copy() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    for target in [Abilities::all(), plain] {
        for fresh in [false, true] {
            let w = Setup::new(SyncMode::TwoWay).target(target).build();
            put(&w.hub, "kept.txt", "kept");
            if !fresh {
                put(&w.hub, "doc.txt", "original");
            }
            w.first_run().await;
            put(&w.hub, "doc.txt", "edited on the hub");
            let open = StoreError::conflict("the file is open elsewhere").with_retryable(true);
            w.target()
                .inject(Fault::fail(open).on(OpSet::MUTATING).at(&p("doc.txt")));
            let before = user_files(w.target());
            let report = w.run().await;
            let what = format!("fresh {fresh}, {target:?}: {report:?}");
            assert_eq!(report.pairs[0].conflicts, 0, "{what}");
            assert_eq!(user_files(w.target()), before, "{what}");
            assert_eq!(user_files(&w.hub).len(), 2, "{what}");
            assert!(trash_files(&w.hub).is_empty(), "{what}");
            assert!(trash_files(w.target()).is_empty(), "{what}");
            // Once it is closed, the edit arrives.
            w.target().clear_faults();
            let report = w.run().await;
            assert!(done(&report), "{report:?}");
            assert_eq!(
                text(w.target(), "doc.txt").as_deref(),
                Some("edited on the hub")
            );
            assert_eq!(user_files(&w.hub), user_files(w.target()));
        }
    }
}

#[tokio::test]
async fn spec_6_13_refused_credentials_stop_the_run() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    for i in 0..10 {
        put(&w.hub, &format!("n{i}.txt"), "new");
    }
    w.target()
        .inject(Fault::fail(StoreError::auth("token expired")).on(Op::Write));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Failed), "{report:?}");
    assert_eq!(report.run.error_code.as_deref(), Some("auth"));
    assert_eq!(report.pairs[0].failed, 1, "it stopped at the first");
}

#[tokio::test(start_paused = true)]
async fn spec_6_6_a_run_can_be_cancelled_and_resumed() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    for i in 0..20 {
        put(&w.hub, &format!("n{i:02}.txt"), &"x".repeat(200_000));
    }
    w.target().set_latency(std::time::Duration::from_millis(5));
    let cancel = CancelToken::new();
    let mut events = w.engine.subscribe();
    let engine = w.engine.clone();
    let sync = w.sync;
    let options = RunOptions::manual().with_cancel(cancel.clone());
    let task = tokio::spawn(async move { engine.run(sync, options).await });
    // Cancel as soon as the third file has finished.
    let mut finished = 0;
    while let Ok(event) = events.recv().await {
        if matches!(event, Event::ItemFinished { .. }) {
            finished += 1;
            if finished == 3 {
                cancel.cancel();
                break;
            }
        }
    }
    let report = task.await.unwrap().unwrap();
    assert_eq!(report.run.result, Some(RunResult::Failed));
    assert_eq!(report.run.error_code.as_deref(), Some("cancelled"));
    let there = user_files(w.target()).len();
    assert!((3..21).contains(&there), "{there}");
    assert!(
        !w.target()
            .files()
            .keys()
            .any(|path| path.contains(".~tmp-"))
    );
    w.target().set_latency(std::time::Duration::ZERO);
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

/// SPEC §15.1: the system's deadline is not a person's cancellation. The
/// run it cuts off is waiting, loses nothing, and is finished by the next.
#[tokio::test(start_paused = true)]
async fn spec_15_1_a_run_the_deadline_cuts_off_is_waiting_and_the_next_finishes_it() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    for i in 0..20 {
        put(&w.hub, &format!("n{i:02}.txt"), &"x".repeat(200_000));
    }
    w.target().set_latency(std::time::Duration::from_millis(5));
    let cancel = CancelToken::new();
    let out_of_time = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut events = w.engine.subscribe();
    let engine = w.engine.clone();
    let sync = w.sync;
    let options = RunOptions::new(ferry_db::RunTrigger::Scheduled)
        .with_cancel(cancel.clone())
        .with_out_of_time(out_of_time.clone());
    let task = tokio::spawn(async move { engine.run(sync, options).await });
    let mut finished = 0;
    while let Ok(event) = events.recv().await {
        if matches!(event, Event::ItemFinished { .. }) {
            finished += 1;
            if finished == 3 {
                out_of_time.store(true, std::sync::atomic::Ordering::Relaxed);
                cancel.cancel();
                break;
            }
        }
    }
    let report = task.await.unwrap().unwrap();
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    assert_eq!(report.run.detail.as_deref(), Some("out_of_time"));
    assert_eq!(report.run.error_code, None, "nothing failed");
    assert_eq!(report.pairs[0].detail.as_deref(), Some("out_of_time"));
    let there = user_files(w.target()).len();
    assert!((3..21).contains(&there), "{there}");
    assert!(
        !w.target()
            .files()
            .keys()
            .any(|path| path.contains(".~tmp-")),
        "a cut-off run leaves no temporary file"
    );
    // What it did is recorded, and the sync still owes the run.
    assert!(report.run.counts.files_to_target >= 3);
    let attempt = ferry_engine::schedule::Attempt::from(&report.run);
    assert!(!attempt.settles());
    w.target().set_latency(std::time::Duration::ZERO);
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(user_files(&w.hub), user_files(w.target()));
}

/// SPEC §16.3: a condition known before the run starts is the one named,
/// and no store is asked for while every target is held by one.
#[tokio::test]
async fn spec_16_3_a_condition_known_beforehand_is_named_before_any_store_is_opened() {
    use ferry_engine::trigger::{Environment, Happening};
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    let mut spec = ferry_db::SyncSpec::new("Test", w.hub_location, SyncMode::TwoWay);
    spec.conditions = Some(serde_json::json!({ "wifi_only": false, "charging": true }));
    spec.triggers = serde_json::json!([{ "scheduled": { "every": { "minutes": 60 } } }]);
    w.db.update_sync(w.sync, &spec, 1).unwrap();
    let now = 1_800_000_000_000;
    w.set_clock(now);

    // On battery, with a hub that would not answer if it were asked.
    let on_battery = Environment {
        charging: Some(false),
        ..Environment::default()
    };
    w.stores.set_down(w.hub_location, true);
    assert_eq!(
        w.engine.held_by(w.sync, &on_battery).unwrap(),
        Some(ferry_engine::trigger::Unmet::NotCharging)
    );
    let options = RunOptions::new(ferry_db::RunTrigger::Scheduled).with_environment(on_battery);
    let report = w.engine.run(w.sync, options).await.unwrap();
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    assert_eq!(report.run.detail.as_deref(), Some("not_charging"));
    w.stores.set_down(w.hub_location, false);

    // The run that waited settled nothing: the firing is still owed, at
    // once, since power can be seen beforehand.
    w.set_clock(now + 60_000);
    let standing = w.engine.standing(w.sync, Happening::Tick, None, 0).unwrap();
    assert_eq!(standing.due, Some(ferry_db::RunTrigger::Scheduled));
    assert_eq!(standing.last_wait.as_deref(), Some("not_charging"));
    assert_eq!(standing.unsettled, 1);
    assert_eq!(
        w.engine.due(Happening::Tick, 0).unwrap(),
        [(w.sync, ferry_db::RunTrigger::Scheduled)]
    );

    // On power it runs, and then the schedule moves on.
    let on_power = Environment {
        charging: Some(true),
        ..Environment::default()
    };
    assert_eq!(w.engine.held_by(w.sync, &on_power).unwrap(), None);
    let options = RunOptions::new(ferry_db::RunTrigger::Scheduled).with_environment(on_power);
    let report = w.engine.run(w.sync, options).await.unwrap();
    assert!(done(&report), "{report:?}");
    let standing = w.engine.standing(w.sync, Happening::Tick, None, 0).unwrap();
    assert_eq!(standing.due, None);
    assert_eq!(standing.next_fire, Some(report.run.started_at + 3_600_000));
}

/// SPEC §5.7, §7: a run that left files over, or was cut off, is made again
/// by itself. It is a run like any other: a conflict stays a conflict, the
/// guards hold, and what no run can mend is not tried for ever.
#[tokio::test]
async fn spec_5_7_a_run_made_again_by_itself_takes_nothing_from_anybody() {
    use ferry_engine::Clock as _;
    use ferry_engine::trigger::Happening;
    const MINUTE: i64 = 60_000;
    let w = World::new(SyncMode::TwoWay);
    for n in 0..20 {
        put(&w.hub, &format!("{n}.txt"), "the same");
    }
    put(&w.hub, "held.txt", "first");
    w.first_run().await;
    let mut spec = ferry_db::SyncSpec::new("Test", w.hub_location, SyncMode::TwoWay);
    spec.triggers = serde_json::json!([{ "on_change": { "delay_secs": 0 } }]);
    w.db.update_sync(w.sync, &spec, 1).unwrap();
    let standing = || w.engine.standing(w.sync, Happening::Tick, None, 0).unwrap();
    assert_eq!(standing().next_by_itself(), None);

    // A program holds the file.
    let held = || Fault::fail(StoreError::permission("held")).on(Op::Read);
    put(&w.hub, "held.txt", "edited here");
    w.hub.inject(held().at(&p("held.txt")));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    assert_eq!(report.run.counts.failed, 1);
    let again = standing().left_over_at.expect("a time");
    assert_eq!(again, report.run.ended_at.unwrap() + 5 * MINUTE);

    // Before the time comes, somebody edits the other copy too.
    put(w.target(), "held.txt", "edited there as well");
    w.hub.clear_faults();
    w.set_clock(again);
    assert_eq!(standing().due, Some(ferry_db::RunTrigger::OnChange));
    let report = w.run().await;
    assert_eq!(report.run.counts.failed, 0, "{report:?}");
    for store in [&w.hub, w.target()] {
        let all: Vec<_> = user_files(store).into_values().collect();
        for kept in ["edited here", "edited there as well"] {
            assert!(all.iter().any(|content| content == kept), "{kept}");
        }
    }
    // A conflict is no failure: nobody runs it again for that.
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    assert_eq!(standing().next_by_itself(), None);

    // A name or a size that the other side cannot hold stays that way.
    let cannot = Fault::fail(StoreError::unsupported("too large")).on(Op::Write);
    w.target().inject(cannot);
    put(&w.hub, "huge.bin", "huge");
    let report = w.run().await;
    assert_eq!(report.run.counts.failed, 1);
    assert_eq!(standing().next_by_itself(), None);
    w.target().clear_faults();

    // The process dies under a run, and by the time the run is made again
    // one side has lost more than half of its files.
    let now = w.clock.now() + MINUTE;
    w.db.start_run(w.sync, ferry_db::RunTrigger::OnChange, now)
        .unwrap();
    w.db.close_interrupted_runs(now).unwrap();
    for n in 0..12 {
        w.target().remove(&p(&format!("{n}.txt")));
    }
    w.set_clock(now + 5 * MINUTE);
    assert_eq!(standing().due, Some(ferry_db::RunTrigger::OnChange));
    let before = user_files(&w.hub);
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::StoppedByGuard));
    assert_eq!(user_files(&w.hub), before);
    w.set_clock(now + 48 * 60 * MINUTE);
    assert_eq!(
        standing().next_look(w.clock.now()),
        None,
        "a person is asked"
    );
}

/// A disk that fails at one file fails that file alone, with a word of its
/// own; at the folder it fails the run, and nothing there counts as gone.
#[tokio::test]
async fn a_failing_disk_is_named_and_what_it_hides_is_not_deleted() {
    let w = World::new(SyncMode::TwoWay);
    for name in ["a.txt", "b.txt", "c.txt"] {
        put(&w.hub, name, name);
    }
    w.first_run().await;
    let disk = || {
        let error = StoreError::corrupt("i/o error");
        Fault::fail(error.with_reason(ferry_store::Reason::DiskError))
    };
    put(&w.hub, "a.txt", "new a");
    put(&w.hub, "b.txt", "new b");
    w.hub.inject(disk().on(Op::Read).at(&p("a.txt")));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    assert_eq!(text(w.target(), "b.txt").as_deref(), Some("new b"));
    let failed = w.db.has_failed_item(report.run.id, &[]).unwrap();
    assert!(
        failed
            && !w
                .db
                .has_failed_item(report.run.id, &["disk_error"])
                .unwrap()
    );

    w.hub.clear_faults();
    w.hub.inject(disk().on(Op::List));
    w.hub.inject(disk().on(Op::Walk));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Failed), "{report:?}");
    assert_eq!(report.run.detail.as_deref(), Some("disk_error:hub"));
    assert_eq!(user_files(w.target()).len(), 3);
}

/// A computer whose files come in another way now changes nothing, and the
/// run says so in a word of its own: a person has to answer it.
#[tokio::test]
async fn another_way_to_the_files_is_named_in_the_run() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "a");
    w.first_run().await;
    let asks = || {
        let error = StoreError::unsupported("another way");
        Fault::fail(error.with_reason(ferry_store::Reason::FilesAnotherWay))
    };
    w.target().inject(asks().on(Op::List));
    w.target().inject(asks().on(Op::Walk));
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Failed), "{report:?}");
    assert_eq!(
        report.run.detail.as_deref(),
        Some("files_another_way:target")
    );
    assert_eq!(report.run.error_code.as_deref(), Some("files_another_way"));
    assert_eq!(user_files(&w.hub).len(), 1);
}

/// What the user does to a sync between runs deletes on the strength of
/// a listing too. Through a vault that skips what it cannot read each of
/// them is refused, with the code a waiting pair has, whichever side the
/// vault is, before anything is changed; and each works again when the
/// vault is unlocked the ordinary way.
#[tokio::test]
async fn spec_10_4_what_deletes_between_runs_is_refused_through_a_vault_that_skips() {
    let refused = |error: ferry_engine::Error| {
        assert_eq!(error.code(), ferry_engine::SKIPPING_UNREADABLE);
        assert_eq!(error.code(), "locked.skipping_unreadable");
        assert_eq!(error.kind(), ferry_store::ErrorKind::Locked, "{error}");
    };
    let skipping = || Abilities::all().with_partial_listings(true);
    for hub_is_the_vault in [false, true] {
        let w = World::new(SyncMode::TwoWay);
        put(&w.hub, "doc.txt", "original");
        put(&w.hub, "gone.txt", "to be trashed");
        put(&w.hub, "big/one.bin", "one");
        w.first_run().await;
        w.target().remove(&p("gone.txt"));
        put(&w.hub, "doc.txt", "");
        let report = w.run().await;
        assert_eq!(report.pairs[0].open_conflicts, 1, "{report:?}");
        let conflict = w.open_conflicts()[0].id;
        assert_eq!(trash_files(&w.hub).len(), 1);

        let vault = if hub_is_the_vault { &w.hub } else { w.target() };
        vault.set_abilities(skipping());
        let (hub, target) = (w.hub.files(), w.target().files());
        let (hub_log, target_log) = (w.hub.log().len(), w.target().log().len());

        // Settling a conflict, every way.
        for choice in [
            ConflictChoice::KeepHub,
            ConflictChoice::KeepTarget,
            ConflictChoice::KeepBoth,
        ] {
            refused(
                w.engine
                    .resolve_conflict(conflict, choice)
                    .await
                    .unwrap_err(),
            );
        }
        assert_eq!(w.open_conflicts().len(), 1, "still open");
        // Emptying the trash, and deleting the sync with its trash.
        refused(w.engine.empty_trash(w.sync).await.unwrap_err());
        refused(w.engine.delete_sync(w.sync, true).await.unwrap_err());
        assert!(w.db.sync(w.sync).is_ok(), "the sync is still there");
        assert_eq!(w.trash(w.pair()).len(), 1, "and its trash is still listed");
        // Leaving a folder out and removing its copies, for one target
        // and for all.
        for pair in [Some(w.pair()), None] {
            refused(
                w.engine
                    .exclude(w.sync, pair, "big", true, true)
                    .await
                    .unwrap_err(),
            );
        }
        assert!(
            w.db.exclusions(w.sync).unwrap().is_empty(),
            "nothing was recorded as left out"
        );

        // Not a file, not a row, and not one call to either store.
        assert_eq!((w.hub.files(), w.target().files()), (hub, target));
        assert_eq!(
            (w.hub.log().len(), w.target().log().len()),
            (hub_log, target_log),
            "no store was asked for anything"
        );

        // Leaving a folder out while keeping its copies deletes nothing,
        // and is allowed.
        let kept = w
            .engine
            .exclude(w.sync, None, "big", true, false)
            .await
            .unwrap();
        assert_eq!(kept.removed, 0);
        assert_eq!(text(w.target(), "big/one.bin").as_deref(), Some("one"));
        w.engine.include(kept.exclusions[0].id).unwrap();

        // Unlocked the ordinary way, all of it goes ahead.
        vault.set_abilities(Abilities::all());
        assert!(
            w.engine
                .resolve_conflict(conflict, ConflictChoice::KeepTarget)
                .await
                .unwrap()
        );
        assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some("original"));
        assert!(w.engine.empty_trash(w.sync).await.unwrap() >= 1);
        assert!(trash_files(&w.hub).is_empty());
        // (A run first: the folder was left out and taken back, and only
        // what a run has recorded as the same on both sides is removed.)
        assert!(done(&w.run().await));
        let report = w
            .engine
            .exclude(w.sync, Some(w.pair()), "big", true, true)
            .await
            .unwrap();
        assert_eq!(report.removed, 1);
        w.engine.delete_sync(w.sync, true).await.unwrap();
    }
}

// ---- SPEC §8.2: a folder iCloud Drive keeps --------------------------------------

/// A hub in iCloud Drive whose files the system has taken off the device.
/// To a listing that showed stand-ins as they are on disk, every one of
/// them would be a file deleted and a small hidden file made: a mirror
/// would empty the target. Promise P1 (SPEC §7): a file that is in the
/// cloud is the file it is. An unchanged one is not downloaded, a changed
/// one is brought down whole, and one the service cannot yet describe
/// stops the pair without anything being removed.
#[tokio::test]
async fn spec_8_2_a_file_in_icloud_and_not_on_the_device_is_never_a_deletion_or_an_empty_file() {
    use ferry_store::backend::device::{CloudStore, DeviceStore};
    use ferry_store::testing::cloud::FakeCloud;
    use ferry_store::{Bytes, Store, StoreExt, Timestamp};
    use std::sync::Arc;

    for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
        let w = World::new(mode);
        let dir = tempfile::tempdir().unwrap();
        let cloud = FakeCloud::new();
        let device = DeviceStore::new(dir.path())
            .with_sync_writes(false)
            .probed()
            .await
            .unwrap();
        let hub: Arc<dyn Store> = Arc::new(CloudStore::new(device, Arc::new(cloud.clone())));
        w.stores.add(w.hub_location, Arc::clone(&hub));
        for (path, content) in [
            ("a.txt", "alpha"),
            ("dir/b.txt", "beta"),
            ("c.txt", "gamma"),
        ] {
            hub.write_bytes(&p(path), Bytes::from(content))
                .await
                .unwrap();
        }
        w.first_run().await;
        assert_eq!(user_files(w.target()).len(), 3, "{mode:?}");

        // The system wants the space: everything goes to the cloud.
        for path in ["a.txt", "dir/b.txt", "c.txt"] {
            cloud.evict_now(&dir.path().join(path)).unwrap();
        }
        let before = user_files(w.target());
        let report = w.run().await;
        assert!(done(&report), "{mode:?}: {report:?}");
        assert_eq!(report.pairs[0].summary.changes, 0, "{mode:?}: {report:?}");
        assert_eq!(user_files(w.target()), before, "{mode:?}");
        assert!(
            trash_files(w.target()).is_empty(),
            "nothing was taken for deleted"
        );
        assert!(
            !w.target()
                .files()
                .keys()
                .any(|path| path.contains(".icloud")),
            "no stand-in was carried across"
        );
        assert!(
            cloud.downloads().is_empty(),
            "an unchanged file is not downloaded: {:?}",
            cloud.downloads()
        );

        // Another device made a file. It is in the cloud only, and the
        // run brings down that one file, whole.
        cloud
            .arrive(
                &dir.path().join("dir/new.bin"),
                &[9_u8; 4000],
                Timestamp::now(),
            )
            .unwrap();
        let report = w.run().await;
        assert!(done(&report), "{mode:?}: {report:?}");
        assert_eq!(
            w.target().get(&p("dir/new.bin")).map(|bytes| bytes.len()),
            Some(4000),
            "{mode:?}: whole, not the stand-in and not empty"
        );
        assert_eq!(cloud.downloads(), [dir.path().join("dir/new.bin")]);

        // The service has a stand-in it cannot yet describe. The pair
        // does not run on a guess: nothing is removed anywhere.
        cloud.set_known(&dir.path().join("c.txt"), false);
        let report = w.run().await;
        assert_ne!(
            report.pairs[0].result,
            RunResult::Done,
            "{mode:?}: {report:?}"
        );
        assert_eq!(text(w.target(), "c.txt").as_deref(), Some("gamma"));
        assert!(trash_files(w.target()).is_empty());
        cloud.set_known(&dir.path().join("c.txt"), true);
        assert!(done(&w.run().await), "{mode:?}");

        // No network: what is not downloaded cannot be read, and the run
        // waits for it. It is not skipped as missing.
        cloud
            .arrive(
                &dir.path().join("later.bin"),
                &[3_u8; 100],
                Timestamp::now(),
            )
            .unwrap();
        cloud.set_offline(true);
        let report = w.run().await;
        assert!(!done(&report), "{mode:?}: {report:?}");
        assert_eq!(w.target().get(&p("later.bin")), None);
        assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
        cloud.set_offline(false);
        assert!(done(&w.run().await), "{mode:?}");
        assert_eq!(w.target().get(&p("later.bin")).map(|b| b.len()), Some(100));

        if mode == SyncMode::TwoWay {
            let downloads = cloud.downloads().len();
            // An edit on the target replaces the hub's file though it is
            // not on the device, without bringing the old one down; a
            // delete on the target moves the hub's to its trash the same
            // way.
            put(w.target(), "a.txt", "alpha, edited on the target");
            w.target().remove(&p("dir/b.txt"));
            let report = w.run().await;
            assert!(done(&report), "{report:?}");
            assert_eq!(
                &hub.read_all(&p("a.txt")).await.unwrap()[..],
                b"alpha, edited on the target"
            );
            assert!(hub.try_stat(&p("dir/b.txt")).await.unwrap().is_none());
            assert_eq!(w.trash(w.pair()).len(), 2, "both old copies are in trash");
            assert_eq!(
                cloud.downloads().len(),
                downloads,
                "{:?}",
                cloud.downloads()
            );
        }
        assert_eq!(cloud.open_accesses(), 0, "every access was closed");
    }
}

/// A replace by a file operation moves the old file aside as
/// `.<name>.~old-<id>` and the new one into place. Cut off between
/// the two, the backup is what is left, and it may be the only copy.
/// It is Ferry's own: no run carries it to the other side, deletes it,
/// counts it, or cleans it away however old it is (SPEC §17.5).
#[tokio::test]
async fn spec_17_5_the_backup_of_a_replace_that_was_cut_off_is_never_synced_or_cleaned() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
        let w = World::new(mode);
        put(&w.hub, "dir/a.txt", "alpha");
        w.first_run().await;
        put(&w.hub, "dir/.a.txt.~old-job7", "the file that was there");
        put(w.target(), "dir/.b.txt.~old-job9", "another, on the target");
        put(&w.hub, "dir/new.txt", "new");
        let report = w.run().await;
        assert!(done(&report), "{mode:?}: {report:?}");
        assert_eq!(text(w.target(), "dir/new.txt").as_deref(), Some("new"));
        // Neither crossed, and neither was removed: not by a mirror
        // either, to which a file only on the target is one to delete.
        assert_eq!(text(w.target(), "dir/.a.txt.~old-job7"), None);
        assert_eq!(text(&w.hub, "dir/.b.txt.~old-job9"), None);
        assert_eq!(
            text(&w.hub, "dir/.a.txt.~old-job7").as_deref(),
            Some("the file that was there")
        );
        assert_eq!(
            text(w.target(), "dir/.b.txt.~old-job9").as_deref(),
            Some("another, on the target")
        );
        assert!(trash_files(&w.hub).is_empty() && trash_files(w.target()).is_empty());
        // Days later it is still there: an old temporary file is removed
        // at the start of a run, a backup never is.
        w.clock.advance(10 * 24 * 60 * 60 * 1000);
        put(&w.hub, "dir/.c.txt.~tmp-1f", "half a file");
        w.clock.advance(3 * 24 * 60 * 60 * 1000);
        put(&w.hub, "dir/later.txt", "later");
        let report = w.run().await;
        assert!(done(&report), "{mode:?}: {report:?}");
        assert!(w.hub.files().contains_key("dir/.a.txt.~old-job7"));
        assert!(w.target().files().contains_key("dir/.b.txt.~old-job9"));
        assert!(!w.target().files().keys().any(|p| p.contains(".~old-job7")));
    }
}

#[tokio::test]
async fn spec_6_6_a_store_without_atomic_writes_gets_a_temporary_name() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    let w = Setup::new(SyncMode::TwoWay).target(plain).build();
    put(&w.hub, "dir/a.txt", "alpha");
    w.first_run().await;
    let log = w.target().log();
    let wrote: Vec<String> = log
        .iter()
        .filter(|r| r.op == Op::Write)
        .map(|r| r.path.as_str().to_owned())
        .collect();
    assert!(
        wrote
            .iter()
            .any(|path| path.starts_with("dir/") && path.contains(".~tmp-")),
        "{wrote:?}"
    );
    assert!(!wrote.iter().any(|path| path == "dir/a.txt"));
    assert_eq!(text(w.target(), "dir/a.txt").as_deref(), Some("alpha"));
    assert!(!w.target().files().keys().any(|p| p.contains(".~tmp-")));
}

/// Two devices sync with one drive, and each counts its runs for itself. So
/// both may write the same file in a run and an item of the same number.
#[tokio::test]
async fn spec_6_6_two_devices_never_write_under_one_temporary_name() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    let mut names = Vec::new();
    for later in [0, 5_000] {
        let w = Setup::new(SyncMode::TwoWay).target(plain).build();
        w.clock.advance(later);
        put(&w.hub, "a.txt", "alpha");
        w.first_run().await;
        let wrote = w.target().log().iter().find(|r| r.op == Op::Write).cloned();
        names.push(wrote.unwrap().path.as_str().to_owned());
    }
    assert!(names[0].starts_with(".a.txt.~tmp-"), "{names:?}");
    assert_ne!(names[0], names[1]);
}

/// A temporary file has the date of the file it is a copy of, which may be
/// years old. It is being written all the same, by another device.
#[tokio::test]
async fn spec_6_6_a_file_another_device_is_writing_is_left_to_it() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    let day = 24 * 60 * 60 * 1000;
    let now = ferry_engine::Clock::now(&*w.clock);
    let id = ferry_engine::names::temp_id("9-9", now);
    let theirs = p(&ferry_engine::names::temp_name("b.txt", &id, 0));
    let unnamed = p(".c.txt.~tmp-9-9");
    for path in [&theirs, &unnamed] {
        let options = ferry_store::WriteOptions::new()
            .modified(ferry_store::Timestamp::from_millis(now - 400 * day));
        let body = ferry_store::Body::from_bytes(b"whole".to_vec());
        ferry_store::Store::write(w.target(), path, body, options)
            .await
            .unwrap();
    }
    w.run().await;
    let there = |path: &RelPath| w.target().files().contains_key(path.as_str());
    assert!(there(&theirs), "it was taken from the one that writes it");
    assert!(!there(&unnamed), "one that does not say goes by its date");
    w.clock.advance(day + 60_000);
    w.run().await;
    assert!(!there(&theirs), "a day later nobody is writing it");
}

#[tokio::test]
async fn spec_6_6_a_file_that_changes_before_it_is_replaced_is_not_replaced() {
    let plain = Abilities::all().without(Ability::AtomicWrites);
    let w = Setup::new(SyncMode::TwoWay).target(plain).build();
    put(&w.hub, "doc.txt", "original");
    w.first_run().await;
    put(&w.hub, "doc.txt", "hub edit");
    // The target's copy changes while the run is under way: after the
    // scan, before the replacement. A delay on the write gives the moment.
    let target = w.target().clone();
    w.target().inject(
        Fault::delay(std::time::Duration::from_millis(50))
            .on(Op::Write)
            .once(),
    );
    let racer = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        target
            .put(&p("doc.txt"), b"edited meanwhile!!".to_vec())
            .unwrap();
    });
    let report = w.run().await;
    racer.await.unwrap();
    // Neither version is lost: the edit made meanwhile survives somewhere.
    let everywhere: Vec<_> = w
        .hub
        .files()
        .into_values()
        .chain(w.target().files().into_values())
        .collect();
    assert!(
        everywhere.iter().any(|b| &b[..] == b"edited meanwhile!!"),
        "{report:?}"
    );
    assert!(everywhere.iter().any(|b| &b[..] == b"hub edit"));
}

// ---- SPEC §6.8: trash ----------------------------------------------------------

/// A store replaces a file and its answer is lost: nobody knows whether the
/// old one is still there. Its copy in the trash is then the only one that is
/// sure to be, and it stays and is listed (P1). Whichever way the run hears of
/// it: as silence, as a retry that meets its own first attempt and calls it
/// somebody else's, or as a file that did not arrive as it was sent.
#[tokio::test(start_paused = true)]
async fn spec_6_8_the_replaced_version_survives_a_lost_answer() {
    let losses = [
        ("silence", StoreError::unreachable("no answer"), None),
        (
            "its own retry",
            StoreError::unreachable("no answer"),
            Some(1),
        ),
        ("conflict", StoreError::conflict("changed"), None),
        ("damage", StoreError::corrupt("the hash differs"), None),
        ("cancelled", StoreError::cancelled(), Some(1)),
        ("a fault of ours", StoreError::internal("?"), Some(1)),
    ];
    for rule in [ConflictRule::HubWins, ConflictRule::KeepBoth] {
        for (what, error, times) in &losses {
            let w = Setup::new(SyncMode::TwoWay)
                .target(Abilities::all())
                .rule(rule)
                .build();
            put(&w.hub, "doc.txt", "original");
            put(&w.hub, "pad.txt", "pad");
            w.first_run().await;
            put(&w.hub, "doc.txt", "edited on the hub");
            // With the hub winning, this edit exists nowhere else.
            let old = if rule == ConflictRule::HubWins {
                put(w.target(), "doc.txt", "only on the target");
                "only on the target"
            } else {
                "original"
            };
            let mut fault = Fault::fail(error.clone())
                .on(Op::Write)
                .at(&p("doc.txt"))
                .when(When::After);
            if let Some(times) = times {
                fault = fault.times(*times);
            }
            w.target().inject(fault);
            w.run().await;
            w.target().clear_faults();
            for _ in 0..2 {
                w.run().await;
            }
            let trash = trash_files(w.target());
            let kept = trash.iter().find(|(_, bytes)| &bytes[..] == old.as_bytes());
            let (path, _) = kept.unwrap_or_else(|| panic!("{rule:?}, {what}: lost: {trash:?}"));
            assert!(
                w.trash(w.pair()).iter().any(|row| &row.trash_path == path),
                "{rule:?}, {what}: it is not listed"
            );
            assert_eq!(
                text(w.target(), "doc.txt").as_deref(),
                Some("edited on the hub")
            );
            assert_eq!(
                user_files(&w.hub),
                user_files(w.target()),
                "{rule:?}, {what}"
            );
        }
    }
}

/// A store that says no has replaced nothing, and the copy made for it is
/// taken away again: a refusal at every run fills no trash.
#[tokio::test(start_paused = true)]
async fn spec_6_8_a_refused_replacement_leaves_no_copy_in_the_trash() {
    for error in [
        StoreError::permission("read-only"),
        StoreError::conflict("open elsewhere").with_retryable(true),
    ] {
        let w = Setup::new(SyncMode::TwoWay)
            .target(Abilities::all())
            .build();
        put(&w.hub, "doc.txt", "original");
        put(&w.hub, "pad.txt", "pad");
        w.first_run().await;
        put(&w.hub, "doc.txt", "edited on the hub");
        w.target()
            .inject(Fault::fail(error).on(Op::Write).at(&p("doc.txt")));
        for _ in 0..3 {
            w.run().await;
        }
        assert!(trash_files(w.target()).is_empty());
        assert!(w.trash(w.pair()).is_empty());
        assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("original"));
    }
}

#[tokio::test]
async fn spec_6_8_trash_keeps_the_path_and_expires() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "deep/er/doc.txt", "original");
    for i in 0..12 {
        put(&w.hub, &format!("pad{i}.txt"), "pad");
    }
    w.first_run().await;
    w.hub.remove(&p("deep/er/doc.txt"));
    assert!(done(&w.run().await));
    let trash = trash_files(w.target());
    assert_eq!(trash.len(), 1);
    let path = trash.keys().next().unwrap();
    assert!(path.ends_with("/deep/er/doc.txt"), "{path}");
    let rows = w.trash(w.pair());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].original_path, "deep/er/doc.txt");
    assert_eq!(&rows[0].trash_path, path);

    // Thirty days pass: the next run purges it.
    w.clock.advance(31 * 24 * 3600 * 1000);
    assert!(done(&w.run().await));
    assert!(trash_files(w.target()).is_empty());
    assert!(w.trash(w.pair()).is_empty());
    assert!(
        !w.target()
            .tree()
            .keys()
            .any(|p| p.as_str().starts_with(".sync-trash")),
        "the emptied trash folders are removed"
    );
}

#[tokio::test]
async fn spec_6_8_empty_trash_removes_every_trashed_file() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), "content");
    }
    w.first_run().await;
    w.hub.remove(&p("f0.txt"));
    w.target().remove(&p("f1.txt"));
    assert!(done(&w.run().await));
    assert_eq!(w.engine.empty_trash(w.sync).await.unwrap(), 2);
    assert!(trash_files(&w.hub).is_empty());
    assert!(trash_files(w.target()).is_empty());
}

#[tokio::test]
async fn spec_6_8_no_trash_deletes_outright_when_switched_off() {
    let w = Setup::new(SyncMode::TwoWay).no_trash().build();
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), "content");
    }
    w.first_run().await;
    w.hub.remove(&p("f0.txt"));
    assert!(done(&w.run().await));
    assert_eq!(text(w.target(), "f0.txt"), None);
    assert!(trash_files(w.target()).is_empty());
}

#[tokio::test]
async fn spec_6_8_when_trash_cannot_be_written_nothing_is_removed() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), "content");
    }
    w.first_run().await;
    w.hub.remove(&p("f0.txt"));
    put(&w.hub, "f1.txt", "edited");
    w.target()
        .inject(Fault::fail(StoreError::permission("read-only trash")).under(&p(".sync-trash")));
    let report = w.run().await;
    assert_eq!(
        report.run.result,
        Some(RunResult::DoneWithIssues),
        "{report:?}"
    );
    assert_eq!(text(w.target(), "f0.txt").as_deref(), Some("content"));
    assert_eq!(text(w.target(), "f1.txt").as_deref(), Some("content"));
    let items =
        w.db.run_items(
            report.run.id,
            ItemFilter {
                state: Some(ItemState::Failed),
                pair: None,
            },
            PageRequest::first(10),
        )
        .unwrap()
        .items;
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|i| i.error_code.as_deref() == Some("trash_failed"))
    );
}

// ---- SPEC §6.4: renames --------------------------------------------------------

#[tokio::test]
async fn spec_6_4_a_rename_is_followed_without_copying() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "old/name.bin", &"z".repeat(10_000));
    put(&w.hub, "keep.txt", "keep");
    w.first_run().await;
    let writes = w.target().count(Op::Write);
    futures_rename(&w.hub, "old/name.bin", "new/place.bin").await;
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(w.target().count(Op::Write), writes, "no bytes were sent");
    assert!(w.target().get(&p("new/place.bin")).is_some());
    assert!(w.target().get(&p("old/name.bin")).is_none());
    assert!(trash_files(w.target()).is_empty());
    assert_eq!(report.run.counts.renamed, 1);
}

async fn futures_rename(store: &ferry_store::backend::sim::SimStore, from: &str, to: &str) {
    use ferry_store::Store;
    let to = p(to);
    if let Some(parent) = to.parent() {
        store.mkdir(&parent).unwrap();
    }
    store.rename(&p(from), &to).await.unwrap();
}

// ---- SPEC §6.11: several targets -----------------------------------------------

#[tokio::test]
async fn spec_6_11_changes_reach_every_target_in_one_run() {
    let w = Setup::new(SyncMode::TwoWay).targets(3).build();
    put(&w.hub, "h.txt", "from hub");
    put(&w.targets[0], "t0.txt", "from zero");
    put(&w.targets[2], "t2.txt", "from two");
    w.first_run().await;
    for store in &w.targets {
        assert_eq!(user_files(store), user_files(&w.hub));
    }
    assert_eq!(user_files(&w.hub).len(), 3);
    // A change made in the last target reaches the first in the same run.
    put(&w.targets[2], "late.txt", "late");
    let report = w.run().await;
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.targets[0], "late.txt").as_deref(), Some("late"));
    assert_eq!(text(&w.targets[1], "late.txt").as_deref(), Some("late"));
    let quiet = w.run().await;
    assert!(quiet.pairs.iter().all(|p| p.summary.changes == 0));
}

#[tokio::test]
async fn spec_6_11_one_unreachable_target_does_not_stop_the_others() {
    let w = Setup::new(SyncMode::TwoWay).targets(2).build();
    put(&w.hub, "h.txt", "from hub");
    w.first_run().await;
    put(&w.hub, "new.txt", "new");
    w.stores.set_down(w.target_locations[0], true);
    let report = w.run().await;
    assert_eq!(
        report.run.result,
        Some(RunResult::DoneWithIssues),
        "{report:?}"
    );
    assert_eq!(report.pairs[0].result, RunResult::Waiting);
    assert_eq!(report.pairs[1].result, RunResult::Done);
    assert_eq!(text(&w.targets[1], "new.txt").as_deref(), Some("new"));
    w.stores.set_down(w.target_locations[0], false);
    assert!(done(&w.run().await));
    assert_eq!(text(&w.targets[0], "new.txt").as_deref(), Some("new"));
}

// ---- SPEC §6.12: overlapping folders -------------------------------------------

#[tokio::test]
async fn spec_6_12_a_sync_onto_itself_is_refused() {
    let w = World::new(SyncMode::TwoWay);
    let spec = ferry_db::SyncSpec::new("Loop", w.hub_location, SyncMode::TwoWay);
    let error = w.engine.create_sync(&spec, &[w.hub_location]).unwrap_err();
    assert_eq!(error.code(), "overlap");
    let inside =
        w.db.create_location(&ferry_db::LocationSpec::device("Inside", "/hub/inner"), 1)
            .unwrap();
    let error = w.engine.create_sync(&spec, &[inside.id]).unwrap_err();
    assert_eq!(error.code(), "overlap");
    // Nested with another sync's folder: allowed, with a warning.
    let elsewhere =
        w.db.create_location(
            &ferry_db::LocationSpec::device("Elsewhere", "/elsewhere"),
            1,
        )
        .unwrap();
    let spec = ferry_db::SyncSpec::new("Nested", inside.id, SyncMode::TwoWay);
    let created = w.engine.create_sync(&spec, &[elsewhere.id]).unwrap();
    assert_eq!(created.warnings.len(), 1);
}

// ---- SPEC §6.14: filters, through a run ----------------------------------------

#[tokio::test]
async fn spec_6_14_filtered_files_are_never_touched() {
    let w = Setup::new(SyncMode::TwoWay)
        .filter("*.log\nbuild/\n")
        .build();
    put(&w.hub, "a.txt", "alpha");
    put(&w.hub, "debug.log", "hub log");
    put(&w.hub, "build/out.o", "object");
    put(w.target(), "other.log", "target log");
    for i in 0..12 {
        put(&w.hub, &format!("dir/f{i}.txt"), "x");
        put(&w.hub, &format!("dir/f{i}.log"), "log");
    }
    w.first_run().await;
    assert_eq!(text(w.target(), "debug.log"), None);
    assert_eq!(text(w.target(), "build/out.o"), None);
    assert_eq!(text(&w.hub, "other.log"), None);
    // The folder goes from the hub's side; the target has no .log files,
    // and the hub's are not the engine's to touch.
    for i in 0..12 {
        w.target().remove(&p(&format!("dir/f{i}.txt")));
    }
    let report = w
        .engine
        .run(w.sync, RunOptions::manual().approve_everything())
        .await
        .unwrap();
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    for i in 0..12 {
        assert_eq!(text(&w.hub, &format!("dir/f{i}.txt")), None);
        assert_eq!(
            text(&w.hub, &format!("dir/f{i}.log")).as_deref(),
            Some("log"),
            "P7"
        );
    }
    assert_eq!(text(&w.hub, "debug.log").as_deref(), Some("hub log"));
    assert_eq!(text(w.target(), "other.log").as_deref(), Some("target log"));
}

#[tokio::test]
async fn spec_6_14_the_hubs_syncignore_applies_and_travels() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, ".syncignore", "secret/\n");
    put(&w.hub, "secret/key.txt", "hidden");
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    assert_eq!(text(w.target(), "secret/key.txt"), None);
    assert_eq!(
        text(w.target(), ".syncignore").as_deref(),
        Some("secret/\n")
    );
}

// ---- SPEC §6.15, §6.16: exclusions and placeholders ----------------------------

#[tokio::test]
async fn spec_6_15_an_excluded_folder_is_removed_only_where_it_matches_the_hub() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "big/one.bin", "one");
    put(&w.hub, "big/two.bin", "two");
    put(&w.hub, "big/sub/three.bin", "three");
    put(&w.hub, "small.txt", "small");
    w.first_run().await;
    // One copy on the target has an edit that was never synced.
    put(w.target(), "big/two.bin", "two, edited here");
    let hub_before = user_files(&w.hub);
    let report = w
        .engine
        .exclude(w.sync, Some(w.pair()), "big", true, true)
        .await
        .unwrap();
    assert_eq!(report.removed, 2);
    assert_eq!(report.freed, 8);
    assert_eq!(report.kept, vec!["big/two.bin".to_owned()]);
    assert_eq!(text(w.target(), "big/one.bin"), None);
    assert_eq!(text(w.target(), "big/sub/three.bin"), None);
    assert_eq!(
        text(w.target(), "big/two.bin").as_deref(),
        Some("two, edited here")
    );
    assert!(
        trash_files(w.target()).is_empty(),
        "removed outright, not trashed"
    );
    assert_eq!(user_files(&w.hub), hub_before, "nothing happens on the hub");

    // Later runs leave both sides of the excluded folder alone.
    put(&w.hub, "big/four.bin", "four");
    let run = w.run().await;
    assert!(done(&run), "{run:?}");
    assert_eq!(user_files(&w.hub).len(), 5);
    assert_eq!(text(w.target(), "big/four.bin"), None);

    // Browse shows what is not there as placeholders.
    let (listing, reachable) = w
        .engine
        .merged_listing(w.pair(), &RelPath::root())
        .await
        .unwrap();
    assert!(reachable);
    let big = listing.iter().find(|e| e.entry.name() == "big").unwrap();
    assert_eq!(big.presence, Presence::Kept);
    let (inside, _) = w.engine.merged_listing(w.pair(), &p("big")).await.unwrap();
    let by_name = |name: &str| {
        inside
            .iter()
            .find(|e| e.entry.name() == name)
            .map(|e| e.presence)
    };
    assert_eq!(by_name("one.bin"), Some(Presence::Excluded));
    assert_eq!(by_name("two.bin"), Some(Presence::Kept));
    assert_eq!(by_name("four.bin"), Some(Presence::Excluded));

    // Included again: matched and copied as on a first run; nothing deleted.
    w.engine.include(report.exclusions[0].id).unwrap();
    let run = w.run_yes().await;
    assert!(
        matches!(
            run.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{run:?}"
    );
    assert_eq!(text(w.target(), "big/one.bin").as_deref(), Some("one"));
    assert_eq!(text(w.target(), "big/four.bin").as_deref(), Some("four"));
    assert_eq!(text(&w.hub, "big/one.bin").as_deref(), Some("one"));
}

#[tokio::test]
async fn spec_6_15_removal_checks_the_bytes_where_the_hub_supplies_a_hash() {
    // Two different files of one size, written at the same moment on two
    // devices, on a target that supplies no hash: a first run matches
    // them by size and time (SPEC §6.10). Removal has no trash behind it,
    // so it reads the target's copy before deleting it.
    let w = Setup::new(SyncMode::TwoWay)
        .target(Abilities::all().without(Ability::ContentHash))
        .build();
    put(&w.hub, "big/a.bin", "the hub's bytes!");
    put(w.target(), "big/a.bin", "the target's own");
    put(&w.hub, "big/b.bin", "the same on both");
    put(w.target(), "big/b.bin", "the same on both");
    w.first_run().await;
    assert_eq!(
        text(w.target(), "big/a.bin").as_deref(),
        Some("the target's own")
    );
    let report = w
        .engine
        .exclude(w.sync, None, "big", true, true)
        .await
        .unwrap();
    assert_eq!(report.removed, 1);
    assert_eq!(report.kept, vec!["big/a.bin".to_owned()]);
    assert_eq!(
        text(w.target(), "big/a.bin").as_deref(),
        Some("the target's own")
    );
    assert_eq!(text(w.target(), "big/b.bin"), None);
}

// ---- SPEC §6.18: changing and resetting a sync ---------------------------------

#[tokio::test]
async fn spec_6_18_reset_makes_the_next_run_a_first_run() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..5 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    w.engine.reset_sync(w.sync).unwrap();
    // Deleted on one side after the reset: with no snapshot it is simply
    // a file the other side has, and comes back.
    w.hub.remove(&p("f0.txt"));
    // A reset is asked for by hand and its next run shows its plan, as
    // it always did (SPEC §6.18): only a new sync's first run goes ahead
    // unasked.
    let stopped = w.run().await;
    assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
    assert_eq!(stopped.pairs[0].guards, [Guard::NeedsPreview]);
    assert!(
        stopped.pairs[0].summary.removes_on_hub + stopped.pairs[0].summary.removes_on_target == 0
    );
    let report = w
        .engine
        .approve(&stopped, RunOptions::manual())
        .await
        .unwrap();
    assert!(done(&report), "{report:?}");
    assert_eq!(text(&w.hub, "f0.txt").as_deref(), Some("x"));
    assert!(trash_files(w.target()).is_empty());
}

#[tokio::test]
async fn spec_6_18_deleting_a_sync_touches_no_file() {
    let w = World::new(SyncMode::TwoWay);
    for i in 0..12 {
        put(&w.hub, &format!("f{i}.txt"), "x");
    }
    w.first_run().await;
    w.hub.remove(&p("f0.txt"));
    w.run().await;
    let (hub, target) = (w.hub.files(), w.target().files());
    w.engine.delete_sync(w.sync, false).await.unwrap();
    assert_eq!(w.hub.files(), hub);
    assert_eq!(w.target().files(), target);
    assert!(w.db.sync(w.sync).is_err());
}

// ---- SPEC §5.4: conditions ------------------------------------------------------

#[tokio::test]
async fn spec_5_4_an_unmet_condition_makes_the_run_wait() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let mut spec = w.db.sync(w.sync).unwrap().spec;
    spec.conditions = Some(serde_json::json!({ "wifi_only": false, "charging": true }));
    w.db.update_sync(w.sync, &spec, 5).unwrap();
    let mut options = RunOptions::manual().approve_everything();
    options.environment.charging = Some(false);
    let report = w.engine.run(w.sync, options).await.unwrap();
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    assert_eq!(report.pairs[0].detail.as_deref(), Some("not_charging"));
    assert_eq!(text(w.target(), "a.txt"), None);
    let mut options = RunOptions::manual().approve_everything();
    options.environment.charging = Some(true);
    let report = w.engine.run(w.sync, options).await.unwrap();
    assert!(done(&report), "{report:?}");
}

// ---- SPEC §10.4: a vault unlocked to skip what it cannot read --------------------

/// A store that says its listings may leave entries out is a vault that
/// was unlocked to skip what it cannot read. A name missing from such a
/// listing is not a deletion, and the engine cannot tell which names are
/// missing: so the pair does not run. It waits, saying why, having read,
/// cleared and changed nothing, and runs when the vault is unlocked the
/// ordinary way. The other targets are not held up.
#[tokio::test]
async fn spec_10_4_no_sync_runs_through_a_vault_that_skips_what_it_cannot_read() {
    for mode in [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly] {
        let w = Setup::new(mode).targets(2).build();
        put(&w.hub, "h.txt", "from hub");
        put(&w.hub, "kept/deep.txt", "deep");
        w.first_run().await;

        // The entry the vault can no longer read is, to a listing that
        // skips it, simply not there.
        let skipping = Abilities::all().with_partial_listings(true);
        w.targets[0].set_abilities(skipping);
        w.targets[0].remove(&p("h.txt"));
        put(&w.hub, "new.txt", "new");
        let before = w.targets[0].files();

        // Preview refuses the same way, for that target only.
        let preview = w
            .engine
            .preview(w.sync, &ferry_engine::trigger::Environment::default())
            .await
            .unwrap();
        assert_eq!(
            preview[0].plan.as_ref().unwrap_err(),
            "locked.skipping_unreadable:target",
            "{mode:?}"
        );
        assert!(preview[1].plan.is_ok(), "{mode:?}");

        let report = w.run().await;
        assert_eq!(report.pairs[0].result, RunResult::Waiting, "{report:?}");
        assert_eq!(
            report.pairs[0].detail.as_deref(),
            Some("locked.skipping_unreadable:target")
        );
        assert_eq!(report.pairs[0].summary.changes, 0, "it was never planned");
        assert_eq!(report.pairs[1].result, RunResult::Done, "{report:?}");
        assert_eq!(
            report.run.result,
            Some(RunResult::DoneWithIssues),
            "{report:?}"
        );
        // Nothing was taken for deleted, and nothing was written into
        // the vault either.
        assert_eq!(text(&w.hub, "h.txt").as_deref(), Some("from hub"));
        assert_eq!(text(&w.targets[1], "h.txt").as_deref(), Some("from hub"));
        assert_eq!(text(&w.targets[1], "new.txt").as_deref(), Some("new"));
        assert_eq!(w.targets[0].files(), before, "{mode:?}");
        assert!(trash_files(&w.hub).is_empty(), "{mode:?}");
        // What a sync is waiting for can be asked again later: it is
        // kept with the run.
        let kept = w.db.run_pairs(report.run.id).unwrap();
        assert_eq!(
            kept.iter()
                .map(|pair| pair.detail.as_deref())
                .collect::<Vec<_>>()[0],
            Some("locked.skipping_unreadable:target")
        );

        // Unlocked the ordinary way, every entry is listed again and the
        // next run goes ahead by itself.
        w.targets[0].set_abilities(Abilities::all());
        put(&w.targets[0], "h.txt", "from hub");
        let report = w.run().await;
        assert!(
            report
                .pairs
                .iter()
                .all(|pair| pair.result == RunResult::Done),
            "{mode:?}: {report:?}"
        );
        assert_eq!(text(&w.targets[0], "new.txt").as_deref(), Some("new"));
        assert_eq!(text(&w.hub, "h.txt").as_deref(), Some("from hub"));
    }
}

/// The same when the vault is the hub: nothing can be planned from a hub
/// whose listing may be short, so every target waits, and no store is
/// asked for anything.
#[tokio::test]
async fn spec_10_4_a_hub_that_skips_what_it_cannot_read_holds_every_target() {
    let w = Setup::new(SyncMode::Mirror).targets(2).build();
    put(&w.hub, "h.txt", "from hub");
    w.first_run().await;

    w.hub
        .set_abilities(Abilities::all().with_partial_listings(true));
    // To a mirror, a file missing from the hub is a file to remove.
    w.hub.remove(&p("h.txt"));
    let calls = w.gate.calls();
    let preview = w
        .engine
        .preview(w.sync, &ferry_engine::trigger::Environment::default())
        .await
        .unwrap();
    assert_eq!(preview.len(), 2);
    for pair in &preview {
        assert_eq!(
            pair.plan.as_ref().unwrap_err(),
            &format!("{}:hub", ferry_engine::SKIPPING_UNREADABLE)
        );
    }
    let report = w.run().await;
    assert_eq!(report.run.result, Some(RunResult::Waiting), "{report:?}");
    assert_eq!(
        report.run.detail.as_deref(),
        Some("locked.skipping_unreadable:hub"),
        "{report:?}"
    );
    for pair in &report.pairs {
        assert_eq!(pair.result, RunResult::Waiting);
        assert_eq!(
            pair.detail.as_deref(),
            Some("locked.skipping_unreadable:hub")
        );
    }
    assert_eq!(w.gate.calls(), calls, "no store was asked for anything");
    for target in &w.targets {
        assert_eq!(text(target, "h.txt").as_deref(), Some("from hub"));
        assert!(trash_files(target).is_empty());
    }
    // A waiting run is not a stopped one: there is nothing to approve.
    assert!(report.pairs.iter().all(|pair| pair.guards.is_empty()));

    w.hub.set_abilities(Abilities::all());
    put(&w.hub, "h.txt", "from hub");
    assert!(done(&w.run().await));
    for target in &w.targets {
        assert_eq!(text(target, "h.txt").as_deref(), Some("from hub"));
    }
}

// ---- the preview and events -----------------------------------------------------

#[tokio::test]
async fn preview_changes_nothing_at_all() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.first_run().await;
    put(&w.hub, "b.txt", "beta");
    w.target().remove(&p("a.txt"));
    let (hub, target) = (w.hub.files(), w.target().files());
    let runs =
        w.db.runs(w.sync, PageRequest::first(10))
            .unwrap()
            .items
            .len();
    let preview = w
        .engine
        .preview(w.sync, &ferry_engine::trigger::Environment::default())
        .await
        .unwrap();
    let plan = preview[0].plan.as_ref().unwrap();
    assert_eq!(plan.summary.changes, 2);
    assert_eq!(w.hub.files(), hub);
    assert_eq!(w.target().files(), target);
    assert_eq!(
        w.db.runs(w.sync, PageRequest::first(10))
            .unwrap()
            .items
            .len(),
        runs
    );
}

#[tokio::test]
async fn events_tell_the_story_of_a_run_in_order() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let mut events = w.engine.subscribe();
    w.run_yes().await;
    let mut seen = Vec::new();
    while let Ok(event) = events.try_recv() {
        seen.push(match event {
            Event::RunStarted { .. } => "run_started",
            Event::PairScanning { .. } => "scanning",
            Event::PairPlanned { .. } => "planned",
            Event::ItemStarted { .. } => "item_started",
            Event::ItemProgress { .. } => "progress",
            Event::ItemFinished { .. } => "item_finished",
            Event::ConflictRaised { .. } => "conflict",
            Event::FoldersChanged { .. } => "folders_changed",
            Event::PairFinished { .. } => "pair_finished",
            Event::RunFinished { .. } => "run_finished",
            _ => "other",
        });
    }
    assert_eq!(
        seen,
        [
            "run_started",
            "scanning",
            "planned",
            "item_started",
            "progress",
            "item_finished",
            // The folder the file went into, when the plan was applied.
            // Nothing else is written on a first run (SPEC §6.19).
            "folders_changed",
            "pair_finished",
            "run_finished"
        ]
    );
    let _ = Approval::Ask;
}

#[tokio::test]
async fn what_a_caller_does_at_the_end_of_a_run_comes_before_the_end_is_announced() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let events = Mutex::new(w.engine.subscribe());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let (db, sync, kept) = (w.db.clone(), w.sync, Arc::clone(&calls));
    let options = RunOptions::manual()
        .approve_everything()
        .with_before_finished(move |report| {
            let mut announced = false;
            while let Ok(event) = events.lock().unwrap().try_recv() {
                announced |= matches!(event, Event::RunFinished { .. });
            }
            let last = db.last_run(sync).unwrap().unwrap();
            assert_eq!((last.id, last.result), (report.run.id, report.run.result));
            kept.lock().unwrap().push((report.run.id, announced));
        });
    let mut after = w.engine.subscribe();
    let report = w.engine.run(w.sync, options).await.unwrap();
    assert_eq!(*calls.lock().unwrap(), [(report.run.id, false)]);
    let mut announced = 0;
    while let Ok(event) = after.try_recv() {
        announced += usize::from(matches!(event, Event::RunFinished { .. }));
    }
    assert_eq!(announced, 1);
}

/// How a run ended for everyone but its caller.
#[derive(Debug, PartialEq)]
struct Told {
    /// Its `RunStarted` events.
    started: usize,
    /// Its `RunFinished` events.
    finished: Vec<RunResult>,
    /// What the end-of-run work was called with, and whether the end had
    /// been announced by then.
    worked: Vec<(Option<RunResult>, Option<String>, bool)>,
}

/// Runs the sync with `meddle` called whenever a store is opened.
async fn run_meddled(
    w: &World,
    cancel: CancelToken,
    meddle: impl Fn() + Send + Sync + 'static,
) -> (ferry_engine::Result<RunReport>, Told) {
    let stores = MeddlingStores {
        inner: Arc::clone(&w.stores),
        meddle: Box::new(meddle),
    };
    let engine = Engine::new(w.db.clone(), Arc::new(stores), engine_config(&w.clock));
    let early = Mutex::new(engine.subscribe());
    let mut events = engine.subscribe();
    let worked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&worked);
    let options = RunOptions::manual()
        .approve_everything()
        .with_cancel(cancel)
        .with_before_finished(move |report| {
            let mut announced = false;
            while let Ok(event) = early.lock().unwrap().try_recv() {
                announced |= matches!(event, Event::RunFinished { .. });
            }
            let run = &report.run;
            kept.lock()
                .unwrap()
                .push((run.result, run.error_code.clone(), announced));
        });
    let ended = engine.run(w.sync, options).await;
    let mut told = Told {
        started: 0,
        finished: Vec::new(),
        worked: std::mem::take(&mut *worked.lock().unwrap()),
    };
    while let Ok(event) = events.try_recv() {
        match event {
            Event::RunStarted { .. } => told.started += 1,
            Event::RunFinished { result, .. } => told.finished.push(result),
            _ => {}
        }
    }
    (ended, told)
}

fn told_failed(code: &str) -> Told {
    Told {
        started: 1,
        finished: vec![RunResult::Failed],
        worked: vec![(Some(RunResult::Failed), Some(code.to_owned()), false)],
    }
}

#[tokio::test]
async fn a_run_the_database_fails_says_once_that_it_failed() {
    // Its target is gone when its result is to be kept.
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let (db, pair) = (w.db.clone(), w.pair());
    let (ended, told) = run_meddled(&w, CancelToken::new(), move || {
        let _ = db.remove_pair(pair, 1);
    })
    .await;
    assert_eq!(ended.unwrap_err().code(), "database");
    assert_eq!(told, told_failed("database"));
    let last = w.db.last_run(w.sync).unwrap().unwrap();
    assert_eq!(last.result, Some(RunResult::Failed));
    assert_eq!(last.error_code.as_deref(), Some("database"));

    // The whole sync is gone, so not even the run's own row can be closed.
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let (db, sync) = (w.db.clone(), w.sync);
    let (ended, told) = run_meddled(&w, CancelToken::new(), move || {
        let _ = db.delete_sync(sync);
    })
    .await;
    assert!(ended.is_err());
    assert_eq!(told, told_failed("database"));
}

#[tokio::test]
async fn a_run_that_panics_says_once_that_it_failed_and_lets_go_of_its_folders() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let (ended, told) = run_meddled(&w, CancelToken::new(), || panic!("a mistake")).await;
    assert_eq!(ended.unwrap_err().code(), "internal");
    assert_eq!(told, told_failed("internal"));
    let last = w.db.last_run(w.sync).unwrap().unwrap();
    assert_eq!(last.error_code.as_deref(), Some("internal"));
    // The next run is an ordinary one.
    w.first_run().await;
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("alpha"));
}

#[tokio::test]
async fn a_cancelled_run_says_once_that_it_ended() {
    let w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    let cancel = CancelToken::new();
    let raise = cancel.clone();
    let (ended, told) = run_meddled(&w, cancel, move || raise.cancel()).await;
    let run = ended.unwrap().run;
    assert_eq!(run.result, Some(RunResult::Failed));
    assert!(run.detail.as_deref().unwrap().starts_with("cancelled"));
    assert_eq!(
        told,
        Told {
            started: 1,
            finished: vec![RunResult::Failed],
            worked: vec![(Some(RunResult::Failed), run.error_code, false)],
        }
    );
}

#[tokio::test]
async fn work_at_the_end_of_a_run_that_panics_does_not_silence_the_end() {
    let w = World::new(SyncMode::TwoWay);
    let mut events = w.engine.subscribe();
    let options = RunOptions::manual()
        .approve_everything()
        .with_before_finished(|_| panic!("a mistake"));
    w.engine.run(w.sync, options).await.unwrap();
    let mut finished = 0;
    while let Ok(event) = events.try_recv() {
        finished += usize::from(matches!(event, Event::RunFinished { .. }));
    }
    assert_eq!(finished, 1);
}

/// A run whose task is dropped is a run whose process died: it says
/// nothing and writes nothing, and the next start closes it.
#[tokio::test]
async fn a_dropped_run_is_closed_by_the_next_start() {
    let mut w = World::new(SyncMode::TwoWay);
    put(&w.hub, "a.txt", "alpha");
    w.gate.arm(0, false);
    let options = RunOptions::manual().approve_everything();
    tokio::select! {
        _ = w.engine.run(w.sync, options) => panic!("the store never answers"),
        () = w.gate.tripped() => {}
    }
    assert!(w.db.last_run(w.sync).unwrap().unwrap().is_open());
    w.restart();
    let last = w.db.last_run(w.sync).unwrap().unwrap();
    assert_eq!(last.result, Some(RunResult::Failed));
    assert_eq!(last.error_code.as_deref(), Some("interrupted"));
    w.first_run().await;
}

/// What a store probe or the conformance suite left behind is Ferry's
/// own, like trash and markers: never copied, never deleted, never
/// counted (SPEC §6.14).
#[tokio::test]
async fn spec_6_14_probe_and_conformance_leftovers_are_never_synced() {
    let w = Setup::new(SyncMode::TwoWay).build();
    put(&w.hub, "a.txt", "a");
    put(&w.hub, ".~probe-01h/blob", "probe");
    put(w.target(), "ferry-conformance-7c/deep/file", "suite");
    w.first_run().await;
    assert_eq!(text(w.target(), "a.txt").as_deref(), Some("a"));
    assert!(text(w.target(), ".~probe-01h/blob").is_none());
    assert!(text(&w.hub, "ferry-conformance-7c/deep/file").is_none());
    // And when the probe cleans up after itself, nothing is "deleted".
    w.hub.remove(&p(".~probe-01h"));
    let report = w.run().await;
    assert_eq!(report.pairs[0].summary.changes, 0, "{report:?}");
    assert_eq!(
        text(w.target(), "ferry-conformance-7c/deep/file").as_deref(),
        Some("suite")
    );
}

// ---- SPEC §6.11: the history remembers each target --------------------------------

#[tokio::test]
async fn spec_6_11_a_run_is_remembered_target_by_target() {
    let w = Setup::new(SyncMode::TwoWay)
        .targets(2)
        .review_first_run()
        .build();
    for i in 0..40 {
        put(&w.hub, &format!("f{i:02}.txt"), &format!("file {i}"));
    }
    // The first run of a sync set to review it stops at its guard, on
    // both targets, and says which.
    let first = w.run().await;
    assert_eq!(first.run.result, Some(RunResult::StoppedByGuard));
    let kept = w.engine.pair_outcomes(first.run.id).unwrap();
    assert_eq!(kept.len(), 2);
    for (kept, said) in kept.iter().zip(&first.pairs) {
        assert_eq!(kept.pair, said.pair);
        assert_eq!(kept.result, RunResult::StoppedByGuard);
        assert_eq!(kept.guards, said.guards);
        assert!(kept.guards.contains(&Guard::FirstRun));
        assert_eq!(kept.summary, Some(said.summary));
        assert_eq!(kept.summary.unwrap().copy_to_target, 40);
        assert_eq!(kept.done, 0);
    }
    w.first_run().await;

    // One target away, the other done: each keeps its own ending, in the
    // order of the sync's targets.
    put(&w.hub, "new.txt", "new");
    w.stores.set_down(w.target_locations[0], true);
    let mixed = w.run().await;
    assert_eq!(mixed.run.result, Some(RunResult::DoneWithIssues));
    let kept = w.engine.pair_outcomes(mixed.run.id).unwrap();
    assert_eq!(
        kept.iter().map(|k| (k.pair, k.result)).collect::<Vec<_>>(),
        [
            (w.pairs[0], RunResult::Waiting),
            (w.pairs[1], RunResult::Done)
        ]
    );
    assert_eq!(kept[0].detail, mixed.pairs[0].detail);
    assert!(
        kept[0]
            .detail
            .as_deref()
            .unwrap()
            .starts_with("unreachable")
    );
    assert_eq!(kept[0].summary, None, "it was never planned");
    assert_eq!((kept[1].done, kept[1].failed), (1, 0));
    assert_eq!(kept[1].summary.unwrap().copy_to_target, 1);
    w.stores.set_down(w.target_locations[0], false);

    // Too many deletions: the numbers of the guard are kept with the run,
    // and survive a restart, which a report in memory does not.
    assert!(done(&w.run().await));
    for i in 0..20 {
        w.hub.remove(&p(&format!("f{i:02}.txt")));
    }
    let stopped = w.run().await;
    let mut w = w;
    w.restart();
    let kept = w.engine.pair_outcomes(stopped.run.id).unwrap();
    assert!(
        matches!(
            kept[0].guards[..],
            [Guard::TooManyDeletes {
                side: Side::Target,
                removes: 20,
                files: 41,
                percent: 25,
            }]
        ),
        "{:?}",
        kept[0].guards
    );
    // The earlier runs still say what they said.
    assert_eq!(w.engine.pair_outcomes(first.run.id).unwrap().len(), 2);
    // A run that does not exist has nothing.
    assert!(
        w.engine
            .pair_outcomes(ferry_db::RunId(9_999))
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn spec_5_3_the_next_run_of_a_sync_is_known_only_for_a_schedule() {
    let w = World::new(SyncMode::TwoWay);
    // The default triggers are by hand and on opening the app.
    assert_eq!(w.engine.next_run(w.sync, 0).unwrap(), None);

    let mut spec = ferry_db::SyncSpec::new("Test", w.hub_location, SyncMode::TwoWay);
    spec.conditions = Some(serde_json::json!({ "wifi_only": false }));
    spec.triggers = serde_json::json!([
        "manual",
        { "scheduled": { "every": { "minutes": 30 } } }
    ]);
    w.db.update_sync(w.sync, &spec, 1).unwrap();
    // Never run: owed now.
    let now = 1_800_000_000_000;
    w.set_clock(now);
    assert_eq!(w.engine.next_run(w.sync, 0).unwrap(), Some(now));
    let report = w.first_run().await;
    assert_eq!(
        w.engine.next_run(w.sync, 0).unwrap(),
        Some(report.run.started_at + 30 * 60_000)
    );
    // Switched off, its triggers do not fire.
    w.db.set_sync_enabled(w.sync, false, 2).unwrap();
    assert_eq!(w.engine.next_run(w.sync, 0).unwrap(), None);
    // No such sync.
    assert!(w.engine.next_run(ferry_db::SyncId(999), 0).is_err());
}

/// What one approved run said about folders: the folders named for the
/// hub and for the target, event by event; how many events said
/// "everything"; and how many items finished.
async fn folders_said(w: &World) -> (Vec<Vec<String>>, Vec<Vec<String>>, usize, usize) {
    // Read as it is sent: a run says more than a receiver keeps.
    let mut events = w.engine.subscribe();
    let reader = tokio::spawn(async move {
        let (mut hub, mut target) = (Vec::new(), Vec::new());
        let (mut everything, mut items) = (0, 0);
        loop {
            match events.recv().await {
                Ok(Event::FoldersChanged {
                    side,
                    folders,
                    everything: all,
                    ..
                }) => {
                    everything += usize::from(all);
                    match side {
                        Side::Hub => hub.push(folders),
                        Side::Target => target.push(folders),
                    }
                }
                Ok(Event::ItemFinished { .. }) => items += 1,
                Ok(Event::RunFinished { .. })
                | Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                // Fell behind: the oldest are gone, the rest are read.
                Ok(_) | Err(_) => {}
            }
        }
        (hub, target, everything, items)
    });
    let report = w.run_yes().await;
    assert!(
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{report:?}"
    );
    reader.await.unwrap()
}

fn each_once(events: &[Vec<String>]) -> Vec<String> {
    for folders in events {
        let mut sorted = folders.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(&sorted, folders, "sorted, and each folder once");
    }
    let mut all: Vec<String> = events.iter().flatten().cloned().collect();
    all.sort();
    all.dedup();
    all
}

#[tokio::test]
async fn a_run_says_which_folders_it_wrote_into_once_each_and_not_per_file() {
    let w = World::new(SyncMode::TwoWay);
    // Three hundred files in three folders, and one at the top.
    for folder in ["a", "a/deep", "b"] {
        for index in 0..100 {
            put(&w.hub, &format!("{folder}/f{index:03}.txt"), "x");
        }
    }
    put(&w.hub, "top.txt", "t");
    let (hub, target, everything, items) = folders_said(&w).await;
    assert!(items >= 301, "{items} items were applied");
    // Nothing was written on the hub.
    assert!(each_once(&hub).is_empty(), "{hub:?}");
    assert_eq!(everything, 0);
    // A handful of events for the whole run, the parents of the folders
    // that were made among them.
    assert!(target.len() <= 5, "{} events", target.len());
    assert_eq!(each_once(&target), ["", "a", "a/deep", "b"]);

    // The other way, and every kind of change: a new file, a changed one
    // and a deleted one, all made on the target.
    w.clock.advance(60_000);
    put(w.target(), "b/new.txt", "n");
    put(w.target(), "a/f000.txt", "changed");
    assert!(w.target().remove(&p("a/deep/f001.txt")));
    let (hub, target, _, _) = folders_said(&w).await;
    // The top too: that is where the trash the deleted file went to is.
    assert_eq!(
        each_once(&hub),
        ["", "a", "a/deep", "b"],
        "the hub's folders"
    );
    assert!(target.is_empty(), "the target was only read: {target:?}");

    // A run with nothing to do says nothing.
    let (hub, target, _, _) = folders_said(&w).await;
    assert!(hub.is_empty() && target.is_empty());
}

#[tokio::test]
async fn a_run_that_writes_into_more_folders_than_an_event_names_says_everything() {
    let w = World::new(SyncMode::Mirror);
    let folders = ferry_engine::FOLDERS_PER_EVENT + 40;
    for index in 0..folders {
        put(&w.hub, &format!("d{index:04}/f.txt"), "x");
    }
    let (_, target, everything, _) = folders_said(&w).await;
    assert!(
        everything >= 1,
        "{} events, none said everything",
        target.len()
    );
    assert!(
        target
            .iter()
            .all(|folders| folders.len() <= ferry_engine::FOLDERS_PER_EVENT),
        "an event named more folders than it may"
    );
}

// ---- SPEC §6.5, §6.20, 22: a name collision, and the order of several targets --

/// The sync's collision issues: pair, path, code.
fn collisions(w: &World) -> Vec<(ferry_db::PairId, String, String)> {
    w.db.issues(w.sync, ferry_db::PageRequest::first(100))
        .unwrap()
        .items
        .into_iter()
        .filter(|i| i.code.ends_with("_collision"))
        .map(|i| (i.pair_id, i.path, i.code))
        .collect()
}

/// Two targets, the first of which ignores case and already holds
/// `docs/s.txt`. The second brings a newer `docs/s.txt` and a new
/// `Docs/r.txt` to the hub. To the first target `Docs` and `docs` are one
/// name, and the one it already holds keeps its place (SPEC §6.5): it
/// goes on following `docs`, and `Docs`, though first in sort order, is
/// the collision reported.
///
/// That is so in whichever order its pair meets the two names. This plays
/// both, each a history a person can make: one run after both edits, in
/// which the pair meets the two names together in the extra pass, and a
/// run after each. A run killed part-way and started again turns the one
/// order into the other (scenario seed 2689), and under the rule this
/// one replaced, first in sort order whatever was there, the two ended
/// differently: the target followed `Docs` into its `docs` folder and its
/// `docs/s.txt` stayed at whatever it had when the names first met.
#[tokio::test]
async fn spec_6_20_a_name_a_target_already_holds_keeps_its_place_in_either_order() {
    let build = || async {
        let mut setup = Setup::new(SyncMode::TwoWay);
        setup.targets = vec![
            Abilities::all().without(Ability::CaseSensitive),
            Abilities::all(),
        ];
        let w = setup.build();
        put(&w.hub, "docs/s.txt", "old");
        w.first_run().await;
        for store in &w.targets {
            assert_eq!(text(store, "docs/s.txt").as_deref(), Some("old"));
            store.advance_clock(600_000);
        }
        w
    };

    // One run after both edits: the first target's pair meets the two
    // names together, in the extra pass of SPEC §6.11.
    let together = build().await;
    put(&together.targets[1], "docs/s.txt", "newer");
    put(&together.targets[1], "Docs/r.txt", "new");
    let report = together.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    assert_eq!(report.pairs[0].passes, 2, "{report:?}");
    // The run says how many issues the pair has, though its first pass
    // met none.
    assert_eq!(report.pairs[0].issues, 1, "{report:?}");

    // A run after each edit: the pair carries the newer file across
    // before the other name arrives.
    let apart = build().await;
    put(&apart.targets[1], "docs/s.txt", "newer");
    assert!(done(&apart.run().await));
    put(&apart.targets[1], "Docs/r.txt", "new");
    let report = apart.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));

    for (w, what) in [(&together, "together"), (&apart, "apart")] {
        // The hub and the target that tells the two names apart agree.
        assert_eq!(user_files(&w.hub), user_files(&w.targets[1]), "{what}");
        assert_eq!(text(&w.hub, "docs/s.txt").as_deref(), Some("newer"));
        assert_eq!(text(&w.hub, "Docs/r.txt").as_deref(), Some("new"));
        // The target that cannot holds the name it held, kept up to date,
        // and nothing of the other.
        assert_eq!(
            user_files(&w.targets[0])
                .iter()
                .map(|(path, bytes)| (path.as_str(), bytes.as_ref()))
                .collect::<Vec<_>>(),
            [("docs/s.txt", &b"newer"[..])],
            "{what}"
        );
        // The collision is in the Issues list, once, for that pair, and
        // it is the newcomer.
        assert_eq!(
            collisions(w),
            [(w.pairs[0], "Docs".to_owned(), "case_collision".to_owned())],
            "{what}"
        );
        // The sync has settled, and the only thing in any trash is the
        // version that was replaced.
        let again = w.run().await;
        assert!(
            again.pairs.iter().all(|p| p.summary.changes == 0),
            "{what}: {again:?}"
        );
        assert_eq!(collisions(w).len(), 1, "{what}");
        for store in std::iter::once(&w.hub).chain(&w.targets) {
            assert!(
                trash_files(store).values().all(|b| b.as_ref() == b"old"),
                "{what}: {:?}",
                trash_files(store)
            );
        }
    }
}

/// What the rule cannot make the same in every order, and why the
/// generated histories still leave something out (`check_p4` in
/// `scenarios.rs`): two colliding names that are *both new* to a target
/// that ignores case.
///
/// Three targets; the first ignores case. The second makes `docs/a.txt`
/// and the third `Docs/c.txt`. In one uninterrupted run the first
/// target's pair meets both names at once, in the extra pass, holds
/// neither, and is given the first in sort order: `Docs`. Had that run
/// been killed once `docs` had reached the hub and started again, the
/// pair would have met `docs` alone, taken it, and kept it when `Docs`
/// arrived: by then it is the name already there. No rule that looks at
/// what is there now can tell these apart without undoing the other, and
/// in the second the target was right to take `docs`: nothing else
/// existed. Both ends are the specified outcome, nothing is lost in
/// either, and each is settled (SPEC §6.20, 22).
#[tokio::test]
async fn spec_6_20_of_two_new_colliding_names_the_one_a_target_gets_depends_on_the_order() {
    let build = || async {
        let mut setup = Setup::new(SyncMode::TwoWay);
        setup.targets = vec![
            Abilities::all().without(Ability::CaseSensitive),
            Abilities::all(),
            Abilities::all(),
        ];
        let w = setup.build();
        put(&w.hub, "keep.txt", "kept");
        w.first_run().await;
        for store in &w.targets {
            store.advance_clock(600_000);
        }
        w
    };
    let everything = [
        ("Docs/c.txt", &b"third"[..]),
        ("docs/a.txt", &b"second"[..]),
        ("keep.txt", &b"kept"[..]),
    ];
    let files = |store: &ferry_store::backend::sim::SimStore| -> Vec<(String, Vec<u8>)> {
        user_files(store)
            .into_iter()
            .map(|(path, bytes)| (path, bytes.to_vec()))
            .collect()
    };
    let settled = |w: &World, what: &str| {
        // Everywhere that can hold both names holds everything.
        for store in [&w.hub, &w.targets[1], &w.targets[2]] {
            assert_eq!(
                files(store),
                everything
                    .iter()
                    .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
                    .collect::<Vec<_>>(),
                "{what}"
            );
            assert!(trash_files(store).is_empty(), "{what}");
        }
        assert!(trash_files(&w.targets[0]).is_empty(), "{what}");
    };

    // One run, uninterrupted.
    let together = build().await;
    put(&together.targets[1], "docs/a.txt", "second");
    put(&together.targets[2], "Docs/c.txt", "third");
    let report = together.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    settled(&together, "together");
    assert_eq!(
        files(&together.targets[0]),
        [
            ("Docs/c.txt".to_owned(), b"third".to_vec()),
            ("keep.txt".to_owned(), b"kept".to_vec())
        ]
    );
    assert_eq!(
        collisions(&together),
        [(
            together.pairs[0],
            "docs".to_owned(),
            "case_collision".to_owned()
        )]
    );

    // The same edits, with the first target's pair meeting the hub once
    // between them: what a kill and a second start make of the run above.
    let apart = build().await;
    put(&apart.targets[1], "docs/a.txt", "second");
    assert!(done(&apart.run().await));
    put(&apart.targets[2], "Docs/c.txt", "third");
    let report = apart.run().await;
    assert_eq!(report.run.result, Some(RunResult::DoneWithIssues));
    settled(&apart, "apart");
    assert_eq!(
        files(&apart.targets[0]),
        [
            ("docs/a.txt".to_owned(), b"second".to_vec()),
            ("keep.txt".to_owned(), b"kept".to_vec())
        ]
    );
    assert_eq!(
        collisions(&apart),
        [(
            apart.pairs[0],
            "Docs".to_owned(),
            "case_collision".to_owned()
        )]
    );

    // Each has settled where it is: the name a target has is the name it
    // keeps.
    for (w, what) in [(&together, "together"), (&apart, "apart")] {
        let before = files(&w.targets[0]);
        let again = w.run().await;
        assert!(
            again.pairs.iter().all(|p| p.summary.changes == 0),
            "{what}: {again:?}"
        );
        assert_eq!(files(&w.targets[0]), before, "{what}");
        assert_eq!(collisions(w).len(), 1, "{what}");
    }
}

// ---- SPEC §6.20, 10: a folder that makes way, and a run killed on the way ------

/// A target puts a file where a synced folder was. Uninterrupted, the hub
/// trashes the folder's files, removes the folder and takes the file.
/// Killed at any store call, before it or after, and run again, it ends
/// the same way: the file under its own name on both sides, and never a
/// conflict copy of it (P4; scenario seed 1798045758).
#[tokio::test]
async fn spec_6_20_a_folder_making_way_for_a_file_survives_a_kill_at_every_call() {
    // The hub of the seed that found it has no rename, so its trash is a
    // copy and a delete; a plain hub renames. Both are cut everywhere.
    for hub in [
        Abilities::all(),
        Abilities::all()
            .without(Ability::Rename)
            .without(Ability::StableIds),
        Abilities::all()
            .without(Ability::Rename)
            .without(Ability::Copy)
            .without(Ability::AtomicWrites),
    ] {
        let build = || async {
            let w = Setup::new(SyncMode::TwoWay).hub(hub).build();
            put(&w.hub, "thing/inner.txt", "inside");
            put(&w.hub, "thing/deep/more.txt", "further inside");
            put(&w.hub, "other.txt", "beside");
            w.first_run().await;
            w.target().advance_clock(600_000);
            w.target().remove(&p("thing"));
            put(w.target(), "thing", "now a file");
            w
        };
        let (calls, expected) = {
            let w = build().await;
            let before = w.gate.calls();
            let report = w.run_yes().await;
            assert!(done(&report), "{report:?}");
            assert!(w.open_conflicts().is_empty());
            assert_eq!(text(&w.hub, "thing").as_deref(), Some("now a file"));
            (w.gate.calls() - before, user_files(&w.hub))
        };
        assert!(calls > 8, "{calls}");
        for cut in 0..=calls {
            for after in [false, true] {
                let mut w = build().await;
                w.gate.arm(cut, after);
                {
                    let run = w
                        .engine
                        .run(w.sync, RunOptions::manual().approve_everything());
                    tokio::pin!(run);
                    tokio::select! {
                        biased;
                        _ = &mut run => {}
                        () = w.gate.tripped() => {}
                    }
                }
                w.restart();
                let what = format!("hub {hub:?}, killed at call {cut}, after it: {after}");
                let mut quiet = false;
                for _ in 0..4 {
                    let report = w.run_yes().await;
                    assert!(done(&report), "{what}: {report:?}");
                    if report.pairs[0].summary.changes == 0 {
                        quiet = true;
                        break;
                    }
                }
                assert!(quiet, "{what}: the sync never settled");
                assert_eq!(user_files(&w.hub), expected, "{what}");
                assert_eq!(user_files(w.target()), expected, "{what}");
                assert!(w.open_conflicts().is_empty(), "{what}");
                // What the folder held is in the hub's trash, all of it.
                let trashed: Vec<String> = trash_files(&w.hub)
                    .values()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .collect();
                for content in ["inside", "further inside"] {
                    assert!(trashed.iter().any(|t| t == content), "{what}: {trashed:?}");
                }
            }
        }
    }
}

// ---- SPEC §6.7, §6.8: a folder of a side that is another disk --------------------

/// A folder in a sync may be another disk, as a mounted one is: what goes
/// from there to the trash, or from there to another folder, cannot be
/// renamed. Killed at any store call and run again it ends the same way.
#[tokio::test]
async fn spec_6_8_trash_and_renames_reach_over_another_disk_and_survive_a_kill_at_every_call() {
    for side in [
        Abilities::all(),
        Abilities::all()
            .without(Ability::Copy)
            .without(Ability::AtomicWrites),
    ] {
        let build = || async {
            let w = Setup::new(SyncMode::TwoWay).target(side).build();
            w.target().mkdir(&p("usb")).unwrap();
            w.target().set_other_disk(Some(&p("usb")));
            put(&w.hub, "usb/gone.txt", "deleted here, to trash there");
            put(&w.hub, "usb/edited.txt", "the old text");
            put(&w.hub, "usb/moved.txt", "goes to the other disk");
            put(&w.hub, "here/tree/a.txt", "a folder that moves over, a");
            put(
                &w.hub,
                "here/tree/deep/b.txt",
                "a folder that moves over, b",
            );
            put(&w.hub, "other.txt", "beside");
            w.first_run().await;
            w.hub.advance_clock(600_000);
            w.hub.remove(&p("usb/gone.txt"));
            put(&w.hub, "usb/edited.txt", "the new text");
            for (from, to) in [
                ("usb/moved.txt", "here/moved.txt"),
                ("here/tree", "usb/tree"),
            ] {
                ferry_store::Store::rename(&w.hub, &p(from), &p(to))
                    .await
                    .unwrap();
            }
            w
        };
        let (calls, expected) = {
            let w = build().await;
            let before = w.gate.calls();
            let report = w.run_yes().await;
            assert!(done(&report), "{report:?}");
            assert!(w.open_conflicts().is_empty());
            (w.gate.calls() - before, user_files(&w.hub))
        };
        assert_eq!(expected.len(), 5);
        assert!(calls > 20, "{calls}");
        for cut in 0..=calls {
            for after in [false, true] {
                let mut w = build().await;
                w.gate.arm(cut, after);
                {
                    let run = w
                        .engine
                        .run(w.sync, RunOptions::manual().approve_everything());
                    tokio::pin!(run);
                    tokio::select! {
                        biased;
                        _ = &mut run => {}
                        () = w.gate.tripped() => {}
                    }
                }
                w.restart();
                let what = format!("target {side:?}, killed at call {cut}, after it: {after}");
                let mut quiet = false;
                for _ in 0..4 {
                    let report = w.run_yes().await;
                    assert!(done(&report), "{what}: {report:?}");
                    if report.pairs[0].summary.changes == 0 {
                        quiet = true;
                        break;
                    }
                }
                assert!(quiet, "{what}: the sync never settled");
                assert_eq!(user_files(&w.hub), expected, "{what}");
                assert_eq!(user_files(w.target()), expected, "{what}");
                assert!(w.open_conflicts().is_empty(), "{what}");
                let trashed: Vec<String> = trash_files(w.target())
                    .values()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
                    .collect();
                for content in ["deleted here, to trash there", "the old text"] {
                    assert!(trashed.iter().any(|t| t == content), "{what}: {trashed:?}");
                }
                assert_eq!(temporary_files(w.target()), Vec::<String>::new(), "{what}");
            }
        }
    }
}

/// The names of the temporary files in a store.
fn temporary_files(store: &ferry_store::backend::sim::SimStore) -> Vec<String> {
    let files = store.files();
    let names = files.keys().filter(|path| path.contains(".~tmp-"));
    names.cloned().collect()
}

/// The drive goes away at any call while files go to another disk of it, and
/// then the copy that grows under a hidden name cannot be removed either. The
/// run after it is back removes it, whatever its age (SPEC §6.13).
#[tokio::test]
async fn spec_6_13_a_drive_that_goes_away_keeps_no_hidden_copy() {
    let mut met = 0;
    for cut in 0..60 {
        let w = World::new(SyncMode::TwoWay);
        w.target().mkdir(&p("usb")).unwrap();
        w.target().set_other_disk(Some(&p("usb")));
        put(&w.hub, "usb/gone.txt", "deleted here, to trash there");
        put(&w.hub, "usb/moved.txt", "goes to the other disk");
        put(&w.hub, "other.txt", "beside");
        w.first_run().await;
        w.hub.advance_clock(600_000);
        w.hub.remove(&p("usb/gone.txt"));
        ferry_store::Store::rename(&w.hub, &p("usb/moved.txt"), &p("moved.txt"))
            .await
            .unwrap();
        w.target().fail_after(
            cut,
            ferry_store::Error::new(ferry_store::ErrorKind::Unreachable, "the drive is away"),
        );
        w.run_yes().await;
        met += temporary_files(w.target()).len();
        w.target().clear_faults();
        w.run_yes().await;
        assert_eq!(
            temporary_files(w.target()),
            Vec::<String>::new(),
            "cut {cut}"
        );
        assert_eq!(user_files(w.target()), user_files(&w.hub), "cut {cut}");
        let trashed = trash_files(w.target());
        assert!(
            trashed
                .values()
                .any(|b| b.as_ref() == b"deleted here, to trash there"),
            "cut {cut}: {trashed:?}"
        );
    }
    assert!(met > 0, "no cut left a hidden copy, so nothing was tested");
}

// ---- an answer that is lost (SPEC §6.6, §6.8) -----------------------------------

/// A store that copies and replaces in one step asks again by itself after
/// silence, and its second request meets its own copy: "already there". Every
/// place in the trash would be taken that way, and the file could not be
/// replaced for the rest of the day.
#[tokio::test(start_paused = true)]
async fn spec_6_8_a_copy_to_the_trash_that_was_made_is_not_made_again() {
    for error in [
        StoreError::conflict("already there").with_reason(Reason::AlreadyExists),
        StoreError::unreachable("no answer"),
        StoreError::corrupt("?"),
    ] {
        let w = Setup::new(SyncMode::TwoWay)
            .target(Abilities::all())
            .build();
        put(&w.hub, "doc.txt", "original");
        w.first_run().await;
        put(&w.hub, "doc.txt", "edited on the hub");
        w.target()
            .inject(Fault::fail(error).on(Op::Copy).when(When::After));
        assert!(done(&w.run().await));
        assert_eq!(
            text(w.target(), "doc.txt").as_deref(),
            Some("edited on the hub")
        );
        assert_eq!(trash_files(w.target()).len(), 1);
        assert_eq!(w.trash(w.pair()).len(), 1);
    }
}

/// The same place in the trash, held by another file: that one is not taken
/// for the copy, and is not touched.
#[tokio::test(start_paused = true)]
async fn spec_6_8_a_place_in_the_trash_that_is_taken_is_left_alone() {
    let w = Setup::new(SyncMode::TwoWay)
        .target(Abilities::all())
        .build();
    put(&w.hub, "doc.txt", "original");
    w.first_run().await;
    let day = ferry_engine::names::date_stamp(ferry_engine::Clock::now(&*w.clock), 0);
    let place = ferry_engine::names::trash_path(&day, "doc.txt", 1);
    put(w.target(), &place, "somebody");
    put(&w.hub, "doc.txt", "edited on the hub");
    assert!(done(&w.run().await));
    let trash = trash_files(w.target());
    assert_eq!(trash.len(), 2);
    assert_eq!(trash.get(&place).map(|b| &b[..]), Some(&b"somebody"[..]));
    let listed = w.trash(w.pair());
    assert_eq!(listed.len(), 1);
    assert_ne!(listed[0].trash_path, place);
}

/// A file goes to the trash, and the store is gone before it says so. The
/// next run finds the file there and lists it, so that it can be put back and
/// expires. One that never got there is not listed.
#[tokio::test(start_paused = true)]
async fn spec_6_8_a_file_that_went_to_the_trash_unheard_is_listed() {
    for when in [When::After, When::Before] {
        let w = Setup::new(SyncMode::TwoWay).build();
        put(&w.hub, "gone.txt", "old");
        put(&w.hub, "pad.txt", "pad");
        w.first_run().await;
        w.hub.remove(&p("gone.txt"));
        // The rename does its work, and nothing is heard from then on.
        let away = StoreError::unreachable("gone away");
        w.target()
            .inject(Fault::fail(away.clone()).on(Op::Rename).when(when));
        w.target()
            .inject(Fault::fail(away).on(Op::Stat).at(&p("gone.txt")).skip(1));
        w.run().await;
        w.target().clear_faults();
        let went = when == When::After;
        assert_eq!(text(w.target(), "gone.txt").is_none(), went);
        assert!(w.trash(w.pair()).is_empty(), "nobody knows yet");
        w.run().await;
        assert_eq!(text(w.target(), "gone.txt"), None);
        let trash = trash_files(w.target());
        let listed: Vec<String> = w
            .trash(w.pair())
            .into_iter()
            .map(|row| row.trash_path)
            .collect();
        assert_eq!(listed, trash.keys().cloned().collect::<Vec<_>>());
        assert_eq!(listed.len(), 1);
        assert!(w.db.on_the_way_to_trash(w.pair()).unwrap().is_empty());
    }
}

/// On a store that cannot rename, a conflict copy is a copy and a delete. A
/// copy that was made and not heard of is that copy, not a stranger beside
/// which a second one is needed.
#[tokio::test(start_paused = true)]
async fn spec_6_7_a_conflict_copy_that_was_made_unheard_is_not_made_twice() {
    for error in [
        StoreError::unreachable("no answer"),
        StoreError::corrupt("?"),
        StoreError::conflict("already there").with_reason(Reason::AlreadyExists),
    ] {
        let w = Setup::new(SyncMode::TwoWay)
            .target(Abilities::all().without(Ability::Rename))
            .build();
        put(&w.hub, "doc.txt", "original");
        w.first_run().await;
        w.clock.advance(600_000);
        put(&w.hub, "doc.txt", "the hub's");
        put(w.target(), "doc.txt", "the target's own");
        w.target()
            .inject(Fault::fail(error).on(Op::Copy).when(When::After).once());
        for _ in 0..2 {
            w.run().await;
        }
        for side in [&w.hub, w.target()] {
            assert_eq!(user_files(side).len(), 2, "{:?}", user_files(side).keys());
        }
        assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("the hub's"));
    }
}

/// The move to a conflict copy went through on a store that cannot rename,
/// its answer was lost, and the run put the hub's version under the old name.
/// Both versions hold the same bytes. The next run does not take that file
/// for what was left to delete: a deletion nobody made would go to the hub.
#[tokio::test(start_paused = true)]
async fn spec_6_13_a_name_that_was_filled_again_is_not_the_end_of_a_move() {
    let plain = Abilities::all()
        .without(Ability::ContentHash)
        .without(Ability::Rename);
    let w = Setup::new(SyncMode::TwoWay)
        .hub(plain)
        .target(plain)
        .build();
    put(&w.hub, "pad.txt", "pad");
    w.first_run().await;
    put(&w.hub, "doc.txt", "the same");
    w.target().advance_clock(600_000);
    put(w.target(), "doc.txt", "the same");
    let away = StoreError::unreachable("gone away").with_retryable(false);
    w.target().inject(
        Fault::fail(away.clone())
            .on(Op::Delete)
            .at(&p("doc.txt"))
            .when(When::After)
            .once(),
    );
    // The look after it fails too; the one after that does not.
    w.target().inject(
        Fault::fail(away)
            .on(Op::Stat)
            .at(&p("doc.txt"))
            .skip(3)
            .once(),
    );
    for _ in 0..3 {
        w.run().await;
        assert_eq!(text(&w.hub, "doc.txt").as_deref(), Some("the same"));
        assert_eq!(text(w.target(), "doc.txt").as_deref(), Some("the same"));
    }
    assert!(trash_files(&w.hub).is_empty());
}

/// A folder that is kept as a conflict copy on a store that cannot rename,
/// and whose move stops at a file: the next try goes on with it, and makes
/// no second copy.
#[tokio::test(start_paused = true)]
async fn spec_6_7_a_folder_that_was_half_moved_is_not_moved_to_a_second_name() {
    // One answer, and every one in the whole run.
    for times in [1, u64::MAX] {
        let w = Setup::new(SyncMode::TwoWay)
            .target(Abilities::all().without(Ability::Rename))
            .build();
        put(&w.hub, "pad.txt", "pad");
        w.first_run().await;
        put(&w.hub, "thing", "a file");
        put(w.target(), "thing/inner.txt", "in a folder");
        let silence = StoreError::unreachable("no answer");
        w.target().inject(
            Fault::fail(silence)
                .on(Op::Copy)
                .when(When::Before)
                .times(times),
        );
        w.run().await;
        w.target().clear_faults();
        w.run().await;
        for side in [&w.hub, w.target()] {
            let folders: Vec<String> = side
                .tree()
                .into_iter()
                .filter(|(path, item)| item.content.is_none() && path.as_str().starts_with("thing"))
                .map(|(path, _)| path.as_str().to_owned())
                .collect();
            assert_eq!(folders.len(), 1, "{folders:?}");
            assert_eq!(
                text(side, &format!("{}/inner.txt", folders[0])).as_deref(),
                Some("in a folder")
            );
            assert_eq!(text(side, "thing").as_deref(), Some("a file"));
        }
    }
}

/// `Docs` lost its last file to a run that was killed before it removed the
/// folder, and `docs` came meanwhile, for a hub that holds one of the two.
/// The next run removes `Docs` and copies `docs`. An empty `Docs` that no run
/// was removing may be somebody's: it stays, and keeps the name.
#[tokio::test(start_paused = true)]
async fn spec_6_5_an_empty_folder_gives_way_only_if_a_run_was_removing_it() {
    for cut in [true, false] {
        let w = Setup::new(SyncMode::TwoWay)
            .hub(
                Abilities::all()
                    .without(Ability::CaseSensitive)
                    .without(Ability::EmptyFolders),
            )
            .build();
        for n in 0..8 {
            put(&w.hub, &format!("{n}.txt"), "pad");
        }
        put(&w.hub, "Docs/r.txt", "r");
        w.first_run().await;
        if cut {
            w.hub.remove(&p("Docs/r.txt"));
            w.target().inject(
                Fault::fail(StoreError::unreachable("gone away"))
                    .on(Op::Delete)
                    .at(&p("Docs")),
            );
            w.run().await;
            w.target().clear_faults();
            assert_eq!(text(w.target(), "Docs/r.txt"), None);
        } else {
            for side in [&w.hub, w.target()] {
                side.remove(&p("Docs/r.txt"));
            }
            w.run().await;
        }
        assert!(w.target().tree().contains_key(&p("Docs")), "cut: {cut}");
        put(w.target(), "docs/s.txt", "s");
        w.run().await;
        assert_eq!(!w.target().tree().contains_key(&p("Docs")), cut);
        assert_eq!(text(&w.hub, "docs/s.txt").is_some(), cut);
        assert_eq!(text(w.target(), "docs/s.txt").as_deref(), Some("s"));
        w.run().await;
        assert!(w.db.owed_folders(w.pair()).unwrap().is_empty());
    }
}
