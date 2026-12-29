//! Asking before a large transfer on mobile data (SPEC §9.7).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{World, done, put, settled, text};
use ferry_db::{ClashPolicy, TransferId, TransferState};
use ferry_ops::{ErrorKind, Job, JobPhase, MobileDataQuestion, OpsEvent};
use ferry_store::backend::sim::{Op, SimStore};

fn world() -> World {
    let w = World::new();
    w.stores.on_the_network(w.b);
    put(&w.sa, "photos/one.jpg", &"1".repeat(60));
    put(&w.sa, "photos/two.jpg", &"2".repeat(50));
    put(&w.sa, "note.txt", "small");
    w
}

fn copy(w: &World, path: &str) -> Job {
    w.ops
        .copy(w.a, vec![path.into()], w.b, "", ClashPolicy::Ask)
        .unwrap()
}

async fn asked(w: &World, id: TransferId) -> MobileDataQuestion {
    for _ in 0..10_000 {
        let job = w.ops.job(id).unwrap();
        if let Some(question) = job.mobile_data {
            assert_eq!(job.phase, JobPhase::Asking);
            assert_eq!(job.state, TransferState::Running);
            return question;
        }
        assert!(!job.state.is_finished(), "ended without asking: {job:?}");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    panic!("never asked");
}

fn wrote_nothing(store: &SimStore) {
    assert_eq!(store.count(Op::Write), 0, "{:?}", store.log());
}

#[tokio::test]
async fn above_the_limit_it_asks_before_anything_moves_and_goes_on_when_told() {
    let w = world();
    w.ops.ask_above(Some(100));
    let mut events = w.ops.subscribe();
    let job = copy(&w, "photos");
    let question = asked(&w, job.id).await;
    assert_eq!(
        question,
        MobileDataQuestion {
            job: job.id,
            bytes: 110,
            files: 2,
            unknown_files: 0,
            resumed: false,
        }
    );
    tokio::time::sleep(Duration::from_millis(30)).await;
    wrote_nothing(&w.sb);
    assert_eq!(w.sa.count(Op::Read), 0);
    w.ops.use_mobile_data(job.id).unwrap();
    let ended = done(&w.ops, job.id).await;
    assert_eq!(ended.mobile_data, None);
    assert_eq!(text(&w.sb, "photos/two.jpg").unwrap().len(), 50);
    // Every display hears of the question, and that it has gone.
    let mut heard = Vec::new();
    while let Some(event) = events.try_next() {
        if let OpsEvent::JobChanged(job) = event {
            heard.push(job.mobile_data.is_some());
        }
    }
    heard.dedup();
    assert_eq!(heard, [false, true, false]);
    assert_eq!(
        w.ops.use_mobile_data(job.id).unwrap_err().kind,
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn cancel_leaves_everything_as_it_was() {
    let w = world();
    w.ops.ask_above(Some(100));
    let job = w
        .ops
        .move_items(w.a, vec!["photos".into()], w.b, "", ClashPolicy::Ask)
        .unwrap();
    asked(&w, job.id).await;
    w.ops.cancel(job.id).unwrap();
    assert_eq!(
        settled(&w.ops, job.id).await.state,
        TransferState::Cancelled
    );
    wrote_nothing(&w.sb);
    assert!(text(&w.sa, "photos/one.jpg").is_some());
}

#[tokio::test]
async fn what_need_not_be_asked_is_not() {
    let w = world();
    put(&w.sb, "there.bin", &"3".repeat(500));
    // Up to the limit.
    w.ops.ask_above(Some(110));
    done(&w.ops, copy(&w, "photos").id).await;
    w.ops.ask_above(Some(10));
    done(&w.ops, copy(&w, "note.txt").id).await;
    // On the device, or inside one server that copies by itself.
    let inside = w
        .ops
        .copy(w.a, vec!["photos".into()], w.a, "note", ClashPolicy::Ask);
    done(&w.ops, inside.unwrap().id).await;
    done(&w.ops, w.ops.duplicate(w.b, "there.bin").unwrap().id).await;
    let renamed = w.ops.move_items(
        w.b,
        vec!["there.bin".into()],
        w.b,
        "photos",
        ClashPolicy::Ask,
    );
    done(&w.ops, renamed.unwrap().id).await;
    // No limit: never.
    w.ops.ask_above(None);
    put(&w.sa, "big.bin", &"4".repeat(5_000));
    done(&w.ops, copy(&w, "big.bin").id).await;
}

#[tokio::test]
async fn from_server_to_server_counts_both_ways() {
    let w = world();
    w.stores.on_the_network(w.a);
    w.ops.ask_above(Some(200));
    let job = copy(&w, "photos");
    assert_eq!(asked(&w, job.id).await.bytes, 220);
    w.ops.cancel(job.id).unwrap();
}

#[tokio::test]
async fn an_import_asks_as_well() {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("film.mov");
    std::fs::write(&file, vec![7_u8; 300]).unwrap();
    w.ops.ask_above(Some(100));
    let job = w
        .ops
        .import(
            vec![file.to_string_lossy().into_owned()],
            w.b,
            "",
            ClashPolicy::Ask,
        )
        .unwrap();
    assert_eq!(asked(&w, job.id).await.bytes, 300);
    wrote_nothing(&w.sb);
    w.ops.use_mobile_data(job.id).unwrap();
    done(&w.ops, job.id).await;
}

#[tokio::test]
async fn the_question_goes_away_when_there_is_nothing_left_to_ask() {
    let w = world();
    w.ops.ask_above(Some(50));
    let job = copy(&w, "photos");
    asked(&w, job.id).await;
    // Another limit that it still passes changes nothing.
    w.ops.ask_above(Some(100));
    tokio::time::sleep(Duration::from_millis(30)).await;
    asked(&w, job.id).await;
    wrote_nothing(&w.sb);
    // Wi-Fi, or "Never ask".
    w.ops.ask_above(None);
    done(&w.ops, job.id).await;
}

#[tokio::test]
async fn told_once_a_paused_job_does_not_ask_again_and_one_never_told_does() {
    let w = world();
    w.ops.ask_above(Some(100));
    let job = copy(&w, "photos");
    asked(&w, job.id).await;
    w.ops.pause(job.id).unwrap();
    assert_eq!(settled(&w.ops, job.id).await.state, TransferState::Paused);
    w.ops.resume(job.id).unwrap();
    assert!(asked(&w, job.id).await.resumed);
    w.sb.set_latency(Duration::from_millis(80));
    w.ops.use_mobile_data(job.id).unwrap();
    w.ops.pause(job.id).unwrap();
    assert_eq!(settled(&w.ops, job.id).await.state, TransferState::Paused);
    w.sb.set_latency(Duration::ZERO);
    w.ops.resume(job.id).unwrap();
    done(&w.ops, job.id).await;
}
