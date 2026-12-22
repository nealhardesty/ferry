//! What the loopback player costs and what its cache saves, measured over
//! real connections on this machine.
//!
//! ```sh
//! cargo test --manifest-path core/Cargo.toml -p ferry-serve --release --test bench -- --nocapture
//! ```
//!
//! In a debug build it runs with small sizes, as a check that it still
//! works; the numbers worth reading come from `--release`. The store is the
//! simulated one, in memory, so the throughput figures are the server's
//! own ceiling, not what a NAS or a bucket will deliver. The latency
//! figures use a store that takes 80 ms to answer each call, which is what
//! a far-away bucket or a phone on a slow network looks like.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use std::time::{Duration, Instant};

use ferry_serve::{LoopbackPlayer, PlayerConfig};
use ferry_store::RelPath;

use support::client::{Client, Target};
use support::store::{Watched, pattern};

const MIB: usize = 1024 * 1024;

fn scale(release: usize, debug: usize) -> usize {
    if cfg!(debug_assertions) {
        debug
    } else {
        release
    }
}

async fn setup(config: PlayerConfig, size: usize) -> (Watched, LoopbackPlayer, Target) {
    let store = Watched::new();
    store.sim.set_logging(false);
    let file = RelPath::new("film.mp4").unwrap();
    store.sim.put(&file, pattern(size)).unwrap();
    let player = LoopbackPlayer::new(config);
    let registration = player.register(store.shared(), &file).await.unwrap();
    let target = Target::of(&registration.url);
    (store, player, target)
}

fn without_cache() -> PlayerConfig {
    let mut config = PlayerConfig::default();
    config.cache_bytes = 0;
    config
}

/// One whole-file download; returns MiB per second.
async fn download(target: &Target, size: usize) -> f64 {
    let mut client = Client::connect(&target.authority).await.unwrap();
    let started = Instant::now();
    client.send("GET", target, &[]).await.unwrap();
    let head = client.read_head().await.unwrap();
    assert_eq!(head.status, 200);
    assert_eq!(client.skip(size).await.unwrap(), size);
    size as f64 / MIB as f64 / started.elapsed().as_secs_f64()
}

fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    sorted[(sorted.len() * percent / 100).min(sorted.len() - 1)]
}

/// `count` small ranged requests on one connection; returns the sorted
/// times. `spread` chooses where each one lands.
async fn small_requests(
    target: &Target,
    count: usize,
    spread: impl Fn(usize) -> usize,
) -> Vec<Duration> {
    let mut client = Client::connect(&target.authority).await.unwrap();
    let mut times = Vec::with_capacity(count);
    for index in 0..count {
        let start = spread(index);
        let range = format!("bytes={start}-{}", start + 4_095);
        let began = Instant::now();
        client
            .send("GET", target, &[("Range", &range)])
            .await
            .unwrap();
        let reply = client.read_reply(false).await.unwrap();
        times.push(began.elapsed());
        assert_eq!((reply.status, reply.body.len()), (206, 4_096));
    }
    times.sort();
    times
}

/// What a player asks for when it opens a film and the user seeks twice:
/// a probe, the index at the end, the head in pieces, some of it again.
fn opening(size: usize) -> Vec<(usize, usize)> {
    vec![
        (0, 2),
        (0, 65_536),
        (size - 48_000, size),
        (size - 200_000, size),
        (0, 2),
        (65_536, 131_072),
        (size - 48_000, size),
        (1_000, 30_000),
        (131_072, 200_000),
        (size / 2, size / 2 + 150_000),
        (size / 2 + 150_000, size / 2 + 240_000),
        (size / 2, size / 2 + 4_000),
        (size - 200_000, size),
        (0, 65_536),
    ]
}

async fn play_opening(target: &Target, size: usize) -> Duration {
    let mut client = Client::connect(&target.authority).await.unwrap();
    let started = Instant::now();
    for (start, end) in opening(size) {
        let range = format!("bytes={start}-{}", end - 1);
        client
            .send("GET", target, &[("Range", &range)])
            .await
            .unwrap();
        let reply = client.read_reply(false).await.unwrap();
        assert_eq!(reply.body.len(), end - start);
    }
    started.elapsed()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn measure() {
    let build = if cfg!(debug_assertions) {
        "debug (sizes reduced)"
    } else {
        "release"
    };
    println!("\nferry-serve loopback player, {build} build, simulated in-memory store\n");

    // ---- throughput --------------------------------------------------------
    let size = scale(1024, 4) * MIB;
    for (label, config) in [
        ("cache on ", PlayerConfig::default()),
        ("cache off", without_cache()),
    ] {
        let (_store, _player, target) = setup(config, size).await;
        let mut best = 0.0_f64;
        for _ in 0..3 {
            best = best.max(download(&target, size).await);
        }
        println!(
            "whole file, {:>4} MiB, one connection, {label}: {best:>7.0} MiB/s",
            size / MIB
        );
    }

    let each = scale(256, 2) * MIB;
    let (_store, _player, target) = setup(PlayerConfig::default(), each).await;
    let started = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let target = target.clone();
        tasks.push(tokio::spawn(async move { download(&target, each).await }));
    }
    for task in tasks {
        task.await.unwrap();
    }
    let total = (8 * each) as f64 / MIB as f64 / started.elapsed().as_secs_f64();
    println!(
        "whole file, {:>4} MiB, eight connections at once:    {total:>7.0} MiB/s in total",
        each / MIB
    );

    // ---- small requests ----------------------------------------------------
    let size = scale(64, 4) * MIB;
    let count = scale(5_000, 200);
    let (_store, _player, target) = setup(PlayerConfig::default(), size).await;
    let near = small_requests(&target, count, |index| (index * 4_096) % 200_000).await;
    println!(
        "\n4 KiB range, cached block:        median {:>6.0?}  99th {:>6.0?}  ({count} requests, one connection)",
        percentile(&near, 50),
        percentile(&near, 99)
    );
    let (_store, _player, target) = setup(without_cache(), size).await;
    let far = small_requests(&target, count, |index| (index * 7_919_993) % (size - 4_096)).await;
    println!(
        "4 KiB range, cache off:           median {:>6.0?}  99th {:>6.0?}",
        percentile(&far, 50),
        percentile(&far, 99)
    );

    // ---- a store that is far away -----------------------------------------
    let latency = Duration::from_millis(80);
    println!("\nwith a store that takes {latency:?} to answer each call:");
    let mut results = Vec::new();
    for (label, config) in [
        ("cache on ", PlayerConfig::default()),
        ("cache off", without_cache()),
    ] {
        let (store, _player, target) = setup(config, size).await;
        store.sim.set_latency(latency);
        let took = play_opening(&target, size).await;
        println!(
            "  opening a film and seeking twice ({} requests), {label}: {:>5.0?}, {:>2} store reads",
            opening(size).len(),
            took,
            store.opened()
        );
        results.push((took, store.opened()));

        let mut client = Client::connect(&target.authority).await.unwrap();
        let began = Instant::now();
        let range = format!("bytes={}-", size / 8 * 5 + 12_345);
        client
            .send("GET", &target, &[("Range", &range)])
            .await
            .unwrap();
        client.read_head().await.unwrap();
        client.read_some(1).await.unwrap();
        println!(
            "  first byte after a seek to a new place,          {label}: {:>5.0?}",
            began.elapsed()
        );
    }
    println!();

    // The claims the documents make, kept true by this test.
    let (cached, uncached) = (results[0], results[1]);
    assert!(
        cached.1 < uncached.1,
        "the cache saves store reads: {cached:?} against {uncached:?}"
    );
    assert!(
        cached.0 < uncached.0,
        "and time: {cached:?} against {uncached:?}"
    );
}
