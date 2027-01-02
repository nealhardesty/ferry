use std::path::Path;
use std::time::Duration;

use super::*;
use crate::background::{DueRequest, WakeKind};
use crate::core::Tuning;
use crate::core::testing::{config, device_draft, started};
use crate::services::Services;
use crate::sync_runs::{RunRecord, RunResult};
use crate::syncs::{SyncDraft, SyncMode, SyncTrigger, new_sync_draft};

fn run<T>(work: impl Future<Output = T>) -> T {
    runtime::block_on(async { Ok(work.await) }).unwrap()
}

struct Made {
    sync: i64,
    first: i64,
    other: i64,
}

async fn folder(core: &Core, path: &Path) -> i64 {
    let name = path.file_name().unwrap().to_string_lossy();
    core.add_location(device_draft(&name, path, true))
        .await
        .unwrap()
        .id
}

/// A two-way sync between `a` and `b` under `dir`, run a second after a
/// change.
async fn sync_on_change(core: &Core, dir: &Path, filter: &str) -> Made {
    let first = folder(core, &dir.join("a")).await;
    let other = folder(core, &dir.join("b")).await;
    let draft = SyncDraft {
        triggers: vec![SyncTrigger::OnChange { delay_secs: 1 }],
        conditions: None,
        filter_text: filter.to_owned(),
        ..new_sync_draft("Papers".into(), first, vec![other], SyncMode::TwoWay)
    };
    let sync = core.add_sync(draft).await.unwrap().sync.sync.id;
    Made { sync, first, other }
}

fn reported_paths(core: &Core, location: i64, paths: &[&str]) {
    let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
    core.note_reported(location, Some(&paths));
}

async fn by_hand(core: &Core, sync: i64) {
    let run = core.start_sync(sync, RunTrigger::Manual).unwrap();
    let done = run.wait().await.unwrap();
    assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
}

async fn runs(core: &Core, sync: i64) -> Vec<RunRecord> {
    core.sync_runs(sync, None, 50).await.unwrap().runs
}

async fn until_runs(core: &Core, sync: i64, count: usize) {
    for _ in 0..400 {
        let runs = runs(core, sync).await;
        if runs.len() >= count && runs.iter().all(|run| run.ended_ms.is_some()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("never {count} runs");
}

/// Long enough for a report to be looked at, to settle and to start a run.
const LONG_ENOUGH: Duration = Duration::from_millis(2500);

#[test]
fn what_a_run_wrote_starts_nothing_and_what_a_person_wrote_does() {
    let (core, dir) = started();
    run(async {
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        let made = sync_on_change(&core, dir.path(), "*.log\n").await;
        std::fs::write(a.join("one.txt"), "one").unwrap();
        std::fs::create_dir(a.join("sub")).unwrap();
        std::fs::write(a.join("sub/two.txt"), "two").unwrap();
        by_hand(&core, made.sync).await;

        // All that a watcher of both folders says about that run, and what
        // the sync leaves out, and what is Ferry's own.
        std::fs::write(a.join("noise.log"), "1").unwrap();
        std::fs::write(a.join(".DS_Store"), "1").unwrap();
        let wrote = ["one.txt", "sub", "sub/two.txt", "sub/gone.tmp"];
        reported_paths(&core, made.other, &wrote);
        reported_paths(&core, made.first, &wrote);
        reported_paths(&core, made.first, &["", "noise.log", ".DS_Store"]);
        tokio::time::sleep(LONG_ENOUGH).await;
        assert_eq!(runs(&core, made.sync).await.len(), 1, "nothing was news");

        // A file, a file that went, a folder that went, a new folder.
        std::fs::write(b.join("one.txt"), "longer").unwrap();
        reported_paths(&core, made.other, &["one.txt"]);
        until_runs(&core, made.sync, 2).await;
        assert_eq!(
            std::fs::read_to_string(a.join("one.txt")).unwrap(),
            "longer"
        );
        std::fs::create_dir(a.join("new")).unwrap();
        reported_paths(&core, made.first, &["new"]);
        until_runs(&core, made.sync, 3).await;
        std::fs::remove_file(a.join("sub/two.txt")).unwrap();
        reported_paths(&core, made.first, &["sub/two.txt"]);
        until_runs(&core, made.sync, 4).await;
        assert!(!b.join("sub/two.txt").exists());

        // Nobody knows what changed: the run looks.
        core.note_reported(made.first, None);
        until_runs(&core, made.sync, 5).await;
    });
}

#[test]
fn a_folder_that_is_never_quiet_gets_its_run_all_the_same() {
    let (core, dir) = started();
    run(async {
        let made = sync_on_change(&core, dir.path(), "").await;
        std::fs::write(dir.path().join("a/film.mov"), "a piece").unwrap();
        // The newest change is always later than now. Writing for as long
        // is not the same: on a busy computer a second goes by between two
        // pieces, and then the folder was quiet.
        let sync = core.shared.db.sync(SyncId(made.sync)).unwrap();
        let began = tokio::time::Instant::now();
        core.shared.changed_at(&sync, now_ms() + 3_600_000);
        until_runs(&core, made.sync, 1).await;
        let waited = began.elapsed();
        assert!(
            waited >= Duration::from_secs(3),
            "it was given time to become quiet: {waited:?}"
        );
        assert!(dir.path().join("b/film.mov").exists());
    });
}

#[test]
fn a_pause_holds_every_way_to_start_and_what_was_missed_is_one_run() {
    let (config, dir) = config();
    let begin = || {
        runtime::block_on(Core::start_with(
            config.clone(),
            Services::in_memory(),
            Tuning::default(),
        ))
        .unwrap()
    };
    let core = begin();
    let made = run(async {
        let made = sync_on_change(&core, dir.path(), "").await;
        std::fs::write(dir.path().join("a/one.txt"), "one").unwrap();
        by_hand(&core, made.sync).await;
        core.pause(Some(made.sync), None).unwrap();
        assert!(core.pause(Some(999), None).is_err(), "no such sync");
        core.stop().await;
        made
    });

    // It outlasts a restart.
    let core = begin();
    run(async {
        assert_eq!(core.pauses().of(made.sync), Some(Pause { until_ms: None }));
        for name in ["two", "three"] {
            std::fs::write(dir.path().join("a").join(name), name).unwrap();
            reported_paths(&core, made.first, &[name]);
        }
        tokio::time::sleep(LONG_ENOUGH).await;
        let wake = DueRequest {
            wake: WakeKind::Timer,
            deadline_ms: None,
            sync_id: None,
            in_background: false,
        };
        let report = core.run_due_until(wake).unwrap().wait().await.unwrap();
        assert!(report.ran.is_empty(), "{report:?}");
        assert_eq!(report.waiting[0].reason, "paused");
        assert_eq!(runs(&core, made.sync).await.len(), 1);

        // All of them, until a time that is over soon. One cannot be taken
        // out of that.
        let soon = now_ms() + 300;
        core.pause(None, Some(soon)).unwrap();
        let refused = core.resume(Some(made.sync)).unwrap_err();
        assert_eq!(refused.detail().code, "sync.all_paused");
        assert_eq!(core.pauses().of(made.sync), Some(Pause { until_ms: None }));
        assert_eq!(core.pauses().next_end(), Some(soon));
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(core.pauses().all, None, "over by itself");
        core.resume(Some(made.sync)).unwrap();
        assert_eq!(core.pauses(), Pauses::default());

        let due = core.due_syncs(false).await.unwrap();
        assert_eq!(due.len(), 1, "the change was not forgotten");
        let run = core.start_sync(made.sync, due[0].trigger).unwrap();
        run.wait().await.unwrap();
        assert!(dir.path().join("b/three").exists());
        assert!(core.due_syncs(false).await.unwrap().is_empty());
    });
}

#[test]
fn why_says_what_leaves_a_file_out_and_what_was_last_done() {
    let (core, dir) = started();
    run(async {
        let a = dir.path().join("a");
        let made = sync_on_change(&core, dir.path(), "# drafts\n*.tmp\n").await;
        std::fs::create_dir(a.join("sub")).unwrap();
        std::fs::write(a.join("sub/.syncignore"), "\nsecret*\n").unwrap();
        for name in ["one.txt", "x.tmp", "sub/secret.txt", "sub/open.txt"] {
            std::fs::write(a.join(name), name).unwrap();
        }
        by_hand(&core, made.sync).await;
        let why = async |location: i64, path: &str| {
            let mut all = core.why(location, path).await.unwrap();
            assert_eq!(all.len(), 1, "{path}");
            all.remove(0)
        };

        let one = why(made.first, "one.txt").await;
        assert!(one.left_out.is_none() && one.there && one.unchanged && one.in_first_folder);
        assert!(one.synced_ms.is_some());
        let last = one.last.unwrap();
        assert!(matches!(last.action, SyncAction::Copy), "{last:?}");
        assert!(!last.in_first_folder);
        assert_eq!(last.trigger, Some(RunTrigger::Manual));
        // The same file, asked about at the other end.
        let there = why(made.other, "one.txt").await;
        assert!(there.unchanged && !there.in_first_folder);

        assert_eq!(
            why(made.first, "x.tmp").await.left_out,
            Some(WhyNot::Setting {
                at: "x.tmp".into(),
                line: 2,
                pattern: "*.tmp".into()
            })
        );
        // The file with the rules is synced itself: the copy where it was
        // asked about is the one that is named.
        for side in [made.first, made.other] {
            assert_eq!(
                why(side, "sub/secret.txt").await.left_out,
                Some(WhyNot::File {
                    at: "sub/secret.txt".into(),
                    location_id: side,
                    file: "sub/.syncignore".into(),
                    line: 2,
                    pattern: "secret*".into()
                })
            );
        }
        std::fs::write(a.join("one.txt"), "changed since").unwrap();
        assert!(!why(made.first, "one.txt").await.unchanged);
        let never = why(made.first, "no such file").await;
        assert!(!never.there && never.synced_ms.is_none() && never.last.is_none());

        let elsewhere = folder(&core, &dir.path().join("c")).await;
        assert!(core.why(elsewhere, "one.txt").await.unwrap().is_empty());
    });
}
