#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use bytes::Bytes;
use futures_util::future::join_all;
use futures_util::{StreamExt, TryStreamExt, stream};
use tokio::time::Instant;

use super::*;
use crate::backend::sim::{Fault, Op, OpSet, SimStore, When, injected};
use crate::body::{Body, ByteRange, bytes_stream, collect_bytes};
use crate::testing::conformance;
use crate::{
    Abilities, Ability, Error, ErrorKind, NameViolation, Reason, RelPath, StoreExt, WriteOptions,
};

fn p(s: &str) -> RelPath {
    RelPath::new(s).unwrap()
}

fn erased(sim: &SimStore) -> Arc<dyn Store> {
    Arc::new(sim.clone())
}

const SECOND: Duration = Duration::from_secs(1);

// ---------------------------------------------------------------------------
// Layer 1: names.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn names_refuses_to_create_what_the_store_cannot_hold() {
    let sim = SimStore::with_abilities(Abilities::all().with_names(NameRules::portable()));
    sim.put(&p("ok.txt"), "x").unwrap();
    let store = Names::new(erased(&sim), None);

    let cases = [
        ("a:b.txt", NameViolation::ForbiddenCharacter),
        ("dir/what?.txt", NameViolation::ForbiddenCharacter),
        ("trailing./inside.txt", NameViolation::TrailingDot),
        ("space ", NameViolation::TrailingSpace),
        ("NUL.txt", NameViolation::ReservedName),
        ("tab\there", NameViolation::ControlCharacter),
    ];
    for (bad, violation) in cases {
        let bad = p(bad);
        let errors = [
            store.write_bytes(&bad, "x".into()).await.unwrap_err(),
            store.create_dir(&bad).await.unwrap_err(),
            store.rename(&p("ok.txt"), &bad).await.unwrap_err(),
            store.copy(&p("ok.txt"), &bad).await.unwrap_err(),
        ];
        for error in errors {
            assert_eq!(error.kind(), ErrorKind::Unsupported, "{bad:?}");
            assert_eq!(error.reason(), Some(Reason::Name(violation)), "{bad:?}");
            assert_eq!(error.path(), Some(&bad));
            assert!(!error.is_retryable());
        }
    }
    assert_eq!(sim.calls(), 0, "a refused name never reaches the store");
    assert_eq!(
        sim.files().len(),
        1,
        "and nothing was renamed to make it fit"
    );
}

#[tokio::test]
async fn names_never_refuses_to_look_at_or_remove_what_is_already_there() {
    let sim = SimStore::with_abilities(Abilities::all().with_names(NameRules::portable()));
    // Another device, with looser rules, put these here.
    sim.put(&p("odd:dir/what?.txt"), "found").unwrap();
    let store = Names::new(erased(&sim), None);

    assert_eq!(
        store.list_all(&p("odd:dir")).await.unwrap()[0].name(),
        "what?.txt"
    );
    assert_eq!(store.walk_all(&RelPath::root()).await.unwrap().len(), 2);
    assert_eq!(
        store.stat(&p("odd:dir/what?.txt")).await.unwrap().size,
        Some(5)
    );
    assert_eq!(
        store.read_all(&p("odd:dir/what?.txt")).await.unwrap(),
        "found"
    );
    store
        .set_modified(&p("odd:dir/what?.txt"), crate::Timestamp::from_secs(1))
        .await
        .unwrap();
    // Renaming it *away* to a good name is allowed; so is deleting it.
    store
        .rename(&p("odd:dir/what?.txt"), &p("good/what.txt"))
        .await
        .unwrap();
    store.delete(&p("odd:dir")).await.unwrap();
    assert_eq!(sim.files().keys().collect::<Vec<_>>(), ["good/what.txt"]);
}

#[tokio::test]
async fn names_takes_its_rules_from_the_store_or_from_an_override() {
    let sim = SimStore::new();
    let loose = Names::new(erased(&sim), None);
    loose.write_bytes(&p("a:b"), "x".into()).await.unwrap();
    assert_eq!(loose.abilities().names, NameRules::unrestricted());

    let strict = Names::new(erased(&sim), Some(NameRules::portable()));
    assert_eq!(strict.abilities().names, NameRules::portable());
    assert!(strict.write_bytes(&p("c:d"), "x".into()).await.is_err());

    // The rules follow the store when it learns better.
    sim.set_abilities(Abilities::all().with_names(NameRules::posix()));
    let long = p(&"n".repeat(256));
    let error = loose.write_bytes(&long, "x".into()).await.unwrap_err();
    assert_eq!(
        error.reason(),
        Some(Reason::Name(NameViolation::NameTooLong))
    );

    let limited = Names::new(
        erased(&sim),
        Some(NameRules::unrestricted().with_max_path_bytes(8)),
    );
    let error = limited.create_dir(&p("abc/def/ghi")).await.unwrap_err();
    assert_eq!(
        error.reason(),
        Some(Reason::Name(NameViolation::PathTooLong))
    );
}

#[tokio::test]
async fn names_lets_the_probe_through_and_keeps_its_own_rules_in_the_answer() {
    let sim = SimStore::new();
    let store = Names::new(erased(&sim), Some(NameRules::portable()));
    let report = store.probe().await.unwrap();
    // The probe wrote its odd names (it would have been refused otherwise
    // and found nothing out), and the override still stands.
    assert!(sim.log().iter().any(|record| record.path.name() == "q?m"));
    assert!(report.abilities.names.forbid_reserved_characters);
    assert!(sim.tree().is_empty());
}

// ---------------------------------------------------------------------------
// Layer 2: the concurrency limit.
// ---------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn limit_caps_calls_in_flight() {
    for permits in [1, 2, 4] {
        let sim = SimStore::new();
        sim.put(&p("f"), "x").unwrap();
        sim.set_latency(Duration::from_millis(100));
        let limit = ConcurrencyLimit::new(permits);
        let store = Limit::new(erased(&sim), limit.clone());
        let path = p("f");
        let started = Instant::now();
        let results = join_all((0..12).map(|_| store.stat(&path))).await;
        assert!(results.iter().all(Result::is_ok));
        assert_eq!(sim.max_in_flight(), permits);
        // Twelve calls of 100 ms each, `permits` at a time.
        assert_eq!(
            started.elapsed(),
            Duration::from_millis(100) * (12 / permits as u32)
        );
        assert_eq!(limit.available(), permits);
        assert_eq!(limit.permits(), permits);
    }
    assert_eq!(
        ConcurrencyLimit::new(0).permits(),
        1,
        "a limit of nothing would deadlock"
    );
}

#[tokio::test(start_paused = true)]
async fn limit_is_shared_by_every_location_on_a_connection() {
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    sim.set_latency(Duration::from_millis(50));
    let config = LayerConfig::drive();
    let (one, two) = (
        stack(erased(&sim), &config),
        stack(erased(&sim), &config.clone()),
    );
    let path = p("f");
    let calls = (0..10).map(|i| {
        if i % 2 == 0 {
            one.stat(&path)
        } else {
            two.stat(&path)
        }
    });
    join_all(calls).await;
    assert_eq!(sim.max_in_flight(), LayerConfig::DRIVE_CONCURRENCY);

    // A separate connection has slots of its own.
    let other = stack(erased(&sim), &LayerConfig::drive());
    let calls = (0..10).map(|i| {
        if i % 2 == 0 {
            one.stat(&path)
        } else {
            other.stat(&path)
        }
    });
    join_all(calls).await;
    assert_eq!(sim.max_in_flight(), 2 * LayerConfig::DRIVE_CONCURRENCY);
}

#[tokio::test(start_paused = true)]
async fn limit_counts_an_open_stream_as_a_request() {
    let sim = SimStore::new();
    sim.put(&p("d/f"), "content").unwrap();
    let limit = ConcurrencyLimit::new(2);
    let store = Limit::new(erased(&sim), limit.clone());

    let reading = store.read(&p("d/f"), None).await.unwrap();
    let listing = store.list(&p("d")).await.unwrap();
    assert_eq!(limit.available(), 0);
    // A third request waits for a slot (for less than `STALL`: see
    // `limit_gives_way_when_nothing_moves`).
    let waiting = tokio::time::timeout(SECOND, store.stat(&p("d/f"))).await;
    assert!(waiting.is_err(), "no slot, so no answer");
    assert_eq!(limit.available(), 0, "the abandoned wait took nothing");

    drop(listing);
    assert_eq!(limit.available(), 1);
    store.stat(&p("d/f")).await.unwrap();
    assert_eq!(collect_bytes(reading).await.unwrap(), "content");
    assert_eq!(
        limit.available(),
        2,
        "a finished stream gives its slot back"
    );
    // An error opening a stream does not leak a slot either.
    assert!(store.read(&p("missing"), None).await.is_err());
    assert!(store.list(&p("missing")).await.is_err());
    assert_eq!(limit.available(), 2);
}

#[tokio::test(start_paused = true)]
async fn limit_gives_way_when_nothing_moves() {
    // The fault this is for: a caller holds a stream open (and with it
    // the slot) and asks the same connection for something else. With
    // every slot held that way the callers wait for themselves, for ever.
    let sim = SimStore::new();
    sim.put(&p("d/f"), "content").unwrap();
    let limit = ConcurrencyLimit::new(2);
    let store = Limit::new(erased(&sim), limit.clone());
    let first = store.list(&p("d")).await.unwrap();
    let second = store.list(&p("d")).await.unwrap();
    assert_eq!(limit.available(), 0);

    let started = Instant::now();
    let file = p("d/f");
    let (a, b) = tokio::join!(store.stat(&file), store.stat(&file));
    a.unwrap();
    b.unwrap();
    // One was let through after `STALL` with nothing moving. Its answer
    // was movement, so the other waited a `STALL` more: one at a time.
    assert_eq!(started.elapsed(), STALL * 2);
    assert_eq!(limit.let_through(), 2);
    assert_eq!(limit.available(), 0, "nothing was taken from the slots");
    drop((first, second));
    assert_eq!(limit.available(), 2);
}

#[tokio::test(start_paused = true)]
async fn limit_keeps_waiters_waiting_while_the_connection_is_busy() {
    // Calls that take far longer than `STALL` are movement all the same:
    // nobody is let through over the limit while one is in flight.
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    sim.set_latency(STALL * 5);
    let limit = ConcurrencyLimit::new(1);
    let store = Limit::new(erased(&sim), limit.clone());
    let path = p("f");
    let started = Instant::now();
    let results = join_all((0..3).map(|_| store.stat(&path))).await;
    assert!(results.iter().all(Result::is_ok));
    assert_eq!(started.elapsed(), STALL * 15);
    assert_eq!(sim.max_in_flight(), 1);
    assert_eq!(limit.let_through(), 0);

    // A stream that is being read is movement too.
    sim.set_latency(Duration::ZERO);
    for i in 0..12 {
        sim.put(&p(&format!("many/{i}")), "x").unwrap();
    }
    let mut reading = store.list(&p("many")).await.unwrap();
    let reader = async {
        // One entry every second, for ten seconds, then the stream is done with.
        for _ in 0..10 {
            tokio::time::sleep(SECOND).await;
            let _ = reading.next().await;
        }
        drop(reading);
    };
    let started = Instant::now();
    let (_, waited) = tokio::join!(reader, async {
        store.stat(&path).await.unwrap();
        started.elapsed()
    });
    assert_eq!(limit.let_through(), 0);
    assert_eq!(
        waited,
        SECOND * 10,
        "it waited for the listing to be done with"
    );
}

#[tokio::test(start_paused = true)]
async fn a_write_whose_body_reads_the_same_connection_takes_one_slot() {
    // A copy between two folders of one server: the write opens its body,
    // a read on the same connection, while it holds its slot. Counted as
    // two requests, as many copies as there are slots wait for each other.
    let sim = SimStore::new();
    sim.put(&p("from/f"), "content").unwrap();
    let config = LayerConfig::default().with_concurrency(1);
    let (source, dest) = (stack(erased(&sim), &config), stack(erased(&sim), &config));
    let started = Instant::now();
    let copies = (0..3).map(|i| {
        let (source, dest) = (Arc::clone(&source), Arc::clone(&dest));
        async move {
            let body = Body::restartable(move || {
                let source = Arc::clone(&source);
                Box::pin(
                    stream::once(async move { source.read(&p("from/f"), None).await })
                        .try_flatten(),
                )
            });
            dest.write(&p(&format!("to/{i}")), body, WriteOptions::new())
                .await
        }
    });
    for written in join_all(copies).await {
        written.unwrap();
    }
    assert!(started.elapsed() < STALL, "{:?}", started.elapsed());
    assert_eq!(config.concurrency.let_through(), 0);
    assert_eq!(config.concurrency.available(), 1);
    assert_eq!(sim.get(&p("to/2")).unwrap(), "content");
}

#[tokio::test(start_paused = true)]
async fn limit_holds_one_slot_for_a_whole_write() {
    let sim = SimStore::new();
    let limit = ConcurrencyLimit::new(1);
    let store = Arc::new(Limit::new(erased(&sim), limit.clone()));
    let slow = Body::from_stream(stream::unfold(0, |i| async move {
        tokio::time::sleep(SECOND).await;
        (i < 3).then(|| (Ok(Bytes::from("x")), i + 1))
    }));
    let writer = Arc::clone(&store);
    let write = tokio::spawn(async move { writer.write(&p("f"), slow, WriteOptions::new()).await });
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(limit.available(), 0);
    let started = Instant::now();
    assert!(!store.exists(&p("other")).await.unwrap());
    assert!(
        started.elapsed() >= Duration::from_millis(2_500),
        "the stat waited for the write"
    );
    write.await.unwrap().unwrap();
    assert_eq!(sim.max_in_flight(), 1);
}

// ---------------------------------------------------------------------------
// Layer 3: retry.
// ---------------------------------------------------------------------------

fn retrying(sim: &SimStore) -> Retry {
    Retry::new(erased(sim), RetryPolicy::default().without_jitter())
}

#[test]
fn the_backoff_schedule_doubles_and_is_capped() {
    let policy = RetryPolicy::default();
    let waits: Vec<u64> = (1..=9)
        .map(|n| policy.backoff(n).as_millis() as u64)
        .collect();
    assert_eq!(
        waits,
        [
            500, 1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000, 30_000
        ]
    );
    assert_eq!(policy.backoff(u32::MAX), Duration::from_secs(30));
    assert_eq!(RetryPolicy::none().max_attempts, 1);
    assert_eq!(RetryPolicy::default().with_max_attempts(0).max_attempts, 1);
}

#[tokio::test(start_paused = true)]
async fn retry_repeats_transient_failures_with_backoff() {
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    sim.inject(Fault::transient().on(Op::Stat).times(2));
    let store = retrying(&sim);
    let started = Instant::now();
    assert_eq!(store.stat(&p("f")).await.unwrap().size, Some(1));
    assert_eq!(sim.count(Op::Stat), 3);
    assert_eq!(started.elapsed(), Duration::from_millis(500 + 1_000));
}

#[tokio::test(start_paused = true)]
async fn retry_gives_up_after_the_last_attempt_and_passes_the_error_on() {
    let sim = SimStore::new();
    sim.inject(Fault::transient());
    let store = retrying(&sim);
    let started = Instant::now();
    let error = store.stat(&p("f")).await.unwrap_err();
    assert_eq!(
        error.kind(),
        ErrorKind::Unreachable,
        "still waiting, not failed"
    );
    assert_eq!(error.reason(), Some(Reason::Injected));
    assert_eq!(sim.count(Op::Stat), 4);
    assert_eq!(
        started.elapsed(),
        Duration::from_millis(500 + 1_000 + 2_000)
    );

    sim.take_log();
    let once = Retry::new(erased(&sim), RetryPolicy::none());
    once.stat(&p("f")).await.unwrap_err();
    assert_eq!(sim.count(Op::Stat), 1);
}

#[tokio::test(start_paused = true)]
async fn retry_leaves_permanent_failures_alone() {
    let kinds = [
        ErrorKind::Auth,
        ErrorKind::NotFound,
        ErrorKind::Permission,
        ErrorKind::Conflict,
        ErrorKind::Unsupported,
        ErrorKind::Corrupt,
        ErrorKind::Locked,
        ErrorKind::Cancelled,
        ErrorKind::Internal,
    ];
    for kind in kinds {
        let sim = SimStore::new();
        sim.inject(Fault::fail(injected(kind)));
        let started = Instant::now();
        assert_eq!(retrying(&sim).stat(&p("f")).await.unwrap_err().kind(), kind);
        assert_eq!(sim.calls(), 1, "{kind}");
        assert_eq!(started.elapsed(), Duration::ZERO, "{kind}");
    }
    // Quota is retried: a rate limit passes. And the kind's default can be
    // overridden by the error itself.
    let sim = SimStore::new();
    sim.inject(Fault::fail(injected(ErrorKind::Quota)).once());
    retrying(&sim).stat(&RelPath::root()).await.unwrap();
    assert_eq!(sim.calls(), 2);
    let sim = SimStore::new();
    sim.inject(Fault::fail(
        injected(ErrorKind::Quota).with_retryable(false),
    ));
    retrying(&sim).stat(&RelPath::root()).await.unwrap_err();
    assert_eq!(sim.calls(), 1);
}

#[tokio::test(start_paused = true)]
async fn retry_waits_as_long_as_the_store_asks() {
    let sim = SimStore::new();
    let slow_down = injected(ErrorKind::Quota).with_retry_after(Duration::from_secs(17));
    sim.inject(Fault::fail(slow_down).once());
    let started = Instant::now();
    retrying(&sim).stat(&RelPath::root()).await.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(17));
}

#[tokio::test(start_paused = true)]
async fn retry_jitter_shortens_waits_and_never_lengthens_them() {
    let sim = SimStore::new();
    let policy = RetryPolicy {
        jitter: 1.0,
        max_attempts: 2,
        ..RetryPolicy::default()
    };
    let store = Retry::new(erased(&sim), policy);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..50 {
        sim.inject(Fault::transient().once());
        let started = Instant::now();
        store.stat(&RelPath::root()).await.unwrap();
        let waited = started.elapsed();
        assert!(waited <= Duration::from_millis(500), "{waited:?}");
        seen.insert(waited);
    }
    assert!(
        seen.len() > 25,
        "waits are spread out: {} distinct",
        seen.len()
    );
}

#[tokio::test(start_paused = true)]
async fn retry_repeats_a_write_only_when_its_body_can_be_made_again() {
    // In memory: restartable.
    let sim = SimStore::new();
    sim.inject(Fault::transient().on(Op::Write).times(2).when(When::Mid(2)));
    let store = retrying(&sim);
    store.write_bytes(&p("a"), "hello".into()).await.unwrap();
    assert_eq!(sim.get(&p("a")).unwrap(), "hello");
    assert_eq!(sim.count(Op::Write), 3);

    // A function that reopens the source: restartable, opened per attempt.
    let opened = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&opened);
    let body = Body::restartable(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        bytes_stream([Bytes::from("from "), Bytes::from("the top")])
    });
    sim.inject(Fault::transient().on(Op::Write).once().when(When::Mid(7)));
    let entry = store
        .write(&p("b"), body, WriteOptions::new().expect_size(12))
        .await
        .unwrap();
    assert_eq!(entry.size, Some(12));
    assert_eq!(
        sim.get(&p("b")).unwrap(),
        "from the top",
        "restarted from the beginning"
    );
    assert_eq!(opened.load(Ordering::SeqCst), 2);

    // A stream that can be read once: sent once.
    sim.take_log();
    sim.inject(Fault::transient().on(Op::Write).once().when(When::Mid(1)));
    let once = Body::from_stream(bytes_stream([Bytes::from("gone after this")]));
    let error = store
        .write(&p("c"), once, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(sim.count(Op::Write), 1);
    assert!(sim.get(&p("c")).is_none());
}

#[tokio::test(start_paused = true)]
async fn retry_after_a_lost_answer_does_not_fail_work_that_was_done() {
    let sim = SimStore::new();
    let store = retrying(&sim);
    sim.put(&p("gone"), "x").unwrap();
    sim.put(&p("from"), "content").unwrap();

    // The delete happened; its answer was lost; the repeat finds nothing.
    sim.inject(Fault::transient().on(Op::Delete).once().when(When::After));
    store.delete(&p("gone")).await.unwrap();
    assert!(sim.get(&p("gone")).is_none());
    // A delete of something that was never there is still NotFound.
    assert_eq!(
        store.delete(&p("never")).await.unwrap_err().kind(),
        ErrorKind::NotFound
    );
    // The layer cannot tell a lost answer from a lost request. After any
    // transient failure, "it is gone" is success: that is what the caller
    // asked for.
    sim.inject(Fault::transient().on(Op::Delete).once());
    store.delete(&p("never")).await.unwrap();

    // The same for a rename.
    sim.inject(Fault::transient().on(Op::Rename).once().when(When::After));
    let moved = store.rename(&p("from"), &p("to")).await.unwrap();
    assert_eq!((moved.path.as_str(), moved.size), ("to", Some(7)));
    assert_eq!(sim.files().keys().collect::<Vec<_>>(), ["to"]);
    sim.inject(Fault::transient().on(Op::Rename).once());
    assert_eq!(
        store
            .rename(&p("never"), &p("anywhere"))
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );

    // Idempotent operations just repeat.
    sim.inject(
        Fault::transient()
            .on([Op::CreateDir, Op::SetModified])
            .times(2)
            .when(When::After),
    );
    store.create_dir(&p("d")).await.unwrap();
    let t = crate::Timestamp::from_secs(1_000);
    assert_eq!(
        store.set_modified(&p("to"), t).await.unwrap().modified,
        Some(t)
    );
}

#[tokio::test(start_paused = true)]
async fn retry_reports_an_ambiguous_copy_or_guarded_write_as_a_conflict() {
    let sim = SimStore::new();
    let store = retrying(&sim);
    sim.put(&p("src"), "x").unwrap();
    sim.inject(Fault::transient().on(Op::Copy).once().when(When::After));
    let error = store.copy(&p("src"), &p("dst")).await.unwrap_err();
    assert_eq!(
        error.reason(),
        Some(Reason::AlreadyExists),
        "the engine looks again"
    );
    assert_eq!(sim.get(&p("dst")).unwrap(), "x", "and finds the copy made");

    sim.inject(Fault::transient().on(Op::Write).once().when(When::After));
    let error = store
        .write(
            &p("new"),
            Body::from("mine"),
            WriteOptions::new().if_absent(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::AlreadyExists));
    assert_eq!(
        sim.get(&p("new")).unwrap(),
        "mine",
        "nothing was lost or doubled"
    );
}

#[tokio::test(start_paused = true)]
async fn retry_resumes_a_read_from_where_it_broke() {
    let sim = SimStore::new();
    sim.set_chunk_size(3);
    let content: String = (0..40).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
    sim.put(&p("f"), content.clone()).unwrap();
    let store = retrying(&sim);

    // Breaks at byte 7, then (in the resumed read) 4 bytes further on.
    sim.inject(Fault::transient().on(Op::Read).times(2).when(When::Mid(7)));
    sim.inject(
        Fault::transient()
            .on(Op::Read)
            .skip(2)
            .once()
            .when(When::Mid(4)),
    );
    let got = store.read_all(&p("f")).await.unwrap();
    assert_eq!(got, content.as_bytes(), "one unbroken stream");
    let reads: Vec<_> = sim
        .log()
        .into_iter()
        .filter(|r| r.op == Op::Read)
        .map(|r| r.bytes)
        .collect();
    assert_eq!(
        reads,
        [40, 33, 26, 22],
        "each resumption asked only for what was left"
    );

    // A ranged read resumes inside its range.
    sim.take_log();
    sim.inject(Fault::transient().on(Op::Read).once().when(When::Mid(5)));
    let got = store
        .read_range(&p("f"), ByteRange::new(10, 20))
        .await
        .unwrap();
    assert_eq!(got, &content.as_bytes()[10..30]);
    let reads: Vec<_> = sim
        .log()
        .into_iter()
        .filter(|r| r.op == Op::Read)
        .map(|r| r.bytes)
        .collect();
    assert_eq!(reads, [20, 15]);

    // A failure to reopen is retried too, on the same budget.
    sim.inject(Fault::transient().on(Op::Read).once().when(When::Mid(5)));
    sim.inject(Fault::transient().on(Op::Read).skip(1).times(2));
    assert_eq!(store.read_all(&p("f")).await.unwrap(), content.as_bytes());
}

#[tokio::test(start_paused = true)]
async fn retry_gives_up_on_a_read_that_keeps_breaking_without_progress() {
    let sim = SimStore::new();
    sim.put(&p("f"), "0123456789").unwrap();
    let store = retrying(&sim);
    // Two bytes, then nothing ever again.
    sim.inject(Fault::transient().on(Op::Read).once().when(When::Mid(2)));
    sim.inject(Fault::transient().on(Op::Read).skip(1).when(When::Mid(0)));
    let mut reading = store.read(&p("f"), None).await.unwrap();
    assert_eq!(reading.next().await.unwrap().unwrap(), "01");
    assert_eq!(
        reading.next().await.unwrap().unwrap_err().kind(),
        ErrorKind::Unreachable
    );
    assert!(reading.next().await.is_none());
    assert_eq!(
        sim.count(Op::Read),
        4,
        "the first read and three tries to go on"
    );
    // A permanent error in the middle is not retried at all.
    sim.clear_faults();
    sim.take_log();
    sim.inject(
        Fault::fail(Error::corrupt("bad chunk"))
            .on(Op::Read)
            .once()
            .when(When::Mid(2)),
    );
    let items: Vec<_> = store.read(&p("f"), None).await.unwrap().collect().await;
    assert_eq!(
        items.last().unwrap().as_ref().unwrap_err().kind(),
        ErrorKind::Corrupt
    );
    assert_eq!(sim.count(Op::Read), 1);
}

#[tokio::test(start_paused = true)]
async fn retry_cannot_resume_mid_file_without_ranged_reads() {
    let sim = SimStore::with_abilities(Abilities::all().without(Ability::RangeReads));
    sim.put(&p("f"), "0123456789").unwrap();
    let store = retrying(&sim);
    // Broken before the first byte: the whole file is simply read again.
    sim.inject(Fault::transient().on(Op::Read).once().when(When::Mid(0)));
    assert_eq!(store.read_all(&p("f")).await.unwrap(), "0123456789");
    // Broken after some bytes: there is no way to ask for the rest.
    sim.inject(Fault::transient().on(Op::Read).once().when(When::Mid(4)));
    let error = store.read_all(&p("f")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
}

#[tokio::test(start_paused = true)]
async fn retry_does_not_resume_a_broken_listing() {
    let sim = SimStore::new();
    for i in 0..5 {
        sim.put(&p(&format!("d/{i}")), "x").unwrap();
    }
    let store = retrying(&sim);
    sim.inject(Fault::transient().on(Op::List).once());
    assert_eq!(
        store.list_all(&p("d")).await.unwrap().len(),
        5,
        "opening is retried"
    );
    sim.inject(Fault::transient().on(Op::List).once().when(When::Mid(2)));
    assert!(
        store.list_all(&p("d")).await.is_err(),
        "a break part-way is the caller's to handle"
    );
}

// ---------------------------------------------------------------------------
// Layer 4: the timeout.
// ---------------------------------------------------------------------------

fn timing(sim: &SimStore) -> Timeout {
    Timeout::new(erased(sim), LayerConfig::DEFAULT_TIMEOUT)
}

#[tokio::test(start_paused = true)]
async fn timeout_fails_a_call_that_does_not_answer() {
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    let store = timing(&sim);

    sim.inject(Fault::delay(Duration::from_secs(29)).once());
    store.stat(&p("f")).await.unwrap();

    sim.inject(Fault::delay(Duration::from_secs(3_600)).on(OpSet::ALL));
    let path = p("f");
    let started = Instant::now();
    let error = store.stat(&path).await.unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_secs(30));
    assert_eq!(
        error.kind(),
        ErrorKind::Unreachable,
        "waiting, not failed (ARCHITECTURE §5.1)"
    );
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert!(error.is_retryable());
    assert_eq!(error.path(), Some(&path));
    assert_eq!(sim.in_flight(), 0, "the call that timed out was dropped");

    for result in [
        store.create_dir(&path).await.err(),
        store.delete(&path).await.err(),
        store.rename(&path, &p("g")).await.err(),
        store.copy(&path, &p("g")).await.err(),
        store
            .set_modified(&path, crate::Timestamp::EPOCH)
            .await
            .err(),
        store.usage().await.err(),
        store.changes(None).await.err(),
        store.list(&RelPath::root()).await.err(),
        store.walk(&RelPath::root()).await.err(),
        store.read(&path, None).await.err(),
        store.write_bytes(&path, "y".into()).await.err(),
    ] {
        assert_eq!(result.unwrap().reason(), Some(Reason::Timeout));
    }
    assert_eq!(sim.get(&path).unwrap(), "x", "nothing happened to the file");

    let tailscale = Timeout::new(erased(&sim), LayerConfig::TAILSCALE_TIMEOUT);
    let started = Instant::now();
    tailscale.stat(&path).await.unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_secs(60));
}

#[tokio::test(start_paused = true)]
async fn timeout_watches_each_step_of_a_stream_not_its_total() {
    let sim = SimStore::new();
    sim.set_chunk_size(1);
    sim.put(&p("f"), "abcdef").unwrap();
    let store = timing(&sim);

    // A stall of 29 s in the middle is progress enough.
    sim.inject(
        Fault::delay(Duration::from_secs(29))
            .on(Op::Read)
            .once()
            .when(When::Mid(3)),
    );
    assert_eq!(store.read_all(&p("f")).await.unwrap(), "abcdef");

    // A slow consumer is not the store's fault: taking a minute over each
    // chunk times nothing out.
    let mut reading = store.read(&p("f"), None).await.unwrap();
    let mut got = Vec::new();
    while let Some(chunk) = reading.next().await {
        got.extend_from_slice(&chunk.unwrap());
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
    assert_eq!(got, b"abcdef");

    // A stall of 31 s ends the stream with a timeout.
    sim.inject(
        Fault::delay(Duration::from_secs(31))
            .on(Op::Read)
            .once()
            .when(When::Mid(3)),
    );
    let items: Vec<_> = store.read(&p("f"), None).await.unwrap().collect().await;
    assert_eq!(items.len(), 4, "three chunks and the timeout");
    assert_eq!(
        items[3].as_ref().unwrap_err().reason(),
        Some(Reason::Timeout)
    );
    assert_eq!(sim.in_flight(), 0);

    sim.inject(
        Fault::delay(Duration::from_secs(31))
            .on(Op::List)
            .once()
            .when(When::Mid(0)),
    );
    let items: Vec<_> = store.list(&RelPath::root()).await.unwrap().collect().await;
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].as_ref().unwrap_err().reason(),
        Some(Reason::Timeout)
    );
}

#[tokio::test(start_paused = true)]
async fn timeout_lets_a_long_write_run_while_bytes_keep_moving() {
    let sim = SimStore::new();
    let store = timing(&sim);
    // Twenty chunks, 20 s apart: 400 s in all, never 30 s without one.
    let slow = Body::from_stream(stream::unfold(0, |i| async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        (i < 20).then(|| (Ok(Bytes::from("chunk ")), i + 1))
    }));
    let started = Instant::now();
    let entry = store
        .write(&p("big"), slow, WriteOptions::new())
        .await
        .unwrap();
    assert_eq!(entry.size, Some(120));
    assert!(started.elapsed() >= Duration::from_secs(400));
}

/// A copy the server makes by itself is one call, and as long as the file
/// is large.
#[cfg(feature = "ssh")]
#[tokio::test(start_paused = true)]
async fn timeout_lets_a_long_call_run_while_the_store_says_it_moves() {
    let timeout = Timeout::new(erased(&SimStore::new()), SECOND);
    let began = Instant::now();
    let copy = |pieces: u32| async move {
        for _ in 0..pieces {
            tokio::time::sleep(SECOND * 9 / 10).await;
            still_moving();
        }
        tokio::time::sleep(SECOND * 2).await;
        Ok(())
    };
    let error = timeout.within(&p("large"), copy(20)).await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert_eq!(began.elapsed(), SECOND * 19);
    // Outside a call it is heard by nobody, and does nothing.
    still_moving();
}

/// After the last byte a store may have long to do with what it was given.
#[cfg(feature = "ssh")]
#[tokio::test(start_paused = true)]
async fn timeout_hears_it_in_a_write_too() {
    let store = timing(&SimStore::new());
    let slow = Body::from_stream(stream::unfold(0, |i| async move {
        if i == 1 {
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_secs(20)).await;
                still_moving();
            }
            return None;
        }
        Some((Ok(Bytes::from("all of it")), i + 1))
    }));
    let started = Instant::now();
    store
        .write(&p("big"), slow, WriteOptions::new())
        .await
        .unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(200));
}

#[tokio::test(start_paused = true)]
async fn timeout_fails_a_write_that_stalls() {
    let sim = SimStore::new();
    let store = timing(&sim);

    // The body dries up after two chunks.
    let stalls = Body::from_stream(stream::unfold(0, |i| async move {
        if i == 2 {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
        Some((Ok(Bytes::from("chunk ")), i + 1))
    }));
    let started = Instant::now();
    let error = store
        .write(&p("f"), stalls, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(10 + 10 + 30),
        "30 s after the last chunk"
    );
    assert!(
        sim.get(&p("f")).is_none(),
        "an atomic store kept nothing of it"
    );
    assert_eq!(sim.in_flight(), 0);

    // The store takes every byte and then never answers.
    sim.inject(
        Fault::delay(Duration::from_secs(3_600))
            .on(Op::Write)
            .once()
            .when(When::After),
    );
    let started = Instant::now();
    let error = store
        .write_bytes(&p("g"), "all of it".into())
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert_eq!(started.elapsed(), Duration::from_secs(30));

    // The store never even starts.
    sim.inject(
        Fault::delay(Duration::from_secs(3_600))
            .on(Op::Write)
            .once(),
    );
    let error = store.write_bytes(&p("h"), "x".into()).await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::Timeout));
}

// ---------------------------------------------------------------------------
// The four together.
// ---------------------------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn a_timeout_is_retried_by_the_layer_above_it() {
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    let config = LayerConfig::default().with_retry(RetryPolicy::default().without_jitter());
    let store = stack(erased(&sim), &config);
    // The first attempt hangs; the second answers.
    sim.inject(Fault::delay(Duration::from_secs(3_600)).on(Op::Stat).once());
    let started = Instant::now();
    assert_eq!(store.stat(&p("f")).await.unwrap().size, Some(1));
    assert_eq!(started.elapsed(), Duration::from_millis(30_000 + 500));
    assert_eq!(
        sim.count(Op::Stat),
        1,
        "the abandoned attempt never finished, so was never logged"
    );
    assert_eq!(sim.calls(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_request_that_is_backing_off_keeps_its_slot() {
    let sim = SimStore::new();
    sim.put(&p("f"), "x").unwrap();
    let config = LayerConfig::default()
        .with_concurrency(1)
        .with_retry(RetryPolicy::default().without_jitter());
    let store = stack(erased(&sim), &config);
    sim.inject(Fault::transient().on(Op::Stat).times(2));
    let path = p("f");
    let started = Instant::now();
    let (first, second) = tokio::join!(store.stat(&path), async {
        let result = store.read_all(&path).await;
        (result, started.elapsed())
    });
    first.unwrap();
    let (read, when) = second;
    assert_eq!(read.unwrap(), "x");
    assert!(
        when >= Duration::from_millis(1_500),
        "the read waited out the retries: {when:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_bad_name_costs_neither_a_slot_nor_a_round_trip() {
    let sim = SimStore::with_abilities(Abilities::all().with_names(NameRules::portable()));
    sim.put(&p("f"), "x").unwrap();
    let config = LayerConfig::default().with_concurrency(1);
    let store = stack(erased(&sim), &config);
    // The only slot is taken by an open download.
    let _held = store.read(&p("f"), None).await.unwrap();
    assert_eq!(config.concurrency.available(), 0);
    let calls = sim.calls();
    let error = store
        .write_bytes(&p("bad:name"), "x".into())
        .await
        .unwrap_err();
    assert_eq!(
        error.reason(),
        Some(Reason::Name(NameViolation::ForbiddenCharacter))
    );
    assert_eq!(sim.calls(), calls);
}

#[tokio::test(start_paused = true)]
async fn the_full_stack_conforms() {
    for abilities in [
        Abilities::all(),
        Abilities::all().with_names(NameRules::portable()),
        Abilities::all()
            .without(Ability::AtomicWrites)
            .without(Ability::EmptyFolders),
    ] {
        let sim = SimStore::with_abilities(abilities);
        let store = stack(erased(&sim), &LayerConfig::default());
        let report = conformance::run(&*store).await;
        assert!(report.is_ok(), "{abilities:?}:\n{report}");
        assert!(sim.tree().is_empty());
        assert!(sim.max_in_flight() <= LayerConfig::DEFAULT_CONCURRENCY);
    }
}

#[tokio::test(start_paused = true)]
async fn the_full_stack_conforms_even_one_request_at_a_time() {
    let sim = SimStore::new();
    let store = stack(erased(&sim), &LayerConfig::default().with_concurrency(1));
    let report = conformance::run(&*store).await;
    assert!(report.is_ok(), "{report}");
    // Every call but the probe went one at a time. The probe is handed to
    // the backend whole, under one slot, and inside it a write and a look
    // at that write overlap on purpose.
    assert_eq!(sim.max_in_flight(), 3);
    // With one slot a write that is held half-way keeps the only slot,
    // and the look at it waits. Nothing moves, so after `STALL` the look
    // is let through (the limit gives way sooner than a caller waits for
    // itself), and the check is made and not skipped.
    assert!(
        report
            .skipped()
            .all(|r| r.name != "write_is_atomic_where_declared"),
        "{report}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_full_stack_rides_out_a_flaky_store() {
    // Every third call fails once, somewhere: before, or after the work.
    let sim = SimStore::new();
    let store = stack(
        erased(&sim),
        &LayerConfig::default().with_retry(RetryPolicy::default().with_max_attempts(6)),
    );
    let mut expected = std::collections::BTreeMap::new();
    for i in 0..60_u32 {
        if i % 3 == 0 {
            let when = if i % 2 == 0 {
                When::Before
            } else {
                When::After
            };
            sim.inject(
                Fault::transient()
                    .on([Op::Write, Op::Stat, Op::Read])
                    .once()
                    .when(when),
            );
        }
        let path = p(&format!("dir{}/file{i}", i % 4));
        let content = format!("content {i}");
        store
            .write_bytes(&path, Bytes::from(content.clone()))
            .await
            .unwrap();
        assert_eq!(
            store.stat(&path).await.unwrap().size,
            Some(content.len() as u64)
        );
        assert_eq!(store.read_all(&path).await.unwrap(), content.as_bytes());
        expected.insert(path.as_str().to_owned(), Bytes::from(content));
    }
    assert_eq!(sim.files(), expected);
    assert!(
        sim.log().iter().any(|record| !record.ok()),
        "the faults did strike"
    );
}

// ---------------------------------------------------------------------------
// A folder of a store as a store (SPEC §6.21).
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_subtree_sees_and_touches_only_its_folder() {
    let sim = SimStore::new();
    sim.put(&p("outside.txt"), "not yours").unwrap();
    sim.put(&p("Work/Notes/a.txt"), "alpha").unwrap();
    sim.put(&p("Work/Notes/deep/b.txt"), "beta").unwrap();
    sim.put(&p("Work/Notes-other/c.txt"), "a sibling with a longer name")
        .unwrap();
    let store = Subtree::new(erased(&sim), p("Work/Notes"));
    assert_eq!(store.root().as_str(), "Work/Notes");

    // Paths come back as paths inside the folder.
    let top: Vec<String> = store
        .list_all(&RelPath::root())
        .await
        .unwrap()
        .iter()
        .map(|entry| entry.path.as_str().to_owned())
        .collect();
    assert_eq!(top, ["a.txt", "deep"]);
    let all: Vec<String> = store
        .walk_all(&RelPath::root())
        .await
        .unwrap()
        .iter()
        .map(|entry| entry.path.as_str().to_owned())
        .collect();
    assert_eq!(all, ["a.txt", "deep", "deep/b.txt"]);
    assert_eq!(
        store.stat(&p("deep/b.txt")).await.unwrap().path,
        p("deep/b.txt")
    );
    assert!(store.stat(&RelPath::root()).await.unwrap().path.is_root());
    assert_eq!(store.read_all(&p("a.txt")).await.unwrap(), "alpha");

    // Every change lands inside it.
    let written = store.write_bytes(&p("new.txt"), "n".into()).await.unwrap();
    assert_eq!(written.path, p("new.txt"));
    store.create_dir(&p("made")).await.unwrap();
    assert_eq!(
        store
            .rename(&p("new.txt"), &p("made/new.txt"))
            .await
            .unwrap()
            .path,
        p("made/new.txt")
    );
    assert_eq!(
        store.copy(&p("a.txt"), &p("a2.txt")).await.unwrap().path,
        p("a2.txt")
    );
    store.delete(&p("deep/b.txt")).await.unwrap();
    let files: Vec<String> = sim.files().into_keys().collect();
    assert_eq!(
        files,
        [
            "Work/Notes-other/c.txt",
            "Work/Notes/a.txt",
            "Work/Notes/a2.txt",
            "Work/Notes/made/new.txt",
            "outside.txt",
        ]
    );

    // A failure names the path as the caller knows it, and the folder
    // itself is not this store's to delete.
    let missing = store.stat(&p("deep/gone.txt")).await.unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert_eq!(missing.path(), Some(&p("deep/gone.txt")));
    let refused = store.delete(&RelPath::root()).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Unsupported);
    assert!(sim.files().contains_key("Work/Notes/a.txt"));

    // A probe writes nothing anywhere.
    let before = sim.files();
    let report = store.probe().await.unwrap();
    assert_eq!(report.abilities, sim.abilities());
    assert_eq!(sim.files(), before);
}

#[tokio::test]
async fn a_subtree_of_a_folder_that_is_not_there_is_not_found() {
    let sim = SimStore::new();
    let store = Subtree::new(erased(&sim), p("never/made"));
    let error = store.list(&RelPath::root()).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert!(sim.files().is_empty(), "looking made nothing");
}

/// ARCHITECTURE §9.4: every layer passes a direct request on, and a
/// subtree asks for the path as the store below knows it.
#[tokio::test]
async fn a_direct_request_passes_through_every_layer() {
    use crate::store::Direct;
    let sim = SimStore::new();
    sim.put(&p("in/a.txt"), "x").unwrap();
    let stacked = stack(erased(&sim), &LayerConfig::default());
    let store = Subtree::new(stacked, p("in"));
    // A store that has no such thing says so, through them all.
    let error = store
        .direct_request(&p("a.txt"), Direct::Download)
        .await
        .unwrap_err();
    assert_eq!(error.reason(), Some(Reason::MissingAbility));

    sim.set_direct(true);
    let get = store
        .direct_request(&p("a.txt"), Direct::Download)
        .await
        .unwrap();
    assert_eq!(get.method, "GET");
    assert!(
        get.url.starts_with("sim://download/in/a.txt?"),
        "{}",
        get.url
    );
    let debug = format!("{get:?}");
    assert!(
        !debug.contains("sim-secret") && !debug.contains("in/a.txt"),
        "{debug}"
    );
    let put = store
        .direct_request(
            &p("new.txt"),
            Direct::Upload {
                size: 3,
                modified: None,
            },
        )
        .await
        .unwrap();
    assert!(
        put.url.starts_with("sim://upload/in/new.txt?"),
        "{}",
        put.url
    );
    assert_eq!(
        store
            .direct_request(&p("absent.txt"), Direct::Download)
            .await
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
}

#[tokio::test]
async fn a_subtree_hears_only_the_changes_inside_it() {
    let sim = SimStore::new();
    sim.mkdir(&p("in")).unwrap();
    let store = Subtree::new(erased(&sim), p("in"));
    let start = store.changes(None).await.unwrap().cursor;
    sim.put(&p("in/kept.txt"), "x").unwrap();
    sim.put(&p("elsewhere.txt"), "y").unwrap();
    sim.put(&p("in/gone.txt"), "z").unwrap();
    store.delete(&p("gone.txt")).await.unwrap();
    let page = store.changes(Some(&start)).await.unwrap();
    let paths: Vec<&str> = page
        .changes
        .iter()
        .filter_map(|c| c.path().map(RelPath::as_str))
        .collect();
    assert!(paths.contains(&"kept.txt"), "{paths:?}");
    assert!(paths.contains(&"gone.txt"), "{paths:?}");
    assert!(
        paths
            .iter()
            .all(|path| !path.contains("elsewhere") && !path.starts_with("in")),
        "{paths:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_subtree_of_a_stacked_store_conforms() {
    let sim = SimStore::new();
    sim.put(&p("beside/untouched.txt"), "x").unwrap();
    sim.mkdir(&p("side")).unwrap();
    let inner = stack(erased(&sim), &LayerConfig::default());
    let store = Subtree::new(inner, p("side"));
    let report = conformance::run(&store).await;
    assert!(report.is_ok(), "{report}");
    let files: Vec<String> = sim.files().into_keys().collect();
    assert_eq!(
        files,
        ["beside/untouched.txt"],
        "nothing leaked out of the folder"
    );
}

// ---------------------------------------------------------------------------
// Watching how requests end (SPEC §8.10).
// ---------------------------------------------------------------------------

/// Counts what it is told, and keeps the kinds of the failures.
#[derive(Debug, Default)]
struct Tally {
    reached: AtomicUsize,
    failed: std::sync::Mutex<Vec<ErrorKind>>,
}

impl Tally {
    fn reached(&self) -> usize {
        self.reached.load(Ordering::SeqCst)
    }
    fn failed(&self) -> Vec<ErrorKind> {
        self.failed.lock().unwrap().clone()
    }
}

impl Watcher for Tally {
    fn reached(&self) {
        self.reached.fetch_add(1, Ordering::SeqCst);
    }
    fn failed(&self, error: &Error) {
        self.failed.lock().unwrap().push(error.kind());
    }
}

fn watched(sim: &SimStore) -> (Watch, Arc<Tally>) {
    let tally = Arc::new(Tally::default());
    (Watch::new(erased(sim), tally.clone()), tally)
}

#[tokio::test]
async fn a_watcher_hears_each_plain_call_that_was_answered() {
    let sim = SimStore::new();
    let (store, tally) = watched(&sim);
    store.write_bytes(&p("a.txt"), "x".into()).await.unwrap();
    store.stat(&p("a.txt")).await.unwrap();
    store.create_dir(&p("d")).await.unwrap();
    store.rename(&p("a.txt"), &p("d/a.txt")).await.unwrap();
    store.delete(&p("d/a.txt")).await.unwrap();
    assert_eq!(tally.reached(), 5);
    assert!(tally.failed().is_empty());
    // Declared abilities are not a request.
    let _ = store.abilities();
    assert_eq!(tally.reached(), 5);
}

#[tokio::test]
async fn a_listing_or_a_read_counts_once_and_only_when_something_came_back() {
    let sim = SimStore::new();
    for n in 0..5 {
        sim.put(&p(&format!("f{n}.txt")), "content").unwrap();
    }
    sim.mkdir(&p("empty")).unwrap();
    let (store, tally) = watched(&sim);

    let mut listing = store.list(&RelPath::root()).await.unwrap();
    assert_eq!(tally.reached(), 0, "opening proves nothing");
    listing.next().await.unwrap().unwrap();
    assert_eq!(tally.reached(), 1);
    while listing.next().await.is_some() {}
    assert_eq!(tally.reached(), 1, "once for the whole listing");

    assert!(store.list_all(&p("empty")).await.unwrap().is_empty());
    assert_eq!(tally.reached(), 2, "an empty folder was still an answer");

    sim.set_chunk_size(2);
    assert_eq!(store.read_all(&p("f0.txt")).await.unwrap(), "content");
    assert_eq!(tally.reached(), 3, "once for the whole read");
    store.walk_all(&RelPath::root()).await.unwrap();
    assert_eq!(tally.reached(), 4);
    assert!(tally.failed().is_empty());
}

#[tokio::test]
async fn a_watcher_hears_every_failure_with_its_kind() {
    let sim = SimStore::new();
    sim.put(&p("a.txt"), "content").unwrap();
    let (store, tally) = watched(&sim);

    store.stat(&p("missing")).await.unwrap_err();
    sim.inject(Fault::fail(injected(ErrorKind::Auth)).on(Op::List).once());
    assert!(store.list(&RelPath::root()).await.is_err());
    sim.inject(Fault::transient().on(Op::Write).once());
    store
        .write_bytes(&p("b.txt"), "x".into())
        .await
        .unwrap_err();
    assert_eq!(
        tally.failed(),
        [ErrorKind::NotFound, ErrorKind::Auth, ErrorKind::Unreachable]
    );
    assert_eq!(tally.reached(), 0);

    // A failure in the middle of a read is heard too, after the start
    // that was reached.
    sim.set_chunk_size(2);
    sim.inject(
        Fault::fail(injected(ErrorKind::Unreachable))
            .on(Op::Read)
            .when(When::Mid(4))
            .once(),
    );
    let read = store.read(&p("a.txt"), None).await.unwrap();
    assert!(collect_bytes(read).await.is_err());
    assert_eq!(tally.reached(), 1);
    assert_eq!(tally.failed().len(), 4);
}

#[tokio::test]
async fn answers_a_backend_gives_without_asking_are_not_counted() {
    let sim = SimStore::new();
    sim.put(&p("a.jpg"), "picture").unwrap();
    let (store, tally) = watched(&sim);
    assert!(store.thumbnail(&p("a.jpg"), 64).await.unwrap().is_none());
    assert_eq!(tally.reached(), 0, "no picture is what is said unasked");
    sim.set_thumbnail(&p("a.jpg"), Bytes::from_static(&[0xFF, 0xD8, 0xFF, 0x00]));
    assert!(store.thumbnail(&p("a.jpg"), 64).await.unwrap().is_some());
    assert_eq!(tally.reached(), 1);
    sim.set_direct(true);
    let _ = store
        .direct_request(&p("a.jpg"), crate::Direct::Download)
        .await;
    assert_eq!(tally.reached(), 1, "signing an address asks nothing");
}

#[tokio::test(start_paused = true)]
async fn a_watched_stack_conforms() {
    let sim = SimStore::new();
    let (tally, inner) = (
        Arc::new(Tally::default()),
        stack(erased(&sim), &LayerConfig::default()),
    );
    let store = Watch::new(inner, tally.clone());
    let report = conformance::run(&store).await;
    assert!(report.is_ok(), "{report}");
    assert!(tally.reached() > 0);
}
