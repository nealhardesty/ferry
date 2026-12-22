//! A measurement, not a micro-benchmark: what a sync of 100,000 files
//! costs in the database (SPEC §23).
//!
//! It runs with the ordinary tests, on a real file, through the public
//! API, and prints its timings:
//!
//! ```sh
//! cargo test --manifest-path core/Cargo.toml -p ferry-db --release --test bench -- --nocapture
//! ```
//!
//! `FERRY_DB_BENCH_ROWS` changes the size. The bounds it asserts are loose
//! on purpose (a debug build on a slow disk must pass); they exist to catch
//! a change that makes something quadratic, not to hold a number.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ferry_db::{
    Db, ItemAction, ItemOutcome, LocationSpec, NewRunItem, PairId, RunResult, RunTrigger, Side,
    SideState, SnapshotChange, SnapshotEntry, SyncMode, SyncSpec,
};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("ferry-db-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A realistic path: a few levels deep, names of ordinary length. 100
/// files to a folder, 100 folders to a year.
fn path(i: usize) -> String {
    format!(
        "Documents/{:04}/project-{:03}/scan-{:06}-final-version.pdf",
        2000 + i / 10_000,
        (i / 100) % 100,
        i
    )
}

fn row(i: usize, generation: u64) -> SnapshotEntry {
    let size = 10_000 + i as u64 + generation;
    let modified = 1_700_000_000_000 + i as i64 * 1000 + generation as i64;
    SnapshotEntry::file(
        path(i),
        SideState::file(size, modified).with_store_id(format!("ino:{i}")),
        SideState::file(size, modified + 7).with_version(format!("\"etag-{i:08x}-{generation}\"")),
        1_800_000_000_000,
    )
}

fn timed<T>(label: &str, rows: usize, f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let out = f();
    let took = start.elapsed();
    let per = if rows > 0 {
        format!("{:>8.2} µs/row", took.as_secs_f64() * 1e6 / rows as f64)
    } else {
        String::new()
    };
    println!("  {label:<58} {:>9.1} ms {per}", took.as_secs_f64() * 1e3);
    (out, took)
}

fn new_pair(db: &Db, name: &str) -> (ferry_db::SyncId, PairId) {
    let hub = db
        .create_location(
            &LocationSpec::device(format!("{name} hub"), format!("/{name}/hub")),
            0,
        )
        .unwrap();
    let target = db
        .create_location(
            &LocationSpec::device(format!("{name} target"), format!("/{name}/t")),
            0,
        )
        .unwrap();
    let (sync, pairs) = db
        .create_sync(
            &SyncSpec::new(name, hub.id, SyncMode::TwoWay),
            &[target.id],
            0,
        )
        .unwrap();
    (sync.id, pairs[0].id)
}

#[test]
fn a_hundred_thousand_file_snapshot() {
    let n: usize = std::env::var("FERRY_DB_BENCH_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    let scratch = Scratch::new();
    let db = Db::open(scratch.0.join("ferry.db")).unwrap();
    let (sync, pair) = new_pair(&db, "big");
    // A second pair of the same size, so that nothing measured below is
    // flattered by the table holding only the rows asked for.
    let (_, neighbour) = new_pair(&db, "neighbour");

    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "\nferry-db with {n} files per pair, {profile} build, SQLite {}:",
        db.stats().unwrap().sqlite_version
    );

    // --- A first run: every file is matched and recorded, in one transaction.
    let first: Vec<_> = (0..n).map(|i| SnapshotChange::Put(row(i, 0))).collect();
    let (_, insert) = timed("record a first run's matches (one transaction)", n, || {
        db.apply_snapshot_changes(pair, &first).unwrap();
    });
    db.apply_snapshot_changes(neighbour, &first).unwrap();
    db.establish_snapshot(pair, Some("hub-marker"), Some("target-marker"), 1)
        .unwrap();

    // --- What every later run starts with.
    let (snapshot, load) = timed("load the pair's whole snapshot", n, || {
        db.load_snapshot(pair).unwrap()
    });
    assert_eq!(snapshot.len(), n);
    assert!(
        snapshot.windows(2).all(|w| w[0].path < w[1].path),
        "in path order"
    );
    assert_eq!(snapshot[n / 2], {
        let mut sorted: Vec<_> = (0..n).map(|i| row(i, 0)).collect();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        sorted.swap_remove(n / 2)
    });
    drop(snapshot);

    let (count, _) = timed("visit every row without collecting", n, || {
        let mut count = 0usize;
        db.for_each_snapshot_entry(pair, |_| {
            count += 1;
            Ok(())
        })
        .unwrap();
        count
    });
    assert_eq!(count, n);

    let lookups = 10_000.min(n);
    let (_, lookup) = timed("look up single paths", lookups, || {
        for i in 0..lookups {
            let i = i * (n / lookups);
            assert!(db.snapshot_entry(pair, &path(i)).unwrap().is_some());
        }
    });

    let (children, _) = timed("list one folder's 100 files (Browse marks)", 100, || {
        db.snapshot_children(pair, "Documents/2000/project-042")
            .unwrap()
    });
    assert_eq!(children.len(), 100.min(n));
    let (subtree, _) = timed("read one year's subtree", 10_000, || {
        db.snapshot_subtree(pair, "Documents/2000").unwrap()
    });
    assert_eq!(subtree.len(), 10_000.min(n));
    let (summary, _) = timed("count files and bytes", n, || {
        db.snapshot_summary(pair).unwrap()
    });
    assert_eq!(summary.files, n as u64);

    // --- A run that changes every file: the journal's worst case. Each
    // completed action is its own transaction, as the engine will do it.
    let run = db.start_run(sync, RunTrigger::Manual, 10).unwrap();
    let plan: Vec<_> = (0..n)
        .map(|i| NewRunItem::copy(pair, path(i), Side::Target, 10_000 + i as u64))
        .collect();
    let (items, plan_time) = timed("journal a plan of one action per file", n, || {
        db.plan_items(run.id, &plan).unwrap()
    });
    assert_eq!(items.len(), n);
    drop(plan);

    let (_, complete) = timed("complete every item (one transaction each)", n, || {
        for (i, item) in items.iter().enumerate() {
            db.complete_item(
                *item,
                &ItemOutcome::put(row(i, 1)).with_bytes(10_000 + i as u64),
                20,
            )
            .unwrap();
        }
    });
    let (finished, finish) = timed("finish the run (counts from the journal)", n, || {
        db.finish_run(run.id, RunResult::Done, None, None, 30)
            .unwrap()
    });
    assert_eq!(finished.counts.files_to_target, n as u64);
    assert_eq!(
        db.snapshot_entry(pair, &path(n - 1)).unwrap().unwrap(),
        row(n - 1, 1)
    );
    assert_eq!(
        db.snapshot_entry(neighbour, &path(n - 1)).unwrap().unwrap(),
        row(n - 1, 0),
        "the other pair is untouched"
    );

    // --- The same, from four tasks at once (SPEC §5.5: four at a time).
    let run = db.start_run(sync, RunTrigger::Manual, 40).unwrap();
    let quarter = (n / 4).min(5_000);
    let plan: Vec<_> = (0..quarter * 4)
        .map(|i| NewRunItem::new(pair, path(i), ItemAction::Record, None))
        .collect();
    let items = db.plan_items(run.id, &plan).unwrap();
    let (_, parallel) = timed(
        "complete items from four threads at once",
        quarter * 4,
        || {
            std::thread::scope(|scope| {
                for (t, chunk) in items.chunks(quarter).enumerate() {
                    let db = db.clone();
                    scope.spawn(move || {
                        for (k, item) in chunk.iter().enumerate() {
                            db.begin_item(*item, None, 41).unwrap();
                            db.complete_item(*item, &ItemOutcome::put(row(t * quarter + k, 2)), 42)
                                .unwrap();
                        }
                    });
                }
            });
        },
    );
    db.finish_run(run.id, RunResult::Done, None, None, 50)
        .unwrap();

    // --- Changing every row at once.
    let second: Vec<_> = (0..n).map(|i| SnapshotChange::Put(row(i, 3))).collect();
    let (_, update) = timed("rewrite every row (one transaction)", n, || {
        db.apply_snapshot_changes(pair, &second).unwrap();
    });
    drop(second);

    let (_, rename) = timed("rename a folder of 10,000 files", 10_000, || {
        db.apply_snapshot_changes(
            pair,
            &[SnapshotChange::Move {
                from: "Documents/2000".into(),
                to: "Documents/Archive 2000".into(),
            }],
        )
        .unwrap();
    });
    assert_eq!(db.snapshot_count(pair).unwrap(), n as u64);

    let stats = db.stats().unwrap();
    println!(
        "  database: {:.1} MB in the file, {:.1} MB in the log, {} snapshot rows, {} run items",
        stats.file_bytes as f64 / 1e6,
        stats.wal_bytes as f64 / 1e6,
        stats.rows("snapshot_entry"),
        stats.rows("run_item")
    );
    let (report, check) = timed("full integrity check", 0, || db.integrity_check().unwrap());
    assert!(report.is_ok(), "{:?}", report.problems);

    // --- Throwing it away.
    let (_, reset) = timed("reset the sync (discard the snapshot)", n, || {
        db.reset_sync(sync, 60).unwrap()
    });
    assert_eq!(db.snapshot_count(pair).unwrap(), 0);
    assert!(db.pair(pair).unwrap().is_first_run());
    let (_, delete) = timed("delete the sync and its journal", n, || {
        db.delete_sync(sync).unwrap()
    });
    assert_eq!(
        db.snapshot_count(neighbour).unwrap(),
        n as u64,
        "the neighbour is whole"
    );
    timed("checkpoint the log into the file", 0, || {
        db.checkpoint().unwrap()
    });
    println!();

    // Loose bounds, scaled to the size asked for: see the top of the file.
    let scale = (n as f64 / 100_000.0).max(0.05);
    let limit = |secs: f64| Duration::from_secs_f64(secs * scale);
    assert!(insert < limit(20.0), "insert {insert:?}");
    assert!(load < limit(10.0), "load {load:?}");
    assert!(lookup < limit(10.0), "lookups {lookup:?}");
    assert!(plan_time < limit(20.0), "plan {plan_time:?}");
    assert!(complete < limit(120.0), "complete {complete:?}");
    assert!(finish < limit(10.0), "finish {finish:?}");
    assert!(parallel < limit(60.0), "parallel {parallel:?}");
    assert!(update < limit(20.0), "update {update:?}");
    assert!(rename < limit(10.0), "rename {rename:?}");
    assert!(check < limit(60.0), "integrity check {check:?}");
    assert!(reset < limit(20.0), "reset {reset:?}");
    assert!(delete < limit(30.0), "delete {delete:?}");
}
