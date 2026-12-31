//! The engine against a reference model, and against itself reversed.
//!
//! The model is SPEC §6.2's table written a second time, as plainly as
//! it can be: whole files compared by content, and by whether it is still
//! the same file, no times, no versions, no journal. After every run of a generated history, the stores must hold
//! exactly what the model says they hold, and each side's trash must
//! have gained exactly what the model says was replaced or deleted.
//!
//! The model and the engine share nothing but the table they were both
//! written from.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{Setup, World, is_internal, p};
use ferry_db::{ConflictRule, RunResult, SyncMode};
use ferry_engine::RunOptions;
use ferry_store::backend::sim::SimStore;
use ferry_store::{Bytes, Store};

type Files = BTreeMap<String, Bytes>;
type Ids = BTreeMap<String, u64>;

#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x1234_5678_9ABC_DEF0)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const POOL: &[&str] = &[
    "a.txt",
    "b.txt",
    "c.md",
    "notes.txt",
    "d1/a.txt",
    "d1/b.txt",
    "d1/sub/c.txt",
    "d2/e.bin",
    "d2/deep/er/g.txt",
    "photos/one.jpg",
    "photos/two.jpg",
];

fn user_files(store: &SimStore) -> Files {
    store
        .files()
        .into_iter()
        .filter(|(path, _)| !is_internal(path))
        .collect()
}

fn trash(store: &SimStore) -> Vec<Bytes> {
    let mut out: Vec<Bytes> = store
        .files()
        .into_iter()
        .filter(|(path, _)| path.starts_with(".sync-trash/"))
        .map(|(_, content)| content)
        .collect();
    out.sort();
    out
}

/// A conflict copy's name without its side and time:
/// `notes (conflict, Phone, 2026-12-22 14.32).md` becomes
/// `notes (conflict).md`.
fn plain(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    // A conflict copy can itself be in conflict, and is then named twice.
    while let Some(at) = rest.find(" (conflict, ") {
        let Some(end) = rest[at..].find(')') else {
            break;
        };
        out.push_str(&rest[..at]);
        out.push_str(" (conflict)");
        rest = &rest[at + end + 1..];
    }
    out.push_str(rest);
    out
}

fn plainly(files: &Files) -> Vec<(String, Bytes)> {
    let mut out: Vec<(String, Bytes)> = files
        .iter()
        .map(|(path, content)| (plain(path), content.clone()))
        .collect();
    out.sort();
    out
}

fn conflict_name(path: &str) -> String {
    let (dir, name) = match path.rfind('/') {
        Some(at) => (&path[..=at], &path[at + 1..]),
        None => ("", path),
    };
    let (stem, ext) = match name.rfind('.') {
        Some(at) if at > 0 => (&name[..at], &name[at..]),
        _ => (name, ""),
    };
    format!("{dir}{stem} (conflict){ext}")
}

// ---- the reference model ----------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Absent,
    New,
    Unchanged,
    Changed,
    Deleted,
}

/// What the model remembers of a target file that an add-only sync left
/// as the user had it: content no file in a history has.
fn not_ferrys() -> Bytes {
    Bytes::from_static(b"\0not ferry's\0")
}

/// `other` says that another file has taken the place of the synced one.
/// A file moved there counts as changed even if it holds the same bytes:
/// its version is another (SPEC §6.20, 1).
fn st(now: Option<&Bytes>, was: Option<&Bytes>, other: bool) -> St {
    match (now, was) {
        (None, None) => St::Absent,
        (Some(_), None) => St::New,
        (None, Some(_)) => St::Deleted,
        (Some(a), Some(b)) if a == b && !other => St::Unchanged,
        (Some(_), Some(_)) => St::Changed,
    }
}

/// What the model says a run leaves behind.
#[derive(Debug, Default)]
struct Expect {
    hub: Files,
    target: Files,
    /// Conflict copies, under their plain names.
    hub_copies: Vec<(String, Bytes)>,
    target_copies: Vec<(String, Bytes)>,
    hub_trash: Vec<Bytes>,
    target_trash: Vec<Bytes>,
}

/// The last state both sides were in sync at, by path: the snapshot.
#[derive(Debug, Default)]
struct Model {
    synced: BTreeMap<String, (Bytes, Bytes)>,
    /// Which files those were, hub's and target's, by the store's own
    /// identity: what tells two files with the same bytes apart.
    files: BTreeMap<String, (Option<u64>, Option<u64>)>,
    /// The paths the last run synced, whose files are still to be learned.
    fresh: BTreeSet<String>,
    first: bool,
}

fn identities(store: &SimStore) -> Ids {
    store
        .tree()
        .into_iter()
        .map(|(path, item)| (path.as_str().to_owned(), item.id))
        .collect()
}

impl Model {
    fn run(
        &mut self,
        (hub, hub_ids): (&Files, &Ids),
        (target, target_ids): (&Files, &Ids),
        mode: SyncMode,
        rule: ConflictRule,
    ) -> Expect {
        if self.first {
            // SPEC §6.10: no trustworthy snapshot.
            self.synced.clear();
        }
        let mut out = Expect {
            hub: hub.clone(),
            target: target.clone(),
            ..Expect::default()
        };
        let keys: BTreeSet<&String> = hub
            .keys()
            .chain(target.keys())
            .chain(self.synced.keys())
            .collect();
        // What this run syncs, and what it forgets.
        let mut synced: BTreeMap<String, (Bytes, Bytes)> = BTreeMap::new();
        let mut forgotten: BTreeSet<String> = BTreeSet::new();
        for key in keys {
            let (h, t) = (hub.get(key), target.get(key));
            let was = self.synced.get(key);
            let file = self.files.get(key).copied().unwrap_or_default();
            let other = |now: Option<&u64>, was: Option<u64>| was.is_some() && now != was.as_ref();
            let hs = st(h, was.map(|w| &w.0), other(hub_ids.get(key), file.0));
            let ts = st(t, was.map(|w| &w.1), other(target_ids.get(key), file.1));

            // The handful of things a row of the table can ask for.
            let to_target = |out: &mut Expect, synced: &mut BTreeMap<String, (Bytes, Bytes)>| {
                let h = h.unwrap().clone();
                if let Some(old) = t {
                    out.target_trash.push(old.clone());
                }
                out.target.insert(key.clone(), h.clone());
                synced.insert(key.clone(), (h.clone(), h));
            };
            let to_hub = |out: &mut Expect, synced: &mut BTreeMap<String, (Bytes, Bytes)>| {
                let t = t.unwrap().clone();
                if let Some(old) = h {
                    out.hub_trash.push(old.clone());
                }
                out.hub.insert(key.clone(), t.clone());
                synced.insert(key.clone(), (t.clone(), t));
            };
            let same = h.is_some() && h == t;
            let both_new_or_changed =
                matches!((hs, ts), (St::New, St::New) | (St::Changed, St::Changed));

            if (hs, ts) == (St::Unchanged, St::Unchanged) || (hs, ts) == (St::Absent, St::Absent) {
                continue;
            }
            if (hs, ts) == (St::Deleted, St::Deleted) {
                forgotten.insert(key.clone());
                continue;
            }
            // One side only looks changed, and both hold the same (SPEC
            // §6.20, 3).
            let only_looks_changed = matches!(
                (hs, ts),
                (St::Changed, St::Unchanged) | (St::Unchanged, St::Changed)
            );
            if (both_new_or_changed || only_looks_changed) && same {
                // Row 6: record, copy nothing.
                synced.insert(key.clone(), (h.unwrap().clone(), t.unwrap().clone()));
                continue;
            }
            match mode {
                SyncMode::TwoWay => match (hs, ts) {
                    (St::New, St::Absent) | (St::Changed, St::Unchanged | St::Deleted) => {
                        to_target(&mut out, &mut synced);
                    }
                    (St::Absent, St::New) | (St::Unchanged | St::Deleted, St::Changed) => {
                        to_hub(&mut out, &mut synced);
                    }
                    (St::Deleted, St::Unchanged) => {
                        out.target_trash.push(t.unwrap().clone());
                        out.target.remove(key);
                        forgotten.insert(key.clone());
                    }
                    (St::Unchanged, St::Deleted) => {
                        out.hub_trash.push(h.unwrap().clone());
                        out.hub.remove(key);
                        forgotten.insert(key.clone());
                    }
                    _ => match rule {
                        ConflictRule::HubWins => to_target(&mut out, &mut synced),
                        ConflictRule::TargetWins => to_hub(&mut out, &mut synced),
                        _ => {
                            // Keep both: the hub's keeps its name, the
                            // target's is renamed beside it, on both sides.
                            let (h, t) = (h.unwrap().clone(), t.unwrap().clone());
                            out.target.insert(key.clone(), h.clone());
                            synced.insert(key.clone(), (h.clone(), h));
                            out.hub_copies.push((conflict_name(key), t.clone()));
                            out.target_copies.push((conflict_name(key), t));
                        }
                    },
                },
                SyncMode::Mirror => match (hs, ts) {
                    (St::New, St::Absent)
                    | (St::Changed, _)
                    | (St::Unchanged, St::Changed | St::Deleted) => {
                        to_target(&mut out, &mut synced);
                    }
                    (St::Deleted, St::Unchanged) => {
                        out.target_trash.push(t.unwrap().clone());
                        out.target.remove(key);
                        forgotten.insert(key.clone());
                    }
                    // A file Ferry never put there, or one changed where
                    // the hub's is gone: kept, and a conflict raised.
                    _ => {}
                },
                SyncMode::AddOnly => match (hs, ts) {
                    (St::New, St::Absent)
                    | (St::Changed, St::Unchanged | St::Deleted)
                    | (St::Unchanged, St::Deleted) => to_target(&mut out, &mut synced),
                    (St::Deleted, _) => {
                        // Leave it; forget the path.
                        forgotten.insert(key.clone());
                    }
                    (St::Absent, St::New) | (St::Unchanged, St::Changed) => {}
                    _ => match rule {
                        ConflictRule::HubWins => to_target(&mut out, &mut synced),
                        ConflictRule::TargetWins => {
                            // Nothing flows back (P5); both stay as they
                            // are. The target's file is its own, not
                            // Ferry's: it is remembered as nothing that
                            // any file could match.
                            synced.insert(key.clone(), (h.unwrap().clone(), not_ferrys()));
                        }
                        _ => {
                            let (h, t) = (h.unwrap().clone(), t.unwrap().clone());
                            out.target.insert(key.clone(), h.clone());
                            synced.insert(key.clone(), (h.clone(), h));
                            out.target_copies.push((conflict_name(key), t));
                        }
                    },
                },
            }
        }
        self.synced.retain(|key, _| !forgotten.contains(key));
        self.fresh = synced.keys().cloned().collect();
        self.synced.extend(synced);
        self.first = false;
        out.hub_trash.sort();
        out.target_trash.sort();
        out
    }

    /// Learns the real names the conflict copies were given.
    fn adopt_copies(&mut self, hub: &Files, target: &Files) {
        for (path, content) in target {
            if path.contains(" (conflict, ")
                && !self.synced.contains_key(path)
                && hub.get(path) == Some(content)
            {
                self.synced
                    .insert(path.clone(), (content.clone(), content.clone()));
                self.fresh.insert(path.clone());
            }
        }
    }

    /// Learns which files the run left at the paths it synced.
    fn learn_files(&mut self, hub: &Ids, target: &Ids) {
        for path in std::mem::take(&mut self.fresh) {
            let now = (hub.get(&path).copied(), target.get(&path).copied());
            self.files.insert(path, now);
        }
    }
}

fn gained(before: &[Bytes], after: &[Bytes]) -> Vec<Bytes> {
    let mut left: Vec<Bytes> = before.to_vec();
    let mut out = Vec::new();
    for content in after {
        match left.iter().position(|b| b == content) {
            Some(at) => {
                left.swap_remove(at);
            }
            None => out.push(content.clone()),
        }
    }
    out.sort();
    out
}

struct Edits {
    seed: u64,
    counter: u64,
}

impl Edits {
    fn content(&mut self, rng: &mut Rng) -> Vec<u8> {
        self.counter += 1;
        format!(
            "{}:{}:{}",
            self.seed,
            self.counter,
            "x".repeat(1 + rng.below(9))
        )
        .into_bytes()
    }

    async fn one(&mut self, store: &SimStore, rng: &mut Rng) {
        let have: Vec<String> = user_files(store).into_keys().collect();
        match rng.below(10) {
            0..=4 => {
                let content = self.content(rng);
                let _ = store.put(&p(rng.pick(POOL)), content);
            }
            5..=6 => {
                if !have.is_empty() {
                    store.remove(&p(rng.pick(&have)));
                }
            }
            7..=8 => {
                let to = p(rng.pick(POOL));
                if !have.is_empty() && !store.tree().contains_key(&to) {
                    if let Some(parent) = to.parent().filter(|d| !d.is_root()) {
                        let _ = store.mkdir(&parent);
                    }
                    let _ = store.rename(&p(rng.pick(&have)), &to).await;
                }
            }
            _ => {
                if !have.is_empty() {
                    let content = self.content(rng);
                    let _ = store.put(&p(rng.pick(&have)), content);
                }
            }
        }
    }
}

async fn against_the_model(seed: u64) -> (u64, u64) {
    let mut rng = Rng::new(seed);
    let mode = *rng.pick(&[SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly]);
    let rule = *rng.pick(&[
        ConflictRule::KeepBoth,
        ConflictRule::HubWins,
        ConflictRule::TargetWins,
    ]);
    let w = Setup::new(mode).rule(rule).build();
    // The two clocks never agree (see tests/scenarios.rs).
    w.target().advance_clock(10_002_500);
    let mut model = Model {
        first: true,
        ..Model::default()
    };
    let mut edits = Edits { seed, counter: 0 };
    let rounds = 3 + rng.below(5);
    let (mut runs, mut conflicts) = (0, 0);
    for round in 0..rounds {
        w.set_clock(common::T0 + 3_600_000 * (round as i64 + 1));
        if round > 0 && rng.chance(10) {
            w.engine.reset_sync(w.sync).unwrap();
            model.first = true;
        }
        for store in [&w.hub, w.target()] {
            store.advance_clock(600_000);
            let n = if round == 0 {
                3 + rng.below(6)
            } else {
                rng.below(5)
            };
            for _ in 0..n {
                edits.one(store, &mut rng).await;
            }
        }
        if rng.chance(20) {
            // The same edit on both sides.
            let path = p(rng.pick(POOL));
            let content = edits.content(&mut rng);
            let _ = w.hub.put(&path, content.clone());
            let _ = w.target().put(&path, content);
        }

        let (hub_before, target_before) = (user_files(&w.hub), user_files(w.target()));
        let (hub_trash, target_trash) = (trash(&w.hub), trash(w.target()));
        let was_first = model.first;
        let was = model.synced.clone();
        let expect = model.run(
            (&hub_before, &identities(&w.hub)),
            (&target_before, &identities(w.target())),
            mode,
            rule,
        );
        let report = w
            .engine
            .run(w.sync, RunOptions::manual().approve_everything())
            .await
            .unwrap();
        runs += 1;
        conflicts += report.pairs[0].conflicts;
        let context = format!(
            "seed {seed} round {round} ({mode:?}, {rule:?}, first run: {was_first})\n\
             replay: make test-scenarios ONLY={seed}\n\
             hub before: {hub_before:?}\ntarget before: {target_before:?}\n\
             the model's snapshot before: {was:?}\nreport: {report:?}"
        );
        assert!(
            matches!(
                report.run.result,
                Some(RunResult::Done | RunResult::DoneWithIssues)
            ),
            "{context}"
        );

        let (hub_after, target_after) = (user_files(&w.hub), user_files(w.target()));
        let want = |files: &Files, copies: &[(String, Bytes)]| {
            let mut all = plainly(files);
            all.extend(
                copies
                    .iter()
                    .map(|(path, content)| (plain(path), content.clone())),
            );
            all.sort();
            all
        };
        assert_eq!(
            plainly(&hub_after),
            want(&expect.hub, &expect.hub_copies),
            "the hub is not what the model says\n{context}"
        );
        assert_eq!(
            plainly(&target_after),
            want(&expect.target, &expect.target_copies),
            "the target is not what the model says\n{context}"
        );
        // A rename that was followed moves the file where the model
        // deletes and copies; the files agree, the trash does not.
        if report.run.counts.renamed == 0 {
            assert_eq!(
                gained(&hub_trash, &trash(&w.hub)),
                expect.hub_trash,
                "the hub's trash did not gain what the model says\n{context}"
            );
            assert_eq!(
                gained(&target_trash, &trash(w.target())),
                expect.target_trash,
                "the target's trash did not gain what the model says\n{context}"
            );
        }
        model.adopt_copies(&hub_after, &target_after);
        model.learn_files(&identities(&w.hub), &identities(w.target()));

        // P3, here too.
        let again = w
            .engine
            .run(w.sync, RunOptions::manual().approve_everything())
            .await
            .unwrap();
        assert_eq!(
            again.pairs[0].summary.changes, 0,
            "P3\n{context}\nagain: {again:?}"
        );
        assert_eq!(user_files(&w.hub), hub_after, "P3\n{context}");
        assert_eq!(user_files(w.target()), target_after, "P3\n{context}");
    }
    (runs, conflicts)
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// Every run of every generated history leaves exactly what SPEC §6.2's
/// table, written a second time, says it leaves.
#[test]
fn the_engine_agrees_with_the_reference_model() {
    let rt = runtime();
    let (base, count) = match env_u64("FERRY_SCENARIO_SEED") {
        Some(seed) => (seed, 1),
        None => (
            env_u64("FERRY_SCENARIO_BASE").unwrap_or(1),
            env_u64("FERRY_MODEL_COUNT").unwrap_or(400),
        ),
    };
    let (mut runs, mut conflicts) = (0, 0);
    for seed in base..base + count {
        let (r, c) = rt.block_on(against_the_model(seed));
        runs += r;
        conflicts += c;
    }
    println!("model: {count} seeds from {base}, {runs} runs compared, {conflicts} conflicts");
}

/// Two files with the same bytes changed places on the target of an
/// add-only sync, and the hub's file was edited: the target's is another
/// file than the one synced, so both changed, and it is kept. The nightly
/// run of 2026-12-31 found that the model could not tell them apart.
#[test]
fn a_file_with_the_same_bytes_is_still_another_file() {
    runtime().block_on(against_the_model(1_798_717_051));
}

// ---- symmetry -----------------------------------------------------------------

/// A two-way sync does not care which folder is called the hub: the same
/// edits to the same two folders end the same way with the names swapped.
/// Where both sides changed one file, the copies are named differently
/// (the hub's keeps its name) but the same contents survive.
async fn symmetric(seed: u64) -> u64 {
    let mut rng = Rng::new(seed ^ 0x5151);
    // World x: A is the hub. World y: B is the hub.
    let x: World = Setup::new(SyncMode::TwoWay).build();
    let y: World = Setup::new(SyncMode::TwoWay).build();
    x.target().advance_clock(10_002_500);
    y.target().advance_clock(10_002_500);
    let a = [&x.hub, y.target()];
    let b = [x.target(), &y.hub];
    let mut counter = 0_u64;
    let mut clean_rounds = 0;
    for round in 0..(3 + rng.below(4)) {
        x.set_clock(common::T0 + 3_600_000 * (round as i64 + 1));
        y.set_clock(common::T0 + 3_600_000 * (round as i64 + 1));
        for store in a.iter().chain(&b) {
            store.advance_clock(600_000);
        }
        // Each path is edited on one side at most, unless a conflict is
        // wanted.
        let want_conflict = rng.chance(25);
        let mut touched: BTreeSet<&str> = BTreeSet::new();
        for _ in 0..(1 + rng.below(6)) {
            let path = *rng.pick(POOL);
            if !touched.insert(path) && !want_conflict {
                continue;
            }
            let side = if rng.chance(50) { &a } else { &b };
            counter += 1;
            let content = format!("{seed}:{counter}:{}", "y".repeat(1 + rng.below(7))).into_bytes();
            let delete = rng.chance(25);
            for store in side {
                if delete {
                    store.remove(&p(path));
                } else {
                    let _ = store.put(&p(path), content.clone());
                }
            }
        }
        let options = || RunOptions::manual().approve_everything();
        let rx = x.engine.run(x.sync, options()).await.unwrap();
        let ry = y.engine.run(y.sync, options()).await.unwrap();
        let contents = |store: &SimStore| -> Vec<Bytes> {
            let mut all: Vec<Bytes> = user_files(store).into_values().collect();
            all.sort();
            all
        };
        let context = format!(
            "seed {seed} round {round}\nreplay: make test-scenarios ONLY={seed}\nx: {rx:?}\ny: {ry:?}"
        );
        // Either way round, both folders end up the same.
        assert_eq!(
            user_files(&x.hub),
            user_files(x.target()),
            "x converged\n{context}"
        );
        assert_eq!(
            user_files(&y.hub),
            user_files(y.target()),
            "y converged\n{context}"
        );
        // The same contents survive, whoever is hub.
        assert_eq!(contents(&x.hub), contents(&y.hub), "contents\n{context}");
        if rx.pairs[0].conflicts > 0 || ry.pairs[0].conflicts > 0 {
            assert_eq!(rx.pairs[0].conflicts, ry.pairs[0].conflicts, "{context}");
            // The hub's file keeps the name and the target's is renamed,
            // so from here on the two worlds hold different files under
            // one name and later edits replace different things. The
            // comparison ends here.
            break;
        }
        // And under the same names.
        assert_eq!(user_files(&x.hub), user_files(&y.hub), "names\n{context}");
        clean_rounds += 1;
    }
    clean_rounds
}

#[test]
fn a_two_way_sync_is_symmetric() {
    let rt = runtime();
    let only = env_u64("FERRY_SCENARIO_SEED");
    let base = only.unwrap_or_else(|| env_u64("FERRY_SCENARIO_BASE").unwrap_or(1));
    let count = if only.is_some() {
        1
    } else {
        env_u64("FERRY_MODEL_COUNT").unwrap_or(200)
    };
    let mut clean = 0;
    for seed in base..base + count {
        clean += rt.block_on(symmetric(seed));
    }
    println!("symmetry: {count} seeds, {clean} rounds without a conflict compared name for name");
    assert!(clean > 0 || only.is_some());
}
