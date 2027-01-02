//! Failures injected at every step of every operation (SPEC §9.2).
//!
//! The method: run the operation once cleanly and count the calls it makes
//! on each store. Then run it again and again from the same start, each
//! time making exactly one call fail (the first, then the second, and so
//! on, on each store, with each kind of failure) and check after every
//! run that **no file's content has been lost**: every byte that was
//! anywhere before is still somewhere. Then clear the fault, resume, and
//! check that the operation finishes as if nothing had happened.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod common;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use common::*;
use ferry_db::{ClashPolicy, TransferState};
use ferry_ops::{Job, ListMode, ListRequest, Ops};
use ferry_store::backend::sim::{Fault, Op, SimStore, When};
use ferry_store::{
    Abilities, Ability, Body, ByteRange, ByteStream, Bytes, ChangeCursor, ChangePage, Entry,
    EntryStream, ProbeReport, Reason, RelPath, Result, Store, Timestamp, Usage, WriteOptions,
    async_trait,
};

/// The contents held anywhere in the two stores, under any name. Ferry's
/// temporary and backup names count: bytes there are not lost, and a
/// resume or the next listing puts them right.
fn contents(w: &World) -> BTreeSet<Bytes> {
    files(&w.sa)
        .into_values()
        .chain(files(&w.sb).into_values())
        .collect()
}

fn leftovers(store: &SimStore) -> Vec<String> {
    files(store)
        .into_keys()
        .filter(|path| path.contains(".~"))
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    /// The call fails and did nothing.
    Fails,
    /// The call fails for good (not a retryable error).
    Refused,
    /// The call did its work and then reported failure: the worst case,
    /// a reply lost on the way back.
    FailsAfter,
    /// The same, and the store asked again by itself: it found nothing
    /// under the old name any more, and says so. Of the renames and
    /// deletes, the one of that number.
    NotFoundAfter,
    /// The same, where its second request met what the first had put
    /// there. Of the writes, copies and renames, the one of that number.
    AlreadyThereAfter,
    /// A transfer dies part-way: three bytes in. On a store without
    /// atomic writes that leaves three bytes in the file.
    DiesMidway,
    /// The store goes away at this call and stays away: this call and
    /// every one after it fails, so nothing can be tidied up either.
    GoesAway,
}

fn fault(kind: Kind, nth: usize) -> Fault {
    let fault = match kind {
        Kind::Fails => Fault::transient(),
        Kind::Refused => Fault::fail(ferry_store::Error::permission("refused")),
        Kind::FailsAfter => Fault::transient().when(When::After),
        Kind::NotFoundAfter => Fault::fail(ferry_store::Error::not_found("no such file"))
            .on([Op::Rename, Op::Delete])
            .when(When::After),
        Kind::AlreadyThereAfter => Fault::fail(
            ferry_store::Error::conflict("already there").with_reason(Reason::AlreadyExists),
        )
        .on([Op::Write, Op::Copy, Op::Rename])
        .when(When::After),
        Kind::DiesMidway => Fault::transient().when(When::Mid(3)),
        Kind::GoesAway => Fault::transient(),
    };
    match kind {
        Kind::GoesAway => fault.skip(nth as u64),
        _ => fault.skip(nth as u64).times(1),
    }
}

struct Case {
    name: &'static str,
    a: Abilities,
    b: Abilities,
}

fn cases() -> Vec<Case> {
    let plain = Abilities::all()
        .without(Ability::AtomicWrites)
        .without(Ability::WriteIfAbsent)
        .without(Ability::WriteIfVersion)
        .without(Ability::ContentHash)
        .without(Ability::Copy);
    vec![
        Case {
            name: "capable stores",
            a: Abilities::all(),
            b: Abilities::all(),
        },
        Case {
            name: "plain stores (temp name then rename, no hashes)",
            a: plain,
            b: plain,
        },
    ]
}

fn seed(w: &World) {
    put(&w.sa, "d/one.txt", "content of one");
    put(&w.sa, "d/sub/two.txt", "content of two, longer");
    put(&w.sa, "d/sub/three.txt", "content of three");
    put(&w.sa, "single.txt", "a single file");
    // Things already at the destination that the operation replaces.
    put(&w.sb, "d/one.txt", "the old one at the destination");
    put(&w.sb, "untouched.txt", "nothing to do with it");
}

type Start = fn(&World) -> Job;

fn start_move(w: &World) -> Job {
    w.ops
        .move_items(
            w.a,
            strings(&["d", "single.txt"]),
            w.b,
            "",
            ClashPolicy::KeepBoth,
        )
        .unwrap()
}

fn start_move_replacing(w: &World) -> Job {
    w.ops
        .move_items(
            w.a,
            strings(&["d", "single.txt"]),
            w.b,
            "",
            ClashPolicy::Replace,
        )
        .unwrap()
}

fn start_copy_replacing(w: &World) -> Job {
    w.ops
        .copy(
            w.a,
            strings(&["d", "single.txt"]),
            w.b,
            "",
            ClashPolicy::Replace,
        )
        .unwrap()
}

fn start_move_within(w: &World) -> Job {
    put(&w.sa, "inside/d/one.txt", "the old one inside");
    w.ops
        .move_items(
            w.a,
            strings(&["d", "single.txt"]),
            w.a,
            "inside",
            ClashPolicy::Replace,
        )
        .unwrap()
}

/// The same, where the folder it goes to is another disk.
fn start_move_to_another_disk(w: &World) -> Job {
    w.sa.mkdir(&RelPath::new("inside").unwrap()).unwrap();
    w.sa.set_other_disk(Some(&RelPath::new("inside").unwrap()));
    start_move_within(w)
}

/// Runs `start` with one fault on each call in turn. `replaces` names the
/// contents the operation is *asked* to destroy (Replace): those may be
/// gone at the end, and only at the end of a finished run.
async fn every_step(name: &str, start: Start, replaces: &[&str]) -> usize {
    let mut runs = 0;
    for case in cases() {
        // The clean run: what it does, and how many calls it takes.
        let world = || {
            let w = World::with(
                SimStore::with_abilities(case.a),
                SimStore::with_abilities(case.b),
                |c| c.files_at_once = 1,
            );
            seed(&w);
            w
        };
        let clean = world();
        let job = start(&clean);
        clean.sa.take_log();
        clean.sb.take_log();
        done(&clean.ops, job.id).await;
        let expected = (files(&clean.sa), files(&clean.sb));
        let calls = (clean.sa.log().len(), clean.sb.log().len());
        assert!(calls.0 + calls.1 > 8, "{name}: {calls:?}");

        for on_a in [true, false] {
            let total = if on_a { calls.0 } else { calls.1 };
            for nth in 0..total {
                for kind in [
                    Kind::Fails,
                    Kind::Refused,
                    Kind::FailsAfter,
                    Kind::NotFoundAfter,
                    Kind::AlreadyThereAfter,
                    Kind::DiesMidway,
                    Kind::GoesAway,
                ] {
                    let w = world();
                    let what = format!(
                        "{name} / {} / call {nth} on {} / {kind:?}",
                        case.name,
                        if on_a { "A" } else { "B" }
                    );
                    let job = start(&w);
                    // `start` only queues: the fault is in place before the
                    // job's first call.
                    let before = contents(&w);
                    (if on_a { &w.sa } else { &w.sb }).inject(fault(kind, nth));
                    let first = settled(&w.ops, job.id).await;
                    runs += 1;

                    // The promise: nothing is lost, whatever state the job
                    // ended in. Only content the user asked to replace may
                    // be missing.
                    let after = contents(&w);
                    for content in &before {
                        let replaced = replaces.iter().any(|r| r.as_bytes() == &content[..]);
                        assert!(
                            after.contains(content) || replaced,
                            "{what}: lost {:?}\nA: {:?}\nB: {:?}\nreport: {:?}",
                            String::from_utf8_lossy(content),
                            files(&w.sa).keys(),
                            files(&w.sb).keys(),
                            w.ops.job_report(job.id),
                        );
                    }
                    // Then: clear the fault, resume until done, and the
                    // result is the clean run's.
                    w.sa.clear_faults();
                    w.sb.clear_faults();
                    finish(&w.ops, &first, &what).await;
                    // A job that is done has left nothing of its own under
                    // a hidden name, and needs no listing to put it right
                    // (SPEC §9.7).
                    assert!(
                        leftovers(&w.sa).is_empty() && leftovers(&w.sb).is_empty(),
                        "{what}: the finished job left {:?} {:?}",
                        leftovers(&w.sa),
                        leftovers(&w.sb)
                    );
                    look_everywhere(&w).await;
                    let got = (files(&w.sa), files(&w.sb));
                    assert_eq!(
                        got.0, expected.0,
                        "{what}: the source side differs after resuming"
                    );
                    assert_eq!(
                        got.1, expected.1,
                        "{what}: the destination differs after resuming"
                    );
                    assert!(
                        leftovers(&w.sa).is_empty() && leftovers(&w.sb).is_empty(),
                        "{what}"
                    );
                }
            }
        }
    }
    runs
}

/// Lists every folder afresh, as the app does when it shows them. A
/// listing is where a backup left by a cut-off replace is put right.
async fn look_everywhere(w: &World) {
    for (location, store) in [(w.a, &w.sa), (w.b, &w.sb)] {
        let mut folders = vec![String::new()];
        folders.extend(
            store
                .tree()
                .into_iter()
                .filter(|(_, item)| item.content.is_none())
                .map(|(path, _)| path.as_str().to_owned()),
        );
        for folder in folders {
            let request = ListRequest::new(location, folder).mode(ListMode::Refresh);
            w.ops.list(request).await.unwrap();
        }
    }
}

async fn finish(ops: &Ops, first: &Job, what: &str) {
    let mut job = first.clone();
    for _ in 0..4 {
        if job.state == TransferState::Done {
            return;
        }
        assert!(job.can_resume(), "{what}: {job:?}");
        ops.resume(job.id).unwrap();
        job = settled(ops, job.id).await;
    }
    panic!(
        "{what}: never finished: {job:?}\n{:?}",
        ops.job_report(job.id)
    );
}

#[tokio::test]
async fn a_move_across_stores_interrupted_at_any_call_loses_nothing() {
    let runs = every_step("move, keep both", start_move, &[]).await;
    println!("move across stores, keep both: {runs} interrupted runs");
}

#[tokio::test]
async fn a_replacing_move_interrupted_at_any_call_loses_nothing() {
    let runs = every_step(
        "move, replace",
        start_move_replacing,
        &["the old one at the destination"],
    )
    .await;
    println!("move across stores, replace: {runs} interrupted runs");
}

#[tokio::test]
async fn a_replacing_copy_interrupted_at_any_call_loses_nothing() {
    let runs = every_step(
        "copy, replace",
        start_copy_replacing,
        &["the old one at the destination"],
    )
    .await;
    println!("copy across stores, replace: {runs} interrupted runs");
}

#[tokio::test]
async fn a_move_within_one_store_interrupted_at_any_call_loses_nothing() {
    let runs = every_step(
        "move within a store, merging",
        start_move_within,
        &["the old one inside"],
    )
    .await;
    println!("move within one store: {runs} interrupted runs");
}

#[tokio::test]
async fn a_move_to_another_disk_interrupted_at_any_call_loses_nothing() {
    let runs = every_step(
        "move to another disk of one store",
        start_move_to_another_disk,
        &["the old one inside"],
    )
    .await;
    println!("move to another disk of one store: {runs} interrupted runs");
}

/// A store that, at every delete, records whether another store already
/// holds the content being deleted under a real name.
#[derive(Debug)]
struct Watched {
    inner: SimStore,
    other: SimStore,
    seen: Arc<Mutex<Vec<(String, bool)>>>,
}

#[async_trait]
impl Store for Watched {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.list(dir).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.walk(dir).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.inner.read(path, range).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.inner.write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.inner.create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        if let Some(content) = self.inner.get(path) {
            let held = self
                .other
                .files()
                .into_iter()
                .any(|(path, bytes)| !path.contains(".~") && bytes == content);
            self.seen
                .lock()
                .unwrap()
                .push((path.as_str().to_owned(), held));
        }
        self.inner.delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.inner.rename(from, to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        self.inner.copy(from, to).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.inner.set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.inner.changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        self.inner.usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        self.inner.probe().await
    }
}

/// The strict form of the promise for a move, checked at every moment and
/// not only at the end: a source file is never deleted before the
/// destination holds its bytes under its real name.
#[tokio::test]
async fn a_source_is_never_deleted_before_its_copy_is_in_place() {
    for case in cases() {
        let w = World::with(
            SimStore::with_abilities(case.a),
            SimStore::with_abilities(case.b),
            |_| {},
        );
        seed(&w);
        let seen = Arc::new(Mutex::new(Vec::new()));
        w.stores.insert(
            w.a,
            Arc::new(Watched {
                inner: w.sa.clone(),
                other: w.sb.clone(),
                seen: seen.clone(),
            }) as Arc<dyn Store>,
        );
        let job = start_move(&w);
        done(&w.ops, job.id).await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 4, "{}", case.name);
        assert!(
            seen.iter().all(|(_, held)| *held),
            "{}: {seen:?}",
            case.name
        );
    }
}
