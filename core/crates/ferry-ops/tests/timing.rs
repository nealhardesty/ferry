//! Timing against SPEC §23: a 10,000-entry folder.
//!
//! The budget is "first rows of a 10,000-entry folder on a local network:
//! under 1 second; the rest streams in". The network is not here, so what
//! is measured is everything this crate adds on top of it: collecting,
//! caching, sorting and paging 10,000 entries. The numbers are printed
//! (`cargo test -p ferry-ops --test timing -- --nocapture`), and the test
//! fails if this crate alone uses the whole budget.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use ferry_db::{Db, LocationSpec, SortKey};
use ferry_ops::{Config, ListMode, ListRequest, Ops, SearchRequest, SortSpec, StoreMap};
use ferry_store::backend::device::DeviceStore;
use ferry_store::{Store, Timestamp};

const ENTRIES: usize = 10_000;
/// SPEC §23.
const BUDGET: Duration = Duration::from_secs(1);

fn name(n: usize) -> String {
    // Mixed case, accents and numbers, so that sorting does real work.
    let stem = ["Photo", "résumé", "IMG_", "notes ", "Über", "data-"][n % 6];
    format!(
        "{stem}{}.{}",
        (n * 7919) % ENTRIES,
        ["jpg", "pdf", "txt", "MD"][n % 4]
    )
}

async fn timed<T>(what: &str, work: impl std::future::Future<Output = T>) -> (T, Duration) {
    let started = Instant::now();
    let out = work.await;
    let took = started.elapsed();
    println!("{what:<58} {:>9.1} ms", took.as_secs_f64() * 1000.0);
    (out, took)
}

#[tokio::test]
async fn listing_and_sorting_ten_thousand_entries() {
    let build = if cfg!(debug_assertions) {
        "debug (unoptimised)"
    } else {
        "release"
    };
    println!("\n10,000-entry folder, {build} build, simulated store (no network):");
    let w = World::new();
    w.sa.set_logging(false);
    for n in 0..ENTRIES {
        w.sa.put_at(
            &p(&format!("big/{}", name(n))),
            vec![0u8; n % 50],
            Timestamp::from_millis(n as i64 * 1000),
        )
        .unwrap();
    }
    for n in 0..200 {
        w.sa.mkdir(&p(&format!("big/folder {n}"))).unwrap();
    }

    // Cold: ask the store, write the cache, sort, return the first page.
    let request = ListRequest::new(w.a, "big").page(0, 100);
    let (first, cold) = timed(
        "cold: list, cache, sort, first page of 100",
        w.ops.list(request.clone()),
    )
    .await;
    let first = first.unwrap();
    assert_eq!(first.total as usize, ENTRIES + 200);
    assert_eq!(first.items.len(), 100);
    assert!(first.items[0].is_folder());

    // Warm: the next page, the same order.
    let (_, page) = timed(
        "warm: next page of 100",
        w.ops.list(request.clone().page(100, 100)),
    )
    .await;
    // Another order: sort again from the held listing.
    let mut slowest_sort = Duration::ZERO;
    for (key, label) in [
        (SortKey::Size, "warm: re-sort by size"),
        (SortKey::Date, "warm: re-sort by date"),
        (SortKey::Kind, "warm: re-sort by kind"),
        (SortKey::Name, "warm: re-sort by name, descending"),
    ] {
        let spec = SortSpec {
            key,
            descending: key == SortKey::Name,
            folders_first: true,
        };
        let (listing, took) = timed(label, w.ops.list(request.clone().sorted(spec))).await;
        assert_eq!(listing.unwrap().items.len(), 100);
        slowest_sort = slowest_sort.max(took);
    }

    // After a restart: read the cache from the database, sort, first page.
    let relaunched = w.relaunch();
    let (listing, restart) = timed(
        "after restart: from the database cache, first page",
        relaunched.list(request.clone().mode(ListMode::CacheOnly)),
    )
    .await;
    assert_eq!(listing.unwrap().total as usize, ENTRIES + 200);

    // Streaming: time to the first rows, which is what the budget is about.
    let fresh = w.relaunch();
    let started = Instant::now();
    let mut stream = fresh.open_listing(w.a, "big").await.unwrap();
    let first_rows = stream.next_batch().await.unwrap().unwrap();
    let to_first = started.elapsed();
    println!(
        "{:<58} {:>9.1} ms  ({} rows)",
        "streamed: time to the first rows",
        to_first.as_secs_f64() * 1000.0,
        first_rows.len()
    );
    let mut rows = first_rows.len();
    while let Some(batch) = stream.next_batch().await.unwrap() {
        rows += batch.len();
    }
    println!(
        "{:<58} {:>9.1} ms  ({rows} rows)",
        "streamed: time to the last row",
        started.elapsed().as_secs_f64() * 1000.0
    );

    // Search over the same folder, from the cache and the walk.
    let started = Instant::now();
    let mut search = w.ops.search(SearchRequest::new(w.a, "", "resume 77"));
    let mut hits = 0;
    while let Some(batch) = search.next_batch().await {
        hits += batch.hits.len();
        if batch.done {
            break;
        }
    }
    println!(
        "{:<58} {:>9.1} ms  ({hits} hits)",
        "search by name over all of it",
        started.elapsed().as_secs_f64() * 1000.0
    );

    for (what, took) in [
        ("cold list", cold),
        ("next page", page),
        ("re-sort", slowest_sort),
        ("restart", restart),
        ("first rows", to_first),
    ] {
        assert!(
            took < BUDGET,
            "{what} took {took:?}, the whole of the SPEC §23 budget"
        );
    }
}

#[tokio::test]
async fn listing_ten_thousand_real_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("big")).unwrap();
    for n in 0..ENTRIES {
        std::fs::write(root.join("big").join(name(n)), b"x").unwrap();
    }
    let on_disk = std::fs::read_dir(root.join("big")).unwrap().count();
    let db = Db::open_in_memory().unwrap();
    let location = db
        .create_location(&LocationSpec::device("Device", "root"), 1)
        .unwrap()
        .id;
    let stores = Arc::new(StoreMap::new());
    stores.insert_local(
        location,
        Arc::new(DeviceStore::new(&root)) as Arc<dyn Store>,
        root.clone(),
    );
    let ops = Ops::new(db, stores, Config::new(dir.path().join("app")));

    let build = if cfg!(debug_assertions) {
        "debug (unoptimised)"
    } else {
        "release"
    };
    println!("\n{on_disk} real files in one folder, {build} build, this machine's disk:");
    let request = ListRequest::new(location, "big").page(0, 100);
    let (listing, cold) = timed(
        "cold: readdir + stat each, cache, sort, first page",
        ops.list(request.clone()),
    )
    .await;
    assert_eq!(listing.unwrap().total as usize, on_disk);
    let (_, warm) = timed("warm: first page again", ops.list(request)).await;
    let started = Instant::now();
    let mut stream = ops.open_listing(location, "big").await.unwrap();
    let rows = stream.next_batch().await.unwrap().unwrap().len();
    let to_first = started.elapsed();
    println!(
        "{:<58} {:>9.1} ms  ({rows} rows)",
        "streamed: time to the first rows",
        to_first.as_secs_f64() * 1000.0
    );
    assert!(to_first < BUDGET, "first rows took {to_first:?}");
    assert!(warm < BUDGET);
    // The cold whole-folder time on a real disk is reported, not asserted
    // in a debug build: it is dominated by 10,000 `stat` calls.
    if !cfg!(debug_assertions) {
        assert!(cold < BUDGET, "cold list took {cold:?}");
    }
}
