//! The planner at scale, against SPEC §23.
//!
//! Ignored in a normal `cargo test`: `make core-bench` runs these in a
//! release build, one process each so that peak memory can be read per
//! measure. `FERRY_BENCH_FILES` sets the size (default 100,000).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

mod common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::{Setup, p};
use ferry_db::{ConflictRule, RunResult, SnapshotEntry, SyncMode};
use ferry_engine::RunOptions;
use ferry_engine::filter::Filter;
use ferry_engine::plan::{Limits, PairInput, SideInput, plan_pair, side_state};
use ferry_engine::trigger::Environment;
use ferry_store::{Abilities, Ability, Entry, RelPath, Timestamp};

/// SPEC §23: planning a 100,000-file sync with no changes.
const TARGET: Duration = Duration::from_secs(30);
const T: i64 = 1_800_000_000_000;

fn files() -> usize {
    std::env::var("FERRY_BENCH_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000)
}

/// A tree shaped like a photo library: 100 files to a folder, folders
/// two deep, names of an ordinary length.
fn path_of(i: usize) -> String {
    format!(
        "Library/{:03}/album-{:02}/IMG_{:07}-original.jpg",
        i / 10_000,
        (i / 100) % 100,
        i
    )
}

/// What the process holds now, in megabytes, as `ps` reports it. Not a
/// peak: `scripts/engine/bench.sh` reads that from the system.
fn resident() -> String {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    match out {
        Ok(out) => match String::from_utf8_lossy(&out.stdout).trim().parse::<u64>() {
            Ok(kb) => format!("{} MB resident", kb / 1024),
            Err(_) => "memory not read".to_owned(),
        },
        Err(_) => "memory not read".to_owned(),
    }
}

fn secs(d: Duration) -> String {
    format!("{:.3} s", d.as_secs_f64())
}

fn verdict(what: &str, took: Duration) {
    let ok = took < TARGET;
    println!(
        "bench: {what}: {} (target: under {} s) {}",
        secs(took),
        TARGET.as_secs(),
        if ok { "ok" } else { "OVER" }
    );
    assert!(ok, "{what} took {took:?}, over the target in SPEC §23");
}

/// The planner alone: two listings and a snapshot in, a plan out. What a
/// device-to-device pair gives it: sizes and times, no hashes.
#[test]
#[ignore = "a benchmark: make core-bench"]
fn planner_alone_no_changes() {
    let n = files();
    let built = Instant::now();
    let mut hub: Vec<Entry> = Vec::with_capacity(n);
    let mut target: Vec<Entry> = Vec::with_capacity(n);
    let mut snapshot: Vec<SnapshotEntry> = Vec::with_capacity(n);
    for i in 0..n {
        let path = RelPath::new(path_of(i)).unwrap();
        let size = 1_000_000 + i as u64;
        let h = Entry::file(path.clone(), size)
            .with_modified(Some(Timestamp::from_millis(T + i as i64 * 1000)));
        // The other device stamped its copy when it arrived.
        let t = Entry::file(path.clone(), size).with_modified(Some(Timestamp::from_millis(
            T + 86_400_000 + i as i64 * 1000,
        )));
        snapshot.push(SnapshotEntry::file(
            path.as_str(),
            side_state(&h),
            side_state(&t),
            T,
        ));
        hub.push(h);
        target.push(t);
    }
    println!(
        "bench: built {n} files a side and {n} snapshot rows in {}; {}",
        secs(built.elapsed()),
        resident()
    );
    let filter = Filter::default();
    let compared = HashMap::new();
    let input = PairInput {
        mode: SyncMode::TwoWay,
        rule: ConflictRule::KeepBoth,
        first_run: false,
        needs_preview: false,
        hub: SideInput {
            entries: &hub,
            abilities: Abilities::all()
                .without(Ability::ContentHash)
                .without(Ability::VersionTags),
            label: "Hub",
            free: None,
            identity_ok: true,
        },
        target: SideInput {
            entries: &target,
            abilities: Abilities::all()
                .without(Ability::ContentHash)
                .without(Ability::VersionTags),
            label: "Phone",
            free: None,
            identity_ok: true,
        },
        snapshot: &snapshot,
        filter: &filter,
        exclusions: &[],
        limits: Limits::default(),
        guard_percent: 25,
        compared: &compared,
        now: T,
        utc_offset_minutes: 0,
    };
    let mut best = Duration::MAX;
    for round in 0..5 {
        let started = Instant::now();
        let plan = plan_pair(&input);
        let took = started.elapsed();
        assert_eq!(plan.summary.changes, 0, "an unchanged tree plans nothing");
        assert!(plan.wants_compare.is_empty());
        println!(
            "bench: plan_pair, {n} unchanged files, round {round}: {}; {}",
            secs(took),
            resident()
        );
        best = best.min(took);
    }
    verdict(
        &format!("planner alone, {n} unchanged files (best of 5)"),
        best,
    );
}

/// The whole of "planning": both stores listed, the snapshot read from
/// the database, the plan made. Then a whole run that finds nothing to do.
/// The stores are in memory, so no network or disk is in these numbers.
#[test]
#[ignore = "a benchmark: make core-bench"]
fn engine_plans_and_runs_no_changes() {
    let n = files();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let w = Setup::new(SyncMode::TwoWay).build();
        let built = Instant::now();
        for i in 0..n {
            let path = p(&path_of(i));
            let content = format!("{i:012}").into_bytes();
            w.hub.put(&path, content.clone()).unwrap();
            w.target().put(&path, content).unwrap();
        }
        println!(
            "bench: built {n} files a side in two in-memory stores in {}; {}",
            secs(built.elapsed()),
            resident()
        );

        let started = Instant::now();
        let report = w.first_run().await;
        println!(
            "bench: first run, {n} files already on both sides (matched, recorded, nothing copied): {}; {}",
            secs(started.elapsed()),
            resident()
        );
        assert_eq!(report.pairs[0].summary.copy_to_target, 0);
        assert_eq!(report.pairs[0].summary.copy_to_hub, 0);

        let mut best = Duration::MAX;
        let rounds = std::env::var("FERRY_BENCH_ROUNDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        for round in 0..rounds {
            let started = Instant::now();
            let preview = w.engine.preview(w.sync, &Environment::default()).await.unwrap();
            let took = started.elapsed();
            let plan = preview[0].plan.as_ref().unwrap();
            assert_eq!(plan.summary.changes, 0, "{:?}", plan.summary);
            println!(
                "bench: scan both sides + read snapshot + plan, {n} unchanged files, round {round}: {}; {}",
                secs(took),
                resident()
            );
            best = best.min(took);
        }
        verdict(
            &format!("planning a {n}-file sync with no changes (best of {rounds})"),
            best,
        );

        let started = Instant::now();
        let report = w.engine.run(w.sync, RunOptions::manual()).await.unwrap();
        let took = started.elapsed();
        assert_eq!(report.run.result, Some(RunResult::Done), "{report:?}");
        assert_eq!(report.pairs[0].summary.changes, 0);
        verdict(&format!("a whole run of {n} unchanged files"), took);
    });
}
