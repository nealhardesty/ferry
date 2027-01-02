//! Search by name, and the thumbnail cache and its request pipeline.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use ferry_db::{LocationSpec, VaultSpec, keys};
use ferry_ops::{
    ErrorKind, ListRequest, OpsError, OpsResult, SearchBatch, SearchRequest, ThumbData,
    ThumbRequest, ThumbSize, ThumbnailProvider,
};
use ferry_store::async_trait;
use ferry_store::backend::sim::{Fault, Op, SimStore, When};

// ------------------------------------------------------------------ search

async fn all(mut stream: ferry_ops::SearchStream) -> (Vec<String>, Vec<SearchBatch>) {
    let mut names = Vec::new();
    let mut batches = Vec::new();
    while let Some(batch) = stream.next_batch().await {
        names.extend(batch.hits.iter().map(|hit| hit.item.path.clone()));
        let done = batch.done;
        batches.push(batch);
        if done {
            break;
        }
    }
    names.sort();
    (names, batches)
}

fn library(store: &SimStore) {
    put(store, "docs/Re\u{301}sume\u{301} 2026.pdf", "x"); // decomposed
    put(store, "docs/old/R\u{c9}SUM\u{c9}-2019.PDF", "x"); // composed, upper case
    put(store, "docs/notes.md", "x");
    put(store, "docs/.secret/resume-draft.txt", "x");
    put(store, "photos/resume.jpg", "x");
    put(store, "docs/.resume.txt.~tmp-9", "x");
    store.mkdir(&p("docs/resumes")).unwrap();
}

#[tokio::test]
async fn search_ignores_case_accents_and_unicode_form() {
    let w = World::new();
    library(&w.sa);
    let (found, batches) = all(w.ops.search(SearchRequest::new(w.a, "docs", "resume"))).await;
    assert_eq!(
        found,
        [
            "docs/Re\u{301}sume\u{301} 2026.pdf",
            "docs/old/R\u{c9}SUM\u{c9}-2019.PDF",
            "docs/resumes"
        ]
    );
    let last = batches.last().unwrap();
    assert!(last.done && last.error.is_none() && last.retracted.is_empty());
    // The query may be typed with accents too.
    let (found, _) = all(w
        .ops
        .search(SearchRequest::new(w.a, "", "R\u{c9}SUM\u{c9} pdf")))
    .await;
    assert_eq!(found.len(), 2, "every word must be in the name: {found:?}");
}

#[tokio::test]
async fn hidden_files_and_what_is_inside_hidden_folders_are_asked_for() {
    let w = World::new();
    library(&w.sa);
    let mut request = SearchRequest::new(w.a, "", "resume");
    request.include_hidden = true;
    let (found, _) = all(w.ops.search(request)).await;
    assert!(found.contains(&"docs/.secret/resume-draft.txt".to_owned()));
    assert_eq!(found.len(), 5);
    assert!(
        found.iter().all(|path| !path.contains(".~")),
        "never a temporary file"
    );
}

#[tokio::test]
async fn wildcards_and_limits() {
    let w = World::new();
    library(&w.sa);
    let (found, _) = all(w.ops.search(SearchRequest::new(w.a, "", "*.pdf"))).await;
    assert_eq!(found.len(), 2);
    let (found, _) = all(w.ops.search(SearchRequest::new(w.a, "", "note?.md"))).await;
    assert_eq!(found, ["docs/notes.md"]);
    let mut request = SearchRequest::new(w.a, "", "resume");
    request.limit = 2;
    let (found, _) = all(w.ops.search(request)).await;
    assert_eq!(found.len(), 2);
    let (found, batches) = all(w.ops.search(SearchRequest::new(w.a, "", "   "))).await;
    assert!(found.is_empty() && batches.len() == 1);
}

#[tokio::test(start_paused = true)]
async fn cached_folders_answer_first_and_stale_answers_are_taken_back() {
    let w = World::new();
    library(&w.sa);
    put(&w.sa, "docs/resume-gone.txt", "x");
    w.ops.list(ListRequest::new(w.a, "docs")).await.unwrap();
    // Deleted behind our back; the cache still lists it. And the store is slow.
    w.sa.remove(&p("docs/resume-gone.txt"));
    w.sa.inject(Fault::delay(Duration::from_millis(60)).on(Op::Walk));

    let started = tokio::time::Instant::now();
    let mut stream = w.ops.search(SearchRequest::new(w.a, "", "resume"));
    let first = stream.next_batch().await.unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(60),
        "the cache answered before the store"
    );
    assert!(first.hits.iter().all(|hit| hit.from_cache));
    let mut cached: Vec<_> = first
        .hits
        .iter()
        .map(|hit| hit.item.path.as_str())
        .collect();
    cached.sort_unstable();
    assert_eq!(
        cached,
        [
            "docs/Re\u{301}sume\u{301} 2026.pdf",
            "docs/resume-gone.txt",
            "docs/resumes"
        ]
    );
    let mut fresh = Vec::new();
    let last = loop {
        let batch = stream.next_batch().await.unwrap();
        fresh.extend(batch.hits.iter().map(|hit| hit.item.path.clone()));
        if batch.done {
            break batch;
        }
    };
    fresh.sort();
    // The walk adds only what the cache did not have, and nothing twice.
    assert_eq!(
        fresh,
        ["docs/old/R\u{c9}SUM\u{c9}-2019.PDF", "photos/resume.jpg"]
    );
    assert_eq!(last.retracted, ["docs/resume-gone.txt"]);
}

#[tokio::test]
async fn a_store_that_cannot_be_walked_still_gives_the_cached_answers() {
    let w = World::new();
    library(&w.sa);
    w.ops.list(ListRequest::new(w.a, "docs")).await.unwrap();
    w.sa.inject(Fault::transient());
    let (found, batches) = all(w.ops.search(SearchRequest::new(w.a, "", "resume"))).await;
    assert_eq!(found.len(), 2);
    let last = batches.last().unwrap();
    assert_eq!(last.error.as_ref().unwrap().kind, ErrorKind::Unreachable);
    assert!(
        last.retracted.is_empty(),
        "nothing is taken back on the word of a failed walk"
    );

    // A walk that breaks part-way reports what it found, and the error.
    w.sa.clear_faults();
    w.sa.inject(Fault::transient().on(Op::Walk).when(When::Mid(3)));
    let (_, batches) = all(w.ops.search(SearchRequest::new(w.a, "", "resume"))).await;
    assert!(batches.last().unwrap().error.is_some());
}

#[tokio::test(start_paused = true)]
async fn dropping_a_search_stops_it() {
    let w = World::new();
    for n in 0..3_000 {
        put(&w.sa, &format!("d{}/match-{n}.txt", n % 30), "x");
    }
    w.sa.set_latency(Duration::from_millis(1));
    let mut stream = w.ops.search(SearchRequest::new(w.a, "", "match"));
    let first = stream.next_batch().await.unwrap();
    assert!(
        !first.hits.is_empty() && !first.done,
        "results stream: {} first",
        first.hits.len()
    );
    drop(stream);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(w.sa.in_flight(), 0, "the walk was let go");
}

// -------------------------------------------------------------- thumbnails

/// A provider that records what it was asked for and answers with bytes.
#[derive(Default)]
struct Painter {
    asked: Mutex<Vec<String>>,
    running: AtomicUsize,
    most_at_once: AtomicUsize,
    finished: AtomicUsize,
    delay: Duration,
    size: usize,
    as_file: Option<std::path::PathBuf>,
}

#[async_trait]
impl ThumbnailProvider for Painter {
    async fn thumbnail(&self, request: &ThumbRequest) -> OpsResult<Option<ThumbData>> {
        self.asked.lock().unwrap().push(request.path.clone());
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(self.delay).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.finished.fetch_add(1, Ordering::SeqCst);
        if request.path.contains("broken") {
            return Err(OpsError::new(ErrorKind::Corrupt, "not a picture"));
        }
        if request.path.contains("none") {
            return Ok(None);
        }
        if let Some(dir) = &self.as_file {
            let file = dir.join(format!("made-{}.jpg", request.path.replace('/', "_")));
            std::fs::write(&file, vec![7u8; self.size]).unwrap();
            return Ok(Some(ThumbData::File(file)));
        }
        Ok(Some(ThumbData::Bytes {
            bytes: vec![7u8; self.size],
            extension: "jpg".into(),
        }))
    }
}

fn request(w: &World, path: &str, priority: i32) -> ThumbRequest {
    ThumbRequest {
        location: w.a,
        path: path.into(),
        size: ThumbSize::Small,
        file_size: Some(100),
        modified: Some(5),
        version: None,
        priority,
    }
}

#[tokio::test]
async fn a_thumbnail_is_made_once_and_kept_until_the_file_changes() {
    let w = World::new();
    assert_eq!(
        w.ops.thumbnail(request(&w, "a.jpg", 0)).await.unwrap(),
        None,
        "no provider yet"
    );
    let painter = Arc::new(Painter {
        size: 1_000,
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());

    let made = w
        .ops
        .thumbnail(request(&w, "a.jpg", 0))
        .await
        .unwrap()
        .unwrap();
    let path = made.path.unwrap();
    assert_eq!(std::fs::read(&path).unwrap().len(), 1_000);
    assert!(path.starts_with(&w.ops.config().thumb_dir));
    let again = w
        .ops
        .thumbnail(request(&w, "a.jpg", 0))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(again.path.as_ref(), Some(&path));
    assert_eq!(
        painter.asked.lock().unwrap().len(),
        1,
        "the second came from the cache"
    );
    assert_eq!(w.ops.thumbnail_cache_bytes().unwrap(), 1_000);

    // Another size is another picture; a changed file is too.
    let mut large = request(&w, "a.jpg", 0);
    large.size = ThumbSize::Large;
    w.ops.thumbnail(large).await.unwrap().unwrap();
    let mut changed = request(&w, "a.jpg", 0);
    changed.modified = Some(6);
    let new = w.ops.thumbnail(changed).await.unwrap().unwrap();
    assert_ne!(new.path.as_ref(), Some(&path));
    assert_eq!(painter.asked.lock().unwrap().len(), 3);
    assert_eq!(
        w.ops.thumbnail_cache_bytes().unwrap(),
        2_000,
        "small and large of one version"
    );

    // The thumbnail of the old version went when the new one came.
    assert!(!path.exists());
    let path = new.path.unwrap();

    // It survives a restart.
    let relaunched = w.relaunch();
    let mut current = request(&w, "a.jpg", 0);
    current.modified = Some(6);
    let kept = relaunched.thumbnail(current).await.unwrap().unwrap();
    assert_eq!(kept.path.as_ref(), Some(&path));

    // "No thumbnail" and failures are answers, and are not cached.
    assert_eq!(
        w.ops.thumbnail(request(&w, "none.txt", 0)).await.unwrap(),
        None
    );
    let failed = w
        .ops
        .thumbnail(request(&w, "broken.jpg", 0))
        .await
        .unwrap_err();
    assert_eq!(failed.kind, ErrorKind::Corrupt);
    w.ops
        .thumbnail(request(&w, "broken.jpg", 0))
        .await
        .unwrap_err();
    assert_eq!(
        painter
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.contains("broken"))
            .count(),
        2
    );

    w.ops.clear_thumbnails().unwrap();
    assert_eq!(w.ops.thumbnail_cache_bytes().unwrap(), 0);
    assert!(!path.exists());
}

#[tokio::test]
async fn a_provider_may_hand_over_a_file_and_it_is_moved_into_the_cache() {
    let w = World::new();
    let made_in = tempfile::tempdir().unwrap();
    let painter = Arc::new(Painter {
        size: 300,
        as_file: Some(made_in.path().to_owned()),
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter);
    let thumb = w
        .ops
        .thumbnail(request(&w, "d/a.heic", 0))
        .await
        .unwrap()
        .unwrap();
    let path = thumb.path.unwrap();
    assert!(path.starts_with(&w.ops.config().thumb_dir));
    assert_eq!(std::fs::read(&path).unwrap().len(), 300);
    assert_eq!(
        std::fs::read_dir(made_in.path()).unwrap().count(),
        0,
        "moved, not copied"
    );
}

#[tokio::test(start_paused = true)]
async fn the_newest_and_most_wanted_requests_run_first_and_only_a_few_at_once() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.thumb_workers = 2);
    let painter = Arc::new(Painter {
        size: 10,
        delay: Duration::from_millis(20),
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());
    let mut tasks = Vec::new();
    // Twelve rows scrolled past, then two on screen now.
    for n in 0..12 {
        let (ops, request) = (w.ops.clone(), request(&w, &format!("row{n:02}.jpg"), 0));
        tasks.push(tokio::spawn(async move { ops.thumbnail(request).await }));
        tokio::task::yield_now().await;
    }
    for name in ["on-screen-1.jpg", "on-screen-2.jpg"] {
        let (ops, request) = (w.ops.clone(), request(&w, name, 10));
        tasks.push(tokio::spawn(async move { ops.thumbnail(request).await }));
        tokio::task::yield_now().await;
    }
    for task in tasks {
        task.await.unwrap().unwrap().unwrap();
    }
    assert_eq!(painter.most_at_once.load(Ordering::SeqCst), 2);
    let order = painter.asked.lock().unwrap().clone();
    assert_eq!(order.len(), 14);
    // The first two started before anything else was known. After them,
    // the rows on screen jump the queue, and the rest go newest first.
    let screen: Vec<_> = order
        .iter()
        .position(|p| p == "on-screen-1.jpg")
        .into_iter()
        .chain(order.iter().position(|p| p == "on-screen-2.jpg"))
        .collect();
    assert!(screen.iter().all(|at| *at <= 3), "{order:?}");
    let rest: Vec<_> = order
        .iter()
        .filter(|p| p.starts_with("row"))
        .skip(2)
        .cloned()
        .collect();
    let mut newest_first = rest.clone();
    newest_first.sort_by(|a, b| b.cmp(a));
    assert_eq!(rest, newest_first);
}

#[tokio::test(start_paused = true)]
async fn a_request_nobody_waits_for_is_dropped_or_stopped() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.thumb_workers = 1);
    let painter = Arc::new(Painter {
        size: 10,
        delay: Duration::from_millis(40),
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());
    let running = tokio::spawn({
        let (ops, request) = (w.ops.clone(), request(&w, "running.jpg", 0));
        async move { ops.thumbnail(request).await }
    });
    tokio::task::yield_now().await;
    let queued = tokio::spawn({
        let (ops, request) = (w.ops.clone(), request(&w, "queued.jpg", 0));
        async move { ops.thumbnail(request).await }
    });
    let wanted = tokio::spawn({
        let (ops, request) = (w.ops.clone(), request(&w, "wanted.jpg", 0));
        async move { ops.thumbnail(request).await }
    });
    tokio::time::sleep(Duration::from_millis(5)).await;
    // The rows scroll away.
    queued.abort();
    running.abort();
    wanted.await.unwrap().unwrap().unwrap();
    let asked = painter.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        ["running.jpg", "wanted.jpg"],
        "the queued one never ran"
    );
    assert_eq!(
        painter.finished.load(Ordering::SeqCst),
        1,
        "the running one was stopped"
    );
    // Two people asking for one picture: one piece of work.
    let (a, b) = tokio::join!(
        w.ops.thumbnail(request(&w, "shared.jpg", 0)),
        w.ops.thumbnail(request(&w, "shared.jpg", 0))
    );
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(
        painter
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|p| *p == "shared.jpg")
            .count(),
        1
    );
}

#[tokio::test]
async fn the_cache_forgets_the_least_recently_used_when_it_is_full() {
    let w = World::new();
    w.db.set_setting(&keys::THUMBS_CACHE_BYTES, &3_500, 1)
        .unwrap();
    // A clock the test moves: the time of use is kept to the hour.
    let now = Arc::new(AtomicI64::new(1_000_000));
    let clock = now.clone();
    let ops = ferry_ops::Ops::with_clock(
        w.db.clone(),
        w.stores.clone(),
        ferry_ops::Config::new(w.dir.path()),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    let hours = |n: i64| now.fetch_add(n * 3_600_000, Ordering::SeqCst);
    let painter = Arc::new(Painter {
        size: 1_000,
        ..Painter::default()
    });
    ops.set_thumbnail_provider(painter.clone());
    let mut paths = Vec::new();
    for n in 0..3 {
        let thumb = ops
            .thumbnail(request(&w, &format!("{n}.jpg"), 0))
            .await
            .unwrap()
            .unwrap();
        paths.push(thumb.path.unwrap());
        hours(2);
    }
    // Look at the first again, so the second is now the oldest.
    ops.thumbnail(request(&w, "0.jpg", 0))
        .await
        .unwrap()
        .unwrap();
    hours(2);
    ops.thumbnail(request(&w, "3.jpg", 0))
        .await
        .unwrap()
        .unwrap();
    assert!(ops.thumbnail_cache_bytes().unwrap() <= 3_500);
    assert!(paths[0].exists(), "used recently");
    assert!(!paths[1].exists(), "the least recently used went");
    assert!(paths[2].exists());
}

#[tokio::test]
async fn thumbnails_of_a_vault_never_touch_the_disk() {
    let w = World::new();
    let vault =
        w.db.create_vault(&VaultSpec::new(w.a, "Private"), 1)
            .unwrap();
    let unlocked =
        w.db.create_location(&LocationSpec::vault("Private", vault.id), 1)
            .unwrap()
            .id;
    let painter = Arc::new(Painter {
        size: 500,
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());
    let mut request = request(&w, "secret.jpg", 0);
    request.location = unlocked;
    let thumb = w.ops.thumbnail(request.clone()).await.unwrap().unwrap();
    assert_eq!(thumb.path, None);
    assert_eq!(thumb.bytes.as_ref().unwrap().len(), 500);
    assert_eq!(w.ops.thumbnail_cache_bytes().unwrap(), 0);
    let on_disk = std::fs::read_dir(&w.ops.config().thumb_dir)
        .map(Iterator::count)
        .unwrap_or(0);
    assert_eq!(
        on_disk, 0,
        "SPEC §10.8: nothing of a vault is written in the clear"
    );
    // Kept in memory while unlocked; gone when the vault locks.
    w.ops.thumbnail(request.clone()).await.unwrap().unwrap();
    assert_eq!(painter.asked.lock().unwrap().len(), 1);
    w.ops.forget_memory_thumbnails(unlocked);
    w.ops.thumbnail(request).await.unwrap().unwrap();
    assert_eq!(painter.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn files_the_database_does_not_know_are_swept_at_start() {
    let w = World::new();
    let painter = Arc::new(Painter {
        size: 100,
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter);
    let kept = w
        .ops
        .thumbnail(request(&w, "a.jpg", 0))
        .await
        .unwrap()
        .unwrap()
        .path
        .unwrap();
    let orphan = w.ops.config().thumb_dir.join("left-by-a-crash.jpg");
    std::fs::write(&orphan, b"x").unwrap();
    // And one the system purged from under us.
    let purged = w
        .ops
        .thumbnail(request(&w, "b.jpg", 0))
        .await
        .unwrap()
        .unwrap()
        .path
        .unwrap();
    std::fs::remove_file(&purged).unwrap();
    w.ops.sweep_thumbnails().unwrap();
    assert!(kept.exists() && !orphan.exists());
    assert_eq!(w.ops.thumbnail_cache_bytes().unwrap(), 100);
}

/// Whether a request is still without an answer a moment later.
async fn waits(task: &tokio::task::JoinHandle<OpsResult<Option<ferry_ops::Thumbnail>>>) -> bool {
    tokio::time::sleep(Duration::from_millis(40)).await;
    !task.is_finished()
}

#[tokio::test(start_paused = true)]
async fn a_thumbnail_from_the_network_waits_while_held_and_is_made_afterwards() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.thumb_workers = 1);
    w.stores.on_the_network(w.a);
    let painter = Arc::new(Painter {
        size: 10,
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());
    w.ops
        .thumbnail(request(&w, "kept.jpg", 0))
        .await
        .unwrap()
        .unwrap();
    w.ops.hold_remote_thumbnails(true);

    let ask = |request: ThumbRequest| {
        let ops = w.ops.clone();
        tokio::spawn(async move { ops.thumbnail(request).await })
    };
    let held = ask(request(&w, "held.jpg", 9));
    let scrolled_away = ask(request(&w, "gone.jpg", 9));
    assert!(waits(&held).await);
    // One that waits takes no worker from the ones that need no network,
    // however much more it is wanted.
    let mut local = request(&w, "local.jpg", 0);
    local.location = w.b;
    ask(local).await.unwrap().unwrap().unwrap();
    // What is cached is always shown.
    ask(request(&w, "kept.jpg", 0))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(*painter.asked.lock().unwrap(), ["kept.jpg", "local.jpg"]);

    scrolled_away.abort();
    let _ = scrolled_away.await;
    w.ops.hold_remote_thumbnails(false);
    held.await.unwrap().unwrap().expect("made after all");
    assert_eq!(
        *painter.asked.lock().unwrap(),
        ["kept.jpg", "local.jpg", "held.jpg"],
        "asked for once, and nothing for the row that left"
    );
}

#[tokio::test(start_paused = true)]
async fn a_fetch_that_is_running_when_it_is_held_stops_and_starts_again() {
    let w = World::with(SimStore::new(), SimStore::new(), |c| c.thumb_workers = 1);
    w.stores.on_the_network(w.a);
    let painter = Arc::new(Painter {
        size: 10,
        delay: Duration::from_millis(60),
        ..Painter::default()
    });
    w.ops.set_thumbnail_provider(painter.clone());
    let task = tokio::spawn({
        let (ops, request) = (w.ops.clone(), request(&w, "a.jpg", 0));
        async move { ops.thumbnail(request).await }
    });
    tokio::time::sleep(Duration::from_millis(15)).await;
    assert_eq!(painter.asked.lock().unwrap().len(), 1, "it had started");
    w.ops.hold_remote_thumbnails(true);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(painter.finished.load(Ordering::SeqCst), 0, "it was stopped");
    assert!(!task.is_finished(), "and the row still waits");
    w.ops.hold_remote_thumbnails(false);
    task.await.unwrap().unwrap().expect("made");
    assert_eq!(painter.finished.load(Ordering::SeqCst), 1);
    // The one worker is free again.
    w.ops
        .thumbnail(request(&w, "b.jpg", 0))
        .await
        .unwrap()
        .unwrap();
}
