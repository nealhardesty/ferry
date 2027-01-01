//! One process at a time has the data folder open (SPEC §28.2), shown with
//! real processes: many commands at once, and one that is killed.

// A test may unwrap: a panic is how it fails.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::process::Child;

use common::{Bench, until};
use serde_json::Value;

/// Two folders and a sync `Pair` between them, with enough small files
/// that a run takes a while.
fn with_a_long_sync(files: usize) -> Bench {
    let bench = Bench::new();
    for index in 0..files {
        bench.write(&format!("one/{}/{index}.bin", index % 20), &[7_u8; 2000]);
    }
    bench
        .run(&["location", "add", "One", &bench.text("one")])
        .ok();
    bench
        .run(&["location", "add", "Two", &bench.text("two"), "--create"])
        .ok();
    bench
        .run(&[
            "sync", "add", "Pair", "--on", "manual", "--hub", "One", "--to", "Two",
        ])
        .ok();
    bench
}

fn history(bench: &Bench) -> Vec<Value> {
    bench
        .run(&["sync", "history", "Pair", "--json"])
        .ok()
        .json()
        .as_array()
        .unwrap()
        .clone()
}

/// Starts a run of `Pair` and waits until it copies.
fn begin_a_run(bench: &Bench) -> Child {
    let mut run = bench.spawn(&["sync", "run", "Pair", "--json"]);
    until("the run has begun", || {
        std::fs::read_dir(bench.path("two")).is_ok_and(|found| found.count() > 0)
    });
    assert!(run.try_wait().unwrap().is_none(), "too short to overlap");
    run
}

/// What was wrong before there was a lock: the second process took the
/// first one's run for one left behind by a process that is gone, ended it
/// as interrupted, and worked on the same files at the same moment.
#[test]
fn two_sync_runs_at_once_take_turns() {
    let bench = with_a_long_sync(500);
    let first = begin_a_run(&bench);
    let second = bench
        .run(&["sync", "run", "Pair", "--json", "--wait", "120"])
        .ok()
        .json();
    let first = Bench::finish(first.wait_with_output().unwrap()).ok().json();
    assert_eq!(first["run"]["result"], "done");
    assert_eq!(second["run"]["result"], "done");

    let runs = history(&bench);
    assert_eq!(runs.len(), 2, "{runs:#?}");
    // Newest first.
    assert!(
        runs[0]["started_ms"].as_i64() >= runs[1]["ended_ms"].as_i64(),
        "the two runs overlapped: {runs:#?}"
    );
    assert!(runs.iter().all(|run| run["error_code"].is_null()));
}

#[test]
fn a_command_that_will_not_wait_says_who_has_the_folder() {
    let bench = with_a_long_sync(300);
    let run = begin_a_run(&bench);
    let busy = bench.run(&["location", "list", "--wait", "0"]).fails(12);
    assert!(busy.out.is_empty());
    assert!(
        busy.err
            .contains(&format!("'ferry sync run' (process {})", run.id())),
        "{}",
        busy.err
    );
    let busy = bench
        .run(&["location", "list", "--wait", "0", "--json"])
        .fails(12)
        .error();
    assert_eq!(
        (&busy["code"], &busy["retryable"]),
        (&"cli.busy".into(), &true.into())
    );
    // What needs no data folder waits for nobody.
    bench.run(&["errors"]).ok();
    bench.run(&["help"]).ok();
    Bench::finish(run.wait_with_output().unwrap()).ok();
}

#[test]
fn many_commands_at_once_are_all_carried_out() {
    let bench = Bench::new();
    let all: Vec<Child> = (0..24)
        .map(|index| {
            bench.spawn(&[
                "location",
                "add",
                &format!("L{index}"),
                &bench.text(&format!("l{index}")),
                "--create",
                "--wait",
                "120",
            ])
        })
        .collect();
    for child in all {
        Bench::finish(child.wait_with_output().unwrap()).ok();
    }
    let found = bench.run(&["location", "list", "--json"]).ok().json();
    let mut names: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|location| location["name"].as_str().unwrap())
        .filter(|name| name.starts_with('L'))
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 24, "{names:?}");
}

/// P4, and the lock: the system lets go of it for a process that is killed.
#[test]
fn a_killed_run_lets_go_and_the_next_one_finishes_the_work() {
    let bench = with_a_long_sync(400);
    let mut run = begin_a_run(&bench);
    run.kill().unwrap();
    run.wait().unwrap();
    bench.run(&["sync", "run", "Pair", "--wait", "0"]).ok();
    let runs = history(&bench);
    assert_eq!(runs[1]["error_code"], "interrupted", "{runs:#?}");
    for index in 0..400 {
        let name = format!("{}/{index}.bin", index % 20);
        assert_eq!(
            std::fs::read(bench.path("one").join(&name)).unwrap(),
            std::fs::read(bench.path("two").join(&name)).unwrap(),
        );
    }
}
