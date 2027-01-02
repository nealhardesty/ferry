//! A location that comes to lead elsewhere (SPEC §6.19): no job whose paths
//! were chosen at the old place does anything at the new one, whenever the
//! app dies, and nothing a person brought in or changed is lost.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::{World, asking, done, files, p, put, settled, strings, text};
use ferry_db::{LED_ELSEWHERE, LocationSpec};
use ferry_ops::{ClashChoice, ClashPolicy, ErrorKind, Job, Ops, SaveMode, SaveOutcome};
use ferry_ops::{TransferKind, TransferState};
use ferry_store::backend::sim::{Fault, Op, SimStore};

fn slow() -> Fault {
    Fault::delay(Duration::from_millis(60)).on(Op::Write)
}

fn lead_elsewhere(w: &World) {
    let spec = LocationSpec::device("B", "/elsewhere");
    w.db.redirect_location(w.b, &spec, &[], 9).unwrap();
}

async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

fn copy(w: &World, from: &str, to: &str) -> Job {
    w.ops
        .copy(w.a, strings(&[from]), w.b, to, ClashPolicy::Ask)
        .unwrap()
}

/// One thing at a time, with a copy that runs and a delete that waits.
async fn busy() -> (World, Job, Job) {
    let w = World::with(SimStore::new(), SimStore::new(), |c| {
        c.jobs_at_once = 1;
        c.files_at_once = 1;
    });
    for n in 0..5 {
        put(&w.sa, &format!("d/f{n}"), "some content");
    }
    put(&w.sb, "old", "old");
    w.sb.inject(slow());
    let running = copy(&w, "d", "");
    let waiting = w.ops.delete(w.b, strings(&["old"])).unwrap();
    while files(&w.sb).len() < 2 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    (w, running, waiting)
}

#[tokio::test]
async fn what_was_held_goes_on_when_nothing_was_changed() {
    let (w, running, waiting) = busy().await;
    put(&w.sa, "here", "here");
    let held = w.ops.hold(&[w.b]).await.unwrap();
    assert!(held.covers(&[w.b]) && !held.covers(&[w.a, w.b]));
    let then = files(&w.sb);
    a_moment().await;
    assert_eq!(files(&w.sb), then, "nothing runs there");
    let state = |job: &Job| w.ops.job(job.id).unwrap().state;
    assert_eq!(state(&running), TransferState::Interrupted);
    assert_eq!(state(&waiting), TransferState::Queued);
    // The others are not in its way.
    let other = w
        .ops
        .copy(w.a, strings(&["here"]), w.a, "beside", ClashPolicy::Ask)
        .unwrap();
    done(&w.ops, other.id).await;
    drop(held);
    done(&w.ops, running.id).await;
    done(&w.ops, waiting.id).await;
    assert_eq!(files(&w.sb).len(), 5);
}

#[tokio::test]
async fn every_job_there_ends_and_none_can_be_resumed() {
    let (w, running, waiting) = busy().await;
    let paused = copy(&w, "d", "paused");
    w.ops.pause(paused.id).unwrap();
    let held = w.ops.hold(&[w.b]).await.unwrap();
    let late = copy(&w, "d", "late");
    let then = files(&w.sb);
    lead_elsewhere(&w);
    let mut events = w.ops.subscribe();
    drop(held);
    let mut told = Vec::new();
    while let Some(event) = events.try_next() {
        if let ferry_ops::OpsEvent::JobChanged(job) = event {
            told.push(job.id);
        }
    }
    for job in [running, waiting, paused, late] {
        let now = w.ops.job(job.id).unwrap();
        assert_eq!(now.state, TransferState::Failed, "{now:?}");
        assert_eq!(now.error_code.as_deref(), Some(LED_ELSEWHERE));
        assert!(!now.can_resume());
        assert!(told.contains(&job.id), "the list is told");
        let refused = w.ops.resume(job.id).unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Conflict);
    }
    a_moment().await;
    assert_eq!(files(&w.sb), then);
}

#[tokio::test]
async fn a_failed_delete_is_not_resumed_at_the_new_place() {
    let w = World::new();
    put(&w.sb, "a", "a");
    w.sb.inject(Fault::transient().on(Op::Delete));
    let job = w.ops.delete(w.b, strings(&["a"])).unwrap();
    assert!(settled(&w.ops, job.id).await.can_resume());
    w.sb.clear_faults();
    lead_elsewhere(&w);
    w.ops.resume(job.id).unwrap_err();
    a_moment().await;
    assert_eq!(text(&w.sb, "a").as_deref(), Some("a"));
}

/// The app dies before the change, and right after it.
#[tokio::test]
async fn wherever_the_app_dies_nothing_old_is_done_at_the_new_place() {
    for changed in [false, true] {
        let (w, running, waiting) = busy().await;
        let held = w.ops.hold(&[w.b]).await.unwrap();
        if changed {
            lead_elsewhere(&w);
        }
        std::mem::forget(held);
        let then = files(&w.sb);
        w.sb.clear_faults();
        let next: Ops = w.relaunch();
        next.start().unwrap();
        if changed {
            a_moment().await;
            assert_eq!(files(&w.sb), then);
            for job in [running, waiting] {
                next.resume(job.id).unwrap_err();
            }
        } else {
            // Still the old place: as after any other end of the app.
            done(&next, waiting.id).await;
            let job = next.job(running.id).unwrap();
            assert_eq!(job.state, TransferState::Interrupted);
            next.resume(job.id).unwrap();
            done(&next, job.id).await;
        }
    }
}

/// What another app gave Ferry may exist nowhere else by now. It waits, and
/// asks about names again.
#[tokio::test]
async fn an_import_is_kept_and_waits_for_a_person() {
    let w = World::new();
    let shared = w.dir.path().join("note.txt");
    std::fs::write(&shared, "mine").unwrap();
    w.sb.inject(Fault::delay(Duration::from_secs(5)).on(Op::Write));
    let job = w
        .ops
        .import(
            vec![shared.to_string_lossy().into_owned()],
            w.b,
            "in",
            ClashPolicy::Replace,
        )
        .unwrap();
    a_moment().await;
    let held = w.ops.hold(&[w.b]).await.unwrap();
    lead_elsewhere(&w);
    w.sb.clear_faults();
    put(&w.sb, "in/note.txt", "theirs");
    drop(held);
    a_moment().await;
    let now = w.ops.job(job.id).unwrap();
    assert_eq!(now.kind, TransferKind::Upload);
    assert_eq!(now.state, TransferState::Paused);
    assert_eq!(now.error_code.as_deref(), Some(LED_ELSEWHERE));
    assert_eq!(text(&w.sb, "in/note.txt").as_deref(), Some("theirs"));
    w.ops.resume(job.id).unwrap();
    asking(&w.ops, job.id).await;
    w.ops
        .answer_clash(job.id, ClashChoice::KeepBoth, false)
        .unwrap();
    done(&w.ops, job.id).await;
    assert_eq!(text(&w.sb, "in/note.txt").as_deref(), Some("theirs"));
    assert_eq!(files(&w.sb).len(), 2);
}

/// What was changed in an open file stays, and is never saved over the file
/// of that name at the new place without asking, be it the same in size and
/// time. However the app holds it: as a working copy, or in memory.
#[tokio::test]
async fn an_edit_that_was_not_saved_is_kept_and_overwrites_nothing() {
    let w = World::new();
    put(&w.sb, "a.txt", "first");
    put(&w.sb, "b.txt", "other");
    let edited = w.ops.open_file(w.b, "a.txt").finish().await.unwrap();
    std::fs::write(&edited.local_path, "edited by me").unwrap();
    w.ops.open_file(w.b, "b.txt").finish().await.unwrap();
    let small = w.ops.read_small(w.b, "a.txt").await.unwrap().stamp;
    lead_elsewhere(&w);

    let now = w.ops.working_copy(&edited.id).await.unwrap();
    assert!(now.edited);
    assert_eq!(
        std::fs::read_to_string(&now.local_path).unwrap(),
        "edited by me"
    );
    let asked = SaveMode::IfUnchanged;
    let whole = w.ops.save_working_copy(&edited.id, asked).await.unwrap();
    let bytes = || b"from memory".to_vec();
    let from_memory = w
        .ops
        .write_small(w.b, "a.txt", bytes(), &small, asked)
        .await
        .unwrap();
    for saved in [whole, from_memory] {
        assert!(
            matches!(saved, SaveOutcome::Changed { current: Some(_) }),
            "{saved:?}"
        );
    }
    let stream = w
        .ops
        .begin_save(w.b, "a.txt", Some(&small), asked, None)
        .await
        .unwrap();
    assert!(stream.changed());
    assert_eq!(text(&w.sb, "a.txt").as_deref(), Some("first"));
    let kept = SaveMode::ConflictCopy;
    w.ops.save_working_copy(&edited.id, kept).await.unwrap();
    assert_eq!(files(&w.sb).len(), 3);
    // The person said to save over it: from then on it is a file like any.
    let over = SaveMode::Overwrite;
    w.ops.save_working_copy(&edited.id, over).await.unwrap();
    std::fs::write(&edited.local_path, "once more").unwrap();
    let again = w.ops.save_working_copy(&edited.id, asked).await.unwrap();
    assert!(matches!(again, SaveOutcome::Saved(_)), "{again:?}");
    // One only looked at is fetched again.
    w.sb.take_log();
    w.ops.open_file(w.b, "b.txt").finish().await.unwrap();
    assert_eq!(w.sb.count(Op::Read), 1);
    assert!(w.sb.get(&p("b.txt")).is_some());
}
