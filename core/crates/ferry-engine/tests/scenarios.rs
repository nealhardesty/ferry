//! Generated histories, and the nine promises of SPEC §7 after every run.
//!
//! A scenario is everything that follows from one seed: a sync's mode and
//! conflict rule, what each store can do, a tree of files, and several
//! rounds of edits on every side, each followed by a run. After **every**
//! run, finished or cut short, the promises are checked against the
//! stores themselves, not against anything the engine reports.
//!
//! A failure prints its seed. `make test-scenarios ONLY=<n>` plays that
//! one history again, exactly.
//!
//! | Variable | Meaning |
//! |---|---|
//! | `FERRY_SCENARIO_SEED` | Play this one seed, cut at every store call (`make test-scenarios ONLY=n`) |
//! | `FERRY_SCENARIO_COUNT` | How many seeds (default 60) |
//! | `FERRY_SCENARIO_BASE` | The first seed (default 1; `make test-scenarios SEED=n`) |
//! | `FERRY_SCENARIO_SECONDS` | Keep going for this long instead of a count |
//! | `FERRY_SCENARIO_CUT` | With a seed: play one cut, not all (`crash:57:after`, `crash:57:before`, `outage:1:12`, `lost:1:write:0:silence:once`) |
//! | `FERRY_SCENARIO_ITEMS` | With a seed: print every item of every run, not only those that did not finish |

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use common::{Setup, World, is_internal, p};
use ferry_db::{ConflictRule, ExclusionId, RunResult, SyncMode};
use ferry_engine::plan::key_of;
use ferry_engine::trigger::Environment;
use ferry_engine::{RunOptions, RunReport, SkipRow};
use ferry_store::backend::sim::{Fault, Op, SimItem, SimStore, When};
use ferry_store::{
    Abilities, Ability, Bytes, EntryKind, Error as StoreError, Reason as StoreReason, RelPath,
    Store,
};

// ---- a small generator ------------------------------------------------------

/// SplitMix64: small, fast, and the same on every machine.
#[derive(Clone, Debug)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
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
    "d1/sub/d.txt",
    "d2/e.bin",
    "d2/f.bin",
    "d2/deep/er/g.txt",
    "Docs/r.txt",
    "docs/s.txt",
    "caf\u{e9}.txt",
    "x.log",
    "d1/y.log",
    "skipdir/z.txt",
    "d2/.DS_Store",
    "thing",
    "thing/inner.txt",
];
const FOLDERS: &[&str] = &["d1", "d1/sub", "d2", "big", "thing", "Docs", "d2/deep"];
const EMPTY_FOLDERS: &[&str] = &["empty1", "d1/empty2", "d2/hollow"];
const EXCLUDABLE: &[(&str, bool)] = &[
    ("d1", true),
    ("d2", true),
    ("notes.txt", false),
    ("d1/sub", true),
    ("big", true),
];
const FILTER: &str = "*.log\nskipdir/\n";

/// Folders a `.syncignore` is put in. `` is the side's top.
const IGNORABLE: &[&str] = &[
    "d1", "d1", "d1/sub", "d2", "d2/deep", "big", "thing", "Docs", "docs", "",
];
/// What the files say that leave out part of their folder. Only the forms
/// [`Rules`] understands: it is written apart from the engine's matcher.
const PARTIAL: &[&str] = &[
    "a.txt\n",
    "# mine\n*.txt\n!b.txt\n",
    "sub/\n",
    "!*.log\n",
    "*.log\n.syncignore\n",
    "*\n!a.txt\n",
    "nothing-here\n",
];
/// What the files say that leave out everything.
const WHOLE: &[&str] = &["*\n", "# why\n*", "a.txt\n**\n"];
/// What cannot be read as a list of patterns.
const UNREADABLE: &[&[u8]] = &[b"\xFF\xFE*\0\n\0", b"caf\xE9\n", b"*\n\0"];

/// What the `.syncignore` files of one pair leave out (SPEC §6.14), worked
/// out from the two stores alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Rules {
    fold: bool,
    filter: bool,
    /// Each file: 0 for the hub's side and 1 for the target's, its folder's
    /// key, and its lines, or `None` when it cannot be read.
    files: Vec<(usize, String, Option<Vec<String>>)>,
    /// Skipped folders that are gone from the side whose file skipped them.
    gone: Vec<String>,
}

fn above(key: &str) -> &str {
    key.rfind('/').map_or("", |at| &key[..at])
}

fn everything(lines: &[String]) -> bool {
    lines
        .iter()
        .rev()
        .take_while(|line| !line.starts_with('!'))
        .any(|line| line == "*" || line == "**")
}

impl Rules {
    fn of(hub: &View, target: &View, fold: bool, filter: bool, skips: &[SkipRow]) -> Self {
        let key = |path: &RelPath| key_of(path, !fold);
        let mut files = Vec::new();
        for (side, view) in [hub, target].into_iter().enumerate() {
            for (path, item) in &view.tree {
                if item.kind == EntryKind::File && path.name() == ".syncignore" {
                    let bytes = item.content.clone().unwrap_or_default();
                    let lines = std::str::from_utf8(&bytes)
                        .ok()
                        .filter(|text| !text.contains('\0'))
                        .map(|text| {
                            text.lines()
                                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                                .map(str::to_owned)
                                .collect()
                        });
                    files.push((side, above(&key(path)).to_owned(), lines));
                }
            }
        }
        let has = |view: &View, folder: &str| {
            view.tree
                .iter()
                .find(|(path, _)| key(path) == folder)
                .map(|(_, item)| item.kind)
        };
        let gone = skips
            .iter()
            .filter_map(|row| {
                let folder = key(&p(&row.path));
                let (mine, other) = match row.side {
                    ferry_db::Side::Hub => (hub, target),
                    ferry_db::Side::Target => (target, hub),
                };
                (has(mine, &folder).is_none() && has(other, &folder) == Some(EntryKind::Folder))
                    .then_some(folder)
            })
            .collect();
        Self {
            fold,
            filter,
            files,
            gone,
        }
    }

    /// What one file's lines say of a path below its folder.
    fn line_says(lines: &[String], path: &str, is_dir: bool) -> Option<bool> {
        let name = path.rsplit('/').next().unwrap();
        lines.iter().rev().find_map(|line| {
            let (says, glob) = match line.strip_prefix('!') {
                Some(rest) => (false, rest),
                None => (true, line.as_str()),
            };
            let (glob, dir_only) = match glob.strip_suffix('/') {
                Some(rest) => (rest, true),
                None => (glob, false),
            };
            let matches = match glob {
                "*" | "**" => true,
                _ => match glob.strip_prefix('*') {
                    Some(ending) => name.ends_with(ending),
                    None => name == glob,
                },
            };
            (matches && (is_dir || !dir_only)).then_some(says)
        })
    }

    /// Whether a path is left alone by this pair.
    fn out(&self, path: &str, is_dir: bool) -> bool {
        let path = key_of(&p(path), !self.fold);
        let mut ends: Vec<usize> = path.match_indices('/').map(|(at, _)| at).collect();
        ends.push(path.len());
        if self
            .files
            .iter()
            .any(|(_, dir, lines)| dir.is_empty() && lines.is_none())
        {
            return true;
        }
        ends.into_iter().any(|end| {
            let node = &path[..end];
            let is_dir = is_dir || end < path.len();
            if self.gone.iter().any(|gone| gone == node)
                || self.files.iter().any(|(_, dir, lines)| {
                    dir == node && lines.as_ref().is_none_or(|lines| everything(lines))
                })
            {
                return true;
            }
            let mut said = None;
            for side in 0..2 {
                let mut at = above(node);
                let says = loop {
                    let rest = node[at.len()..].trim_start_matches('/');
                    let here: Vec<bool> = self
                        .files
                        .iter()
                        .filter(|(of, dir, _)| *of == side && dir == at)
                        .filter_map(|(_, _, lines)| {
                            Self::line_says(lines.as_deref().unwrap_or(&[]), rest, is_dir)
                        })
                        .collect();
                    if !here.is_empty() {
                        break Some(here.contains(&true));
                    }
                    if at.is_empty() {
                        break None;
                    }
                    at = above(at);
                };
                match says {
                    Some(true) => return true,
                    Some(false) => said = Some(false),
                    None => {}
                }
            }
            if said == Some(false) {
                return false;
            }
            let name = node.rsplit('/').next().unwrap();
            name == ".DS_Store"
                || name == ".ds_store"
                || (self.filter && (name.ends_with(".log") || (name == "skipdir" && is_dir)))
        })
    }
}

/// What one seed decides before anything happens.
#[derive(Clone, Debug)]
struct Shape {
    seed: u64,
    mode: SyncMode,
    rule: ConflictRule,
    hub: Abilities,
    targets: Vec<Abilities>,
    filter: bool,
    rounds: usize,
    /// Every third seed: the locations are remote ones, so a side whose
    /// store has a change feed is scanned from it (SPEC §6.23), and every
    /// promise is checked with that in play. Decided from the seed alone,
    /// so the other seeds play exactly as they did before this existed.
    remote: bool,
    /// Every fifth seed: the sync is set to review its first run
    /// (SPEC §6.10), so every first run must stop and ask, as all did
    /// before a safe one was let through. Decided from the seed alone.
    review: bool,
    /// Half the seeds: `.syncignore` files come and go in folders on every
    /// side (SPEC §6.14). Decided from the seed alone, so that the other
    /// seeds, those in [`ONCE_FAILED`] among them, play as they did.
    skips: bool,
    /// The folder that is another disk. From the seed alone as well.
    other_disk: Option<&'static str>,
}

fn abilities(rng: &mut Rng) -> Abilities {
    let mut a = Abilities::all();
    if rng.chance(45) {
        // Half the stores are plain: everything a good server does.
        return a;
    }
    for (ability, percent) in [
        (Ability::AtomicWrites, 45),
        (Ability::ContentHash, 45),
        (Ability::StableIds, 45),
        (Ability::VersionTags, 45),
        (Ability::Rename, 20),
        (Ability::Copy, 40),
        (Ability::SetModified, 35),
        (Ability::WriteIfAbsent, 50),
        (Ability::WriteIfVersion, 50),
        (Ability::EmptyFolders, 30),
        (Ability::CaseSensitive, 15),
        (Ability::Usage, 30),
    ] {
        if rng.chance(percent) {
            a = a.without(ability);
        }
    }
    a
}

impl Shape {
    fn of(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mode = *rng.pick(&[
            SyncMode::TwoWay,
            SyncMode::TwoWay,
            SyncMode::TwoWay,
            SyncMode::Mirror,
            SyncMode::AddOnly,
        ]);
        let rule = *rng.pick(&[
            ConflictRule::KeepBoth,
            ConflictRule::KeepBoth,
            ConflictRule::NewestWins,
            ConflictRule::HubWins,
            ConflictRule::TargetWins,
        ]);
        let hub = abilities(&mut rng);
        let n = match rng.below(10) {
            0..=6 => 1,
            7..=8 => 2,
            _ => 3,
        };
        let targets = (0..n).map(|_| abilities(&mut rng)).collect();
        Self {
            seed,
            mode,
            rule,
            hub,
            targets,
            filter: rng.chance(50),
            rounds: 3 + rng.below(4),
            remote: seed.is_multiple_of(3),
            review: seed % 5 == 4,
            skips: matches!(seed % 4, 0 | 3),
            other_disk: match seed % 10 {
                2 => Some("d2"),
                7 => Some("d1/sub"),
                _ => None,
            },
        }
    }
}

// ---- how a run is cut short ---------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cut {
    /// Store `side` (0 is the hub) stops answering after this many calls.
    Outage { side: usize, calls: u64 },
    /// The app is killed at this store call; `after` says whether the call
    /// took effect first.
    Crash { calls: i64, after: bool },
    /// A store does what it is asked and says that it did not.
    Lost(Lost),
    /// Not cut at all: the run a cut one is compared with. It is started
    /// the way the cut one is, with everything approved, so that the two
    /// differ in the cut and in nothing else.
    Never,
}

/// A fault after the effect: on store `side`, from the call number `calls`
/// (from 0) of the operation `op` on. The change is made, and the caller is
/// told something else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lost {
    side: usize,
    op: Op,
    calls: u64,
    answer: Answer,
    /// Every such call from there on, and not that one alone.
    lasting: bool,
}

/// What is said of a change that was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    /// Nothing: the connection went before the answer came.
    Silence,
    /// No. The store asked again by itself after silence, and its second
    /// request met what the first had done.
    Refusal,
    /// What arrived is not what was sent.
    Damage,
}

impl Lost {
    const OPS: [Op; 5] = [Op::Write, Op::Rename, Op::Delete, Op::Copy, Op::CreateDir];

    fn fault(self) -> Fault {
        let error = match (self.answer, self.op) {
            (Answer::Silence, _) => StoreError::unreachable("no answer came"),
            (Answer::Damage, _) => StoreError::corrupt("it arrived damaged"),
            (Answer::Refusal, Op::Write) => StoreError::conflict("another version is there")
                .with_reason(StoreReason::VersionMismatch),
            (Answer::Refusal, Op::Rename | Op::Delete) => {
                StoreError::not_found("no such file or folder")
            }
            (Answer::Refusal, _) => StoreError::conflict("something is already there")
                .with_reason(StoreReason::AlreadyExists),
        };
        let fault = Fault::fail(error)
            .on(self.op)
            .skip(self.calls)
            .when(When::After);
        if self.lasting { fault } else { fault.once() }
    }
}

#[derive(Clone, Copy, Debug)]
struct Interrupt {
    round: usize,
    cut: Cut,
}

// ---- looking at a store -----------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct View {
    /// The user's files: everything outside Ferry's own names.
    user: BTreeMap<String, Bytes>,
    /// The contents in this side's trash.
    trash: Vec<Bytes>,
    tree: BTreeMap<RelPath, SimItem>,
    /// What each pair this side is in leaves out: all of them for the hub,
    /// one for a target.
    rules: Vec<Rules>,
    /// What is excluded in the database, as it is now: an exclusion of a
    /// folder follows it when it is renamed (SPEC §6.15).
    excluded: Vec<(String, bool)>,
}

fn view(store: &SimStore) -> View {
    let mut user = BTreeMap::new();
    let mut trash = Vec::new();
    for (path, content) in store.files() {
        if path.starts_with(".sync-trash/") {
            trash.push(content);
        } else if !is_internal(&path) {
            user.insert(path, content);
        }
    }
    trash.sort();
    View {
        user,
        trash,
        tree: store.tree(),
        rules: Vec::new(),
        excluded: Vec::new(),
    }
}

impl View {
    fn contents(&self) -> BTreeSet<&Bytes> {
        self.user.values().chain(self.trash.iter()).collect()
    }

    fn is_excluded(&self, path: &str) -> bool {
        self.excluded.iter().any(|(root, folder)| {
            path == root || (*folder && path.starts_with(&format!("{root}/")))
        })
    }

    /// Whether no pair of this side syncs the path.
    fn left_out(&self, path: &str) -> bool {
        self.is_excluded(path)
            || (!is_internal(path) && self.rules.iter().all(|rules| rules.out(path, false)))
    }
}

/// The patterns that held on side `i` from before a run to after it: its
/// rules without every `.syncignore` that the sides did not agree on before
/// the run, and that the run then replaced or took away. Such a file is a
/// copy that no longer spoke (SPEC §6.14). One that another pair brought back
/// before the run ended, word for word, was taken away all the same: whether
/// it is the file that was there is asked of the file and not of its text.
fn rules_kept(before: &[View], after: &[View], i: usize) -> Vec<Rules> {
    let mut kept = before[i].rules.clone();
    for (pair, rules) in kept.iter_mut().enumerate() {
        let target = if i == 0 { pair + 1 } else { i };
        let fold = rules.fold;
        rules.files.retain(|(side, dir, _)| {
            let file = if dir.is_empty() {
                ".syncignore".to_owned()
            } else {
                format!("{dir}/.syncignore")
            };
            let item = |view: &View| {
                view.tree
                    .iter()
                    .find(|(path, _)| key_of(path, !fold) == file)
                    .map(|(_, item)| item.clone())
            };
            let text = |view: &View| item(view).map(|item| item.content);
            let at = if *side == 0 { 0 } else { target };
            let was = text(&before[at]);
            item(&after[at]) == item(&before[at]) || before.iter().all(|view| text(view) == was)
        });
    }
    kept
}

fn filtered(path: &str) -> bool {
    path.split('/').any(|name| name == ".DS_Store")
        || path.ends_with(".log")
        || path == "skipdir"
        || path.starts_with("skipdir/")
}

/// The whole state the driver keeps beside the world.
struct Driver {
    shape: Shape,
    w: World,
    mode: SyncMode,
    /// Whether each pair's next run is expected to be a first run.
    first: Vec<bool>,
    excluded: Vec<(String, bool, ExclusionId)>,
    counter: u64,
    stats: Stats,
    trace: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Stats {
    runs: u64,
    interrupted: u64,
    stopped: u64,
    p2_checked: u64,
    p3_checked: u64,
    p4_checked: u64,
    p9_bounded: u64,
    /// Pairs whose first run went ahead with nobody asked, and was
    /// checked to have done nothing but add (SPEC §6.10).
    first_unasked: u64,
    /// Pairs whose first run stopped to ask.
    first_asked: u64,
    conflicts: u64,
    items: u64,
    /// Conflicts in the last round played. Not summed.
    round_conflicts: u64,
    /// Cut runs whose end state was not compared (several targets in
    /// conflict with each other; see `check_p4`).
    p4_order: u64,
    /// Cut runs with several targets whose end state was compared
    /// everywhere but below two colliding names that were both new to a
    /// target, which the two histories gave it in different orders.
    p4_collisions: u64,
    /// Top folders swapped for another (SPEC §6.19), on a side whose
    /// store gives IDs and on one whose store gives none.
    swapped_with_id: u64,
    swapped_without_id: u64,
    /// Sides emptied just before a run, and how many of those runs were
    /// checked to have carried no deletion across unasked.
    emptied: u64,
    emptied_checked: u64,
    /// `.syncignore` files put in place, taken away or changed, and the
    /// files that were found untouched after a run because of one.
    ignore_edits: u64,
    left_alone: u64,
}

impl Stats {
    fn add(&mut self, other: &Self) {
        self.runs += other.runs;
        self.interrupted += other.interrupted;
        self.stopped += other.stopped;
        self.p2_checked += other.p2_checked;
        self.p3_checked += other.p3_checked;
        self.p4_checked += other.p4_checked;
        self.p9_bounded += other.p9_bounded;
        self.first_unasked += other.first_unasked;
        self.first_asked += other.first_asked;
        self.conflicts += other.conflicts;
        self.items += other.items;
        self.p4_order += other.p4_order;
        self.p4_collisions += other.p4_collisions;
        self.swapped_with_id += other.swapped_with_id;
        self.swapped_without_id += other.swapped_without_id;
        self.emptied += other.emptied;
        self.emptied_checked += other.emptied_checked;
        self.ignore_edits += other.ignore_edits;
        self.left_alone += other.left_alone;
    }
}

macro_rules! fail {
    ($d:expr, $round:expr, $($arg:tt)*) => {
        panic!(
            "\n\nseed {} round {} ({:?}, {:?}, {} target(s)): {}\n\nreplay: make test-scenarios ONLY={}\n",
            $d.shape.seed,
            $round,
            $d.mode,
            $d.shape.rule,
            $d.shape.targets.len(),
            format!($($arg)*),
            $d.shape.seed
        )
    };
}

impl Driver {
    fn new(shape: &Shape) -> Self {
        let mut setup = Setup::new(shape.mode).rule(shape.rule).hub(shape.hub);
        setup.remote = shape.remote;
        setup.review_first_run = shape.review;
        setup.targets.clone_from(&shape.targets);
        if shape.filter {
            setup = setup.filter(FILTER);
        }
        let w = setup.build();
        // Every store has its own clock, and no two agree: two files
        // written "at the same moment" on two devices would be matched by
        // size and time on a first run (SPEC §6.10), which is the
        // specification's rule and not what these histories are about.
        for (i, target) in w.targets.iter().enumerate() {
            target.advance_clock(2_500 + 10_000_000 * (i as i64 + 1));
        }
        // One seed in five: a folder on every side is another disk, as a
        // mounted one is, and nothing can be renamed into it or out of it.
        if let Some(folder) = shape.other_disk {
            for store in std::iter::once(&w.hub).chain(&w.targets) {
                store.set_other_disk(Some(&p(folder)));
            }
        }
        Self {
            mode: shape.mode,
            first: vec![true; shape.targets.len()],
            shape: shape.clone(),
            w,
            excluded: Vec::new(),
            counter: 0,
            stats: Stats::default(),
            trace: std::env::var("FERRY_SCENARIO_SEED").is_ok()
                || std::env::var("FERRY_SCENARIO_TRACE").is_ok(),
        }
    }

    fn stores(&self) -> Vec<&SimStore> {
        std::iter::once(&self.w.hub)
            .chain(&self.w.targets)
            .collect()
    }

    fn views(&self) -> Vec<View> {
        let mut views: Vec<View> = self.stores().into_iter().map(view).collect();
        let skips = self.w.engine.skipped_folders(self.w.sync).unwrap();
        let mut all = Vec::new();
        for (i, target) in self.shape.targets.iter().enumerate() {
            let fold =
                !(self.shape.hub.has(Ability::CaseSensitive) && target.has(Ability::CaseSensitive));
            // A store without empty folders cannot say that a folder is
            // gone, and a first run remembers nothing.
            let skips: Vec<SkipRow> = skips
                .iter()
                .filter(|row| {
                    let of = match row.side {
                        ferry_db::Side::Hub => &self.shape.hub,
                        ferry_db::Side::Target => target,
                    };
                    row.pair == self.w.pairs[i] && of.has(Ability::EmptyFolders) && !self.first[i]
                })
                .cloned()
                .collect();
            let mut rules = Rules::of(&views[0], &views[i + 1], fold, self.shape.filter, &skips);
            if self.mode == SyncMode::AddOnly && !self.first[i] {
                self.hush_copies(i, &views[0], &views[i + 1], &mut rules);
            }
            views[i + 1].rules = vec![rules.clone()];
            all.push(rules);
        }
        views[0].rules = all;
        let excluded: Vec<(String, bool)> = self
            .w
            .db
            .exclusions(self.w.sync)
            .unwrap()
            .into_iter()
            .map(|x| (x.path.clone(), x.kind == ferry_db::EntryKind::Folder))
            .collect();
        for view in &mut views {
            view.excluded.clone_from(&excluded);
        }
        views
    }

    /// Add-only never deletes, so when the hub's `.syncignore` goes and its
    /// folder stays, the copy a run made on the target is there for good.
    /// It is a copy, and no longer speaks (SPEC §6.14).
    fn hush_copies(&self, pair: usize, hub: &View, target: &View, rules: &mut Rules) {
        let fold = rules.fold;
        let key = |path: &RelPath| key_of(path, !fold);
        let on_hub: BTreeSet<String> = hub.tree.keys().map(key).collect();
        rules.files.retain(|(side, dir, _)| {
            let file = if dir.is_empty() {
                ".syncignore".to_owned()
            } else {
                format!("{dir}/.syncignore")
            };
            if *side == 0 || on_hub.contains(&file) || !(dir.is_empty() || on_hub.contains(dir)) {
                return true;
            }
            let row = self.w.db.snapshot_entry(self.w.pairs[pair], &file).unwrap();
            let item = target
                .tree
                .iter()
                .find(|(path, _)| key(path) == file)
                .map(|(_, item)| item)
                .unwrap();
            !row.is_some_and(|row| {
                row.target.size == item.content.as_ref().map(|c| c.len() as u64)
                    && (row.target.modified.is_none()
                        || row.target.modified == Some(item.modified.as_millis()))
            })
        });
    }

    /// Whether the `.syncignore` of folder `dir` on one side of a pair is a
    /// copy that does not speak (SPEC §6.14): it is as a run left it, and the
    /// other side has changed its own, or taken away the file and not the
    /// folder. A run that is cut short may act on that and not come to the
    /// copy itself.
    fn is_silent_copy(&self, pair: usize, side: usize, dir: &str, before: &[View]) -> bool {
        let sides = [&before[0], &before[pair + 1]];
        let fold = before[pair + 1].rules[0].fold;
        let file = if dir.is_empty() {
            ".syncignore".to_owned()
        } else {
            format!("{dir}/.syncignore")
        };
        let at = |view: &View, key: &str| {
            view.tree
                .iter()
                .find(|(path, _)| key_of(path, !fold) == key)
                .map(|(_, item)| item.clone())
        };
        let Some(row) = self.w.db.snapshot_entry(self.w.pairs[pair], &file).unwrap() else {
            return false;
        };
        let as_synced = |side: usize, item: &SimItem| {
            let known = if side == 0 { &row.hub } else { &row.target };
            known.size == item.content.as_ref().map(|c| c.len() as u64)
                && (known.modified.is_none() || known.modified == Some(item.modified.as_millis()))
        };
        let other = 1 - side;
        at(sides[side], &file).is_some_and(|mine| as_synced(side, &mine))
            && match at(sides[other], &file) {
                Some(theirs) => !as_synced(other, &theirs),
                None => dir.is_empty() || at(sides[other], dir).is_some(),
            }
    }

    fn is_excluded(&self, path: &str) -> bool {
        self.excluded.iter().any(|(root, folder, _)| {
            path == root || (*folder && path.starts_with(&format!("{root}/")))
        })
    }

    /// A path the sync must never touch (P7).
    fn protected(&self, path: &str) -> bool {
        self.is_excluded(path) || (self.shape.filter && filtered(path)) || {
            // The built-in list applies with or without the sync's own.
            path.split('/').any(|name| name == ".DS_Store")
        }
    }

    fn content(&mut self, rng: &mut Rng) -> Vec<u8> {
        self.counter += 1;
        let base = format!("{}:{}:", self.shape.seed, self.counter);
        if rng.chance(25) {
            // A fixed length, so that sizes sometimes match across edits.
            format!("{base:=<28}").into_bytes()
        } else {
            let pad = rng.below(14);
            format!("{base}{}", "x".repeat(pad)).into_bytes()
        }
    }

    // ---- edits ---------------------------------------------------------------

    fn user_paths(&self, store: &SimStore) -> Vec<String> {
        store
            .files()
            .into_keys()
            .filter(|path| !is_internal(path))
            .collect()
    }

    async fn edit(&mut self, store: &SimStore, rng: &mut Rng) {
        match rng.below(100) {
            0..=44 => {
                let path = *rng.pick(POOL);
                let content = self.content(rng);
                if store.put(&p(path), content.clone()).is_err() && rng.chance(40) {
                    // Something of the other kind is in the way: a file
                    // where a folder is wanted, or the reverse.
                    let mut at = Some(p(path));
                    while let Some(here) = at {
                        if store
                            .tree()
                            .get(&here)
                            .is_some_and(|i| i.kind != EntryKind::Folder)
                            || here.as_str() == path
                        {
                            store.remove(&here);
                        }
                        at = here.parent().filter(|parent| !parent.is_root());
                    }
                    let _ = store.put(&p(path), content);
                }
            }
            45..=59 => {
                let paths = self.user_paths(store);
                if !paths.is_empty() {
                    store.remove(&p(rng.pick(&paths)));
                }
            }
            60..=71 => {
                let paths: Vec<String> = self
                    .user_paths(store)
                    .into_iter()
                    .filter(|path| !self.protected(path))
                    .collect();
                let to = *rng.pick(POOL);
                if !paths.is_empty() && !self.protected(to) {
                    let from = rng.pick(&paths).clone();
                    let to = p(to);
                    if !store.tree().contains_key(&to) {
                        if let Some(parent) = to.parent().filter(|parent| !parent.is_root()) {
                            let _ = store.mkdir(&parent);
                        }
                        let _ = store.rename(&p(&from), &to).await;
                    }
                }
            }
            72..=77 => {
                store.remove(&p(rng.pick(FOLDERS)));
            }
            78..=82 => {
                let _ = store.mkdir(&p(rng.pick(EMPTY_FOLDERS)));
            }
            83..=89 => {
                // Many files at once, which is what trips a guard.
                let have: Vec<String> = self
                    .user_paths(store)
                    .into_iter()
                    .filter(|path| path.starts_with("big/"))
                    .collect();
                if have.is_empty() {
                    for i in 0..(12 + rng.below(20)) {
                        let content = self.content(rng);
                        let _ = store.put(&p(&format!("big/f{i:02}.dat")), content);
                    }
                } else if rng.chance(50) {
                    for path in &have {
                        if rng.chance(80) {
                            store.remove(&p(path));
                        }
                    }
                } else {
                    for path in &have {
                        if rng.chance(70) {
                            let content = self.content(rng);
                            let _ = store.put(&p(path), content);
                        }
                    }
                }
            }
            90..=93 => {
                // A failed write elsewhere: a file suddenly empty.
                let paths = self.user_paths(store);
                if !paths.is_empty() {
                    let _ = store.put(&p(rng.pick(&paths)), Vec::new());
                }
            }
            94..=95 => {
                let _ = store.add_link(&p(rng.pick(&["link1", "d1/link2"])));
            }
            _ => {
                // Touched: a new time, the same bytes.
                let paths = self.user_paths(store);
                if !paths.is_empty() {
                    let at = store.now().plus_millis(60_000);
                    store.touch(&p(rng.pick(&paths)), at);
                }
            }
        }
    }

    /// What people do with `.syncignore` files between runs, by hand and
    /// through the engine, on any side.
    async fn ignore_edits(&mut self, round: usize) {
        if !self.shape.skips {
            return;
        }
        // Its own dice, so that the rest of the history is the seed's.
        let mut rng = Rng::new(self.shape.seed ^ 0x5C1F_F0E5 ^ ((round as u64 + 1) << 33));
        let stores: Vec<SimStore> = self.stores().into_iter().cloned().collect();
        for _ in 0..rng.below(4) {
            let side = rng.below(stores.len());
            let store = &stores[side];
            let pair = (side > 0).then(|| self.w.pairs[side - 1]);
            let dir = *rng.pick(IGNORABLE);
            let is_folder = dir.is_empty()
                || store
                    .tree()
                    .get(&p(dir))
                    .is_some_and(|item| item.kind == EntryKind::Folder);
            let file = p(&if dir.is_empty() {
                ".syncignore".to_owned()
            } else {
                format!("{dir}/.syncignore")
            });
            let present: Vec<String> = self
                .user_paths(store)
                .into_iter()
                .filter(|path| p(path).name() == ".syncignore")
                .collect();
            match rng.below(100) {
                0..=19 if is_folder && !dir.is_empty() => {
                    let before = self.views();
                    let done = self.w.engine.skip_folder(self.w.sync, pair, dir).await;
                    let after = self.views();
                    // Skipping writes one file and touches nothing else.
                    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
                        let others = |v: &View| {
                            let mut tree = v.tree.clone();
                            tree.retain(|path, _| i != side || path.name() != ".syncignore");
                            tree
                        };
                        if others(b) != others(a) {
                            fail!(
                                self,
                                round,
                                "skipping {dir} on side {side} changed side {i}"
                            );
                        }
                    }
                    self.note(round, &format!("skip {dir} on side {side}: {done:?}"));
                    if done.is_ok() && rng.chance(30) {
                        self.remove_copies(round, dir, pair).await;
                    }
                }
                0..=29 if is_folder => {
                    let _ = store.put(&file, (*rng.pick(WHOLE)).as_bytes().to_vec());
                    self.note(
                        round,
                        &format!("{file} on side {side} leaves out everything"),
                    );
                }
                30..=54 if is_folder => {
                    let text = *rng.pick(PARTIAL);
                    let _ = store.put(&file, text.as_bytes().to_vec());
                    self.note(round, &format!("{file} on side {side}: {text:?}"));
                }
                55..=61 if is_folder && !dir.is_empty() => {
                    let _ = store.put(&file, rng.pick(UNREADABLE).to_vec());
                    self.note(round, &format!("{file} on side {side} cannot be read"));
                }
                62..=76 => {
                    if !present.is_empty() {
                        let path = rng.pick(&present).clone();
                        store.remove(&p(&path));
                        self.note(round, &format!("{path} removed from side {side}"));
                    }
                }
                77..=86 => {
                    let known = self.w.engine.skipped_folders(self.w.sync).unwrap();
                    if !known.is_empty() {
                        let row = rng.pick(&known).clone();
                        if !row.path.is_empty() {
                            let done = self
                                .w
                                .engine
                                .unskip_folder(self.w.sync, pair, &row.path)
                                .await;
                            // An exclusion of the same folder went too.
                            let left: Vec<ExclusionId> = self
                                .w
                                .db
                                .exclusions(self.w.sync)
                                .unwrap()
                                .iter()
                                .map(|x| x.id)
                                .collect();
                            self.excluded.retain(|(_, _, id)| left.contains(id));
                            self.note(
                                round,
                                &format!("{} synced again for {pair:?}: {done:?}", row.path),
                            );
                        }
                    }
                }
                87..=93 => {
                    // A folder that holds one goes, or is renamed, whole.
                    if let Some(path) = present.iter().find(|path| path.contains('/')) {
                        let top = path.split('/').next().unwrap();
                        store.remove(&p(top));
                        self.note(round, &format!("{top} removed from side {side}"));
                    }
                }
                _ => {
                    if let Some(path) = present.iter().find(|path| path.contains('/')) {
                        let top = path.split('/').next().unwrap();
                        let _ = store.rename(&p(top), &p("moved")).await;
                        self.note(round, &format!("{top} renamed to moved on side {side}"));
                    }
                }
            }
            self.stats.ignore_edits += 1;
        }
    }

    /// Frees the space of a folder that has just been skipped: nothing
    /// happens on the hub, and what goes from a target the hub has.
    async fn remove_copies(&mut self, round: usize, dir: &str, pair: Option<ferry_db::PairId>) {
        let before = self.views();
        let report = self
            .w
            .engine
            .remove_skipped_copies(self.w.sync, pair, dir)
            .await;
        let after = self.views();
        if before[0].tree != after[0].tree {
            fail!(self, round, "removing the copies of {dir} changed the hub");
        }
        let hub: BTreeSet<&Bytes> = before[0].user.values().collect();
        for (i, (b, a)) in before.iter().zip(&after).enumerate().skip(1) {
            for (file, content) in &b.user {
                let gone = a.user.get(file) != Some(content);
                let inside =
                    key_of(&p(file), false).starts_with(&format!("{}/", key_of(&p(dir), false)));
                if gone && (!inside || !hub.contains(content)) {
                    fail!(
                        self,
                        round,
                        "removing the copies of {dir} took {file} from target {i}"
                    );
                }
            }
            if a.trash != b.trash {
                fail!(self, round, "removing the copies of {dir} used the trash");
            }
        }
        self.note(round, &format!("copies of {dir} removed: {report:?}"));
    }

    async fn edits(&mut self, round: usize, rng: &mut Rng) {
        let stores: Vec<SimStore> = self.stores().into_iter().cloned().collect();
        for (index, store) in stores.iter().enumerate() {
            let n = if round == 0 {
                4 + rng.below(12)
            } else if rng.chance(20) {
                0
            } else {
                1 + rng.below(6)
            };
            // Time passes between runs, so an edit is never within the
            // two-second tolerance of the version before it.
            store.advance_clock(600_000);
            for _ in 0..n {
                self.edit(store, rng).await;
            }
            let _ = index;
        }
        if rng.chance(15) {
            // The same edit made on both sides (SPEC §6.2, row 6).
            let path = *rng.pick(POOL);
            let content = self.content(rng);
            let other = 1 + rng.below(stores.len() - 1);
            let _ = stores[0].put(&p(path), content.clone());
            let _ = stores[other].put(&p(path), content);
        }
    }

    /// What the user does to the sync itself between runs.
    async fn meddle(&mut self, round: usize, rng: &mut Rng) {
        if round == 0 {
            return;
        }
        let w = &self.w;
        if rng.chance(6) {
            w.engine.reset_sync(w.sync).unwrap();
            self.first.iter_mut().for_each(|f| *f = true);
            self.note(round, "reset");
        }
        if rng.chance(5) {
            // The folder is not the one it was: another, holding the same
            // files, answers at its address.
            let side = rng.below(self.stores().len());
            let known = Self::swap(&self.w, &mut self.first, &mut self.stats, side);
            self.note(
                round,
                &format!("side {side} swapped for another folder (known by an ID: {known})"),
            );
        }
        if rng.chance(5) {
            let mut spec = w.db.sync(w.sync).unwrap().spec;
            let mode = *rng.pick(&[SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly]);
            spec.mode = mode;
            w.db.update_sync(w.sync, &spec, 7).unwrap();
            self.mode = mode;
            self.note(round, &format!("mode is now {mode:?}"));
        }
        if rng.chance(10) && self.excluded.is_empty() {
            let (path, folder) = *rng.pick(EXCLUDABLE);
            let remove = rng.chance(50);
            let before = self.views();
            let report = self
                .w
                .engine
                .exclude(self.w.sync, None, path, folder, remove)
                .await
                .unwrap();
            let after = self.views();
            // SPEC §6.15: nothing happens on the hub, ever.
            if before[0].tree != after[0].tree {
                fail!(self, round, "excluding {path} changed the hub");
            }
            for (i, (b, a)) in before.iter().zip(&after).enumerate().skip(1) {
                let hub: BTreeSet<&Bytes> = before[0].user.values().collect();
                for (file, content) in &b.user {
                    match a.user.get(file) {
                        Some(now) if now == content => {}
                        Some(_) => {
                            fail!(self, round, "excluding {path} rewrote {file} on target {i}")
                        }
                        None => {
                            let inside = file == path || file.starts_with(&format!("{path}/"));
                            if !remove || !inside {
                                fail!(self, round, "excluding {path} removed {file} on target {i}");
                            }
                            if !hub.contains(content) {
                                fail!(
                                    self,
                                    round,
                                    "excluding {path} removed {file} from target {i}, \
                                     whose content the hub does not hold"
                                );
                            }
                        }
                    }
                }
                if a.trash != b.trash {
                    fail!(
                        self,
                        round,
                        "excluding {path} touched the trash of target {i}"
                    );
                }
            }
            self.excluded
                .push((path.to_owned(), folder, report.exclusions[0].id));
            self.note(round, &format!("excluded {path} (remove copies: {remove})"));
        } else if rng.chance(25) && !self.excluded.is_empty() {
            let (path, _, id) = self.excluded.remove(0);
            self.w.engine.include(id).unwrap();
            self.note(round, &format!("included {path} again"));
        }
    }

    /// Another folder answers at a side's address (SPEC §6.19). Where the
    /// store gives IDs the engine must notice, and every pair with that
    /// side runs as a first run; where it gives none, nothing can tell,
    /// and SPEC §6.9 is all that stands. Returns which it was.
    fn swap(w: &World, first: &mut [bool], stats: &mut Stats, side: usize) -> bool {
        let store = if side == 0 {
            &w.hub
        } else {
            &w.targets[side - 1]
        };
        store.replace_root();
        let known = store.top_id().is_some();
        if known {
            stats.swapped_with_id += 1;
            if side == 0 {
                first.iter_mut().for_each(|f| *f = true);
            } else {
                first[side - 1] = true;
            }
        } else {
            stats.swapped_without_id += 1;
        }
        known
    }

    /// Now and then, just before a run: a side loses every file. Half the
    /// time it is the same folder, emptied; half the time another, empty
    /// folder answers in its place, as when a share is not mounted.
    /// Returns the side.
    fn empty_a_side(&mut self, round: usize, rng: &mut Rng) -> Option<usize> {
        if round == 0 || !rng.chance(6) {
            return None;
        }
        let side = rng.below(self.stores().len());
        let store = self.stores()[side];
        for path in view(store).user.keys() {
            store.remove(&p(path));
        }
        let swapped = rng.chance(50);
        if swapped {
            Self::swap(&self.w, &mut self.first, &mut self.stats, side);
        }
        self.stats.emptied += 1;
        self.note(
            round,
            &format!("side {side} emptied (another folder: {swapped})"),
        );
        Some(side)
    }

    /// After a run nobody approved, with a side emptied just before it:
    /// a pair with that side either stopped to ask, or planned no removal
    /// on its other side. An empty folder is never taken for "everything
    /// was deleted" (SPEC §6.9), whether or not the folder has an ID to
    /// be known by.
    fn check_emptied(&mut self, round: usize, side: usize, first: &[bool], report: &RunReport) {
        for (i, pair) in report.pairs.iter().enumerate() {
            if !(side == 0 || side == i + 1) || first[i] {
                continue;
            }
            self.stats.emptied_checked += 1;
            if pair.result == RunResult::StoppedByGuard {
                continue;
            }
            // Files that went, and nothing in their place. A file that was
            // replaced is not among them (the plan's own sum counts both):
            // once another target has filled an emptied hub again, two
            // versions may meet there, and the sync's rule settles them.
            let other = if side == 0 {
                ferry_db::Side::Target
            } else {
                ferry_db::Side::Hub
            };
            let carried: Vec<String> = self
                .w
                .db
                .run_items(
                    report.run.id,
                    ferry_db::ItemFilter::default(),
                    ferry_db::PageRequest::first(1000),
                )
                .unwrap()
                .items
                .into_iter()
                .filter(|item| {
                    item.pair_id == self.w.pairs[i]
                        && item.side == Some(other)
                        && item.action == ferry_db::ItemAction::Trash
                })
                .map(|item| item.path)
                .collect();
            if !carried.is_empty() {
                fail!(
                    self,
                    round,
                    "side {side} was emptied and pair {i} carried deletions across unasked: \
                     {carried:?}"
                );
            }
        }
    }

    fn note(&self, round: usize, what: &str) {
        if self.trace {
            println!("  round {round}: {what}");
        }
    }

    // ---- the promises ------------------------------------------------------------

    /// Checks everything that must hold across one run, finished or not.
    fn check_run(
        &mut self,
        round: usize,
        what: &str,
        before: &[View],
        after: &[View],
        first: &[bool],
    ) {
        // P1: nothing is lost. Every content a side held is still on that
        // side: in place, in a conflict copy, or in its trash.
        for (i, (b, a)) in before.iter().zip(after).enumerate() {
            let now = a.contents();
            for (path, content) in &b.user {
                if !now.contains(content) {
                    fail!(
                        self,
                        round,
                        "P1 ({what}): side {i} lost the content of {path}: {:?}",
                        String::from_utf8_lossy(content)
                    );
                }
            }
            for content in &b.trash {
                if !now.contains(content) {
                    fail!(
                        self,
                        round,
                        "P1 ({what}): side {i} lost something from its trash"
                    );
                }
            }
        }
        // P5: mirror and add-only never change the hub.
        if self.mode != SyncMode::TwoWay {
            if before[0].user != after[0].user {
                let diff: Vec<&String> = before[0]
                    .user
                    .keys()
                    .chain(after[0].user.keys())
                    .filter(|k| before[0].user.get(*k) != after[0].user.get(*k))
                    .collect();
                fail!(self, round, "P5 ({what}): the hub changed at {diff:?}");
            }
            if before[0].trash != after[0].trash {
                fail!(self, round, "P5 ({what}): the hub's trash changed");
            }
            let folders = |v: &View| -> Vec<RelPath> {
                v.tree
                    .iter()
                    .filter(|(path, item)| {
                        item.kind == EntryKind::Folder && !is_internal(path.as_str())
                    })
                    .map(|(path, _)| path.clone())
                    .collect()
            };
            if folders(&before[0]) != folders(&after[0]) {
                fail!(self, round, "P5 ({what}): the hub's folders changed");
            }
        }
        self.check_p6(round, what, before, after);
        // P7: excluded and filtered paths are never touched, on either side.
        // One that a `.syncignore` leaves out both before the run and after
        // it is among them: a run that carries a change of such a file is
        // free to act on what it no longer leaves out.
        for (i, (b, a)) in before.iter().zip(after).enumerate() {
            // So is one that settles a file the sides did not agree on, and
            // leaves the path out again by another file it brought along.
            let mut kept = rules_kept(before, after, i);
            if matches!(what, "crash" | "outage" | "lost") && self.mode == SyncMode::TwoWay {
                for (n, rules) in kept.iter_mut().enumerate() {
                    let pair = if i == 0 { n } else { i - 1 };
                    rules
                        .files
                        .retain(|(side, dir, _)| !self.is_silent_copy(pair, *side, dir, before));
                }
            }
            let left_out = |path: &RelPath| {
                b.left_out(path.as_str())
                    && a.left_out(path.as_str())
                    && (b.is_excluded(path.as_str())
                        || kept.iter().all(|rules| rules.out(path.as_str(), false)))
            };
            for (path, item) in &b.tree {
                if item.kind == EntryKind::File && left_out(path) && a.tree.get(path) != Some(item)
                {
                    fail!(self, round, "P7 ({what}): side {i} touched {path}");
                }
            }
            for (path, item) in &a.tree {
                // A conflict copy takes a name of its own beside the file it
                // is a copy of (SPEC §6.7), which a pattern may leave out.
                let conflict_copy = path.name().contains(" (conflict, ");
                if item.kind == EntryKind::File
                    && !conflict_copy
                    && left_out(path)
                    && !b.tree.contains_key(path)
                {
                    fail!(self, round, "P7 ({what}): side {i} gained {path}");
                }
            }
        }
        if self.shape.skips {
            self.stats.left_alone += before
                .iter()
                .flat_map(|b| b.user.keys().filter(|path| b.left_out(path)))
                .filter(|path| !self.protected(path))
                .count() as u64;
        }
        if what != "outage" && what != "crash" {
            self.check_p8(round, what, before, after, first);
        }
    }

    /// P6: add-only never deletes.
    fn check_p6(&mut self, round: usize, what: &str, before: &[View], after: &[View]) {
        if self.mode != SyncMode::AddOnly {
            return;
        }
        for (i, (b, a)) in before.iter().zip(after).enumerate().skip(1) {
            // A file is where it was, or (a conflict that keeps both)
            // renamed beside itself with its content whole.
            for (path, content) in &b.user {
                if a.tree.contains_key(&p(path)) || a.user.values().any(|now| now == content) {
                    continue;
                }
                // A run killed while replacing a file (add-only does
                // replace, SPEC §6.2 row 1), or whose store goes away at
                // that moment, may stop between the old file going to
                // trash and the new one landing, where the store has no
                // atomic way to swap them (SPEC §6.20, 18). The old one is in
                // trash; the next run puts the new one there, and that is
                // checked once it has resumed.
                if matches!(what, "crash" | "outage" | "lost") && a.trash.contains(content) {
                    continue;
                }
                fail!(self, round, "P6 ({what}): {path} is gone from target {i}");
            }
        }
    }

    fn check_p8(
        &mut self,
        round: usize,
        what: &str,
        before: &[View],
        after: &[View],
        first: &[bool],
    ) {
        // P8: a first run never deletes. Every file that was there is
        // still there, or was renamed as a conflict copy, in which case its
        // content is still among the side's files and not in its trash.
        let survives = |i: usize, path: &RelPath, item: &SimItem| {
            item.kind != EntryKind::File
                || after[i].tree.contains_key(path)
                || item.content.as_ref().is_some_and(|c| {
                    after[i].user.values().any(|now| now == c)
                            // The new file came, and was not what was sent
                            // (SPEC §6.20, 18). Once the run was resumed the
                            // place is filled again, and that is checked.
                            || (what == "lost" && after[i].trash.contains(c))
                })
        };
        for (pair, is_first) in first.iter().enumerate() {
            if !*is_first {
                continue;
            }
            let side = pair + 1;
            for (path, item) in &before[side].tree {
                if !is_internal(path.as_str()) && !survives(side, path, item) {
                    fail!(
                        self,
                        round,
                        "P8 ({what}): a first run removed {path} from target {side}"
                    );
                }
            }
        }
        if first.iter().all(|f| *f) {
            for (path, item) in &before[0].tree {
                if !is_internal(path.as_str()) && !survives(0, path, item) {
                    fail!(
                        self,
                        round,
                        "P8 ({what}): a first run removed {path} from the hub"
                    );
                }
            }
        }
    }

    /// SPEC §6.10, for a run nobody approved. A pair's first run goes
    /// ahead unasked only when it is plainly safe, and this checks that
    /// against the stores and not against the plan: nothing the target
    /// held was moved, replaced or put in trash, and no conflict was
    /// raised. A sync set to review its first run never gets that far.
    ///
    /// `first` is as it was before the run. A pair that went on to an
    /// extra pass (SPEC §6.11) is checked the same way: that pass is an
    /// ordinary run from a snapshot a moment old, on sides nobody has
    /// touched since, and it too can only add.
    fn check_first_unasked(
        &mut self,
        round: usize,
        before: &[View],
        after: &[View],
        first: &[bool],
        report: &RunReport,
    ) {
        let mut every_pair_first = !report.pairs.is_empty();
        for (i, pair) in report.pairs.iter().enumerate() {
            // Reports follow the sync's targets, which these histories
            // never reorder or disable.
            if self.w.pairs.get(i) != Some(&pair.pair) {
                fail!(self, round, "a run's pairs are not the sync's, in order");
            }
            let was_first = first[i];
            every_pair_first &= was_first;
            if !was_first {
                continue;
            }
            let went_ahead = matches!(pair.result, RunResult::Done | RunResult::DoneWithIssues);
            if !went_ahead {
                // Asked itself, or held because another pair asked
                // (SPEC §6.20, 20).
                self.stats.first_asked += u64::from(pair.result == RunResult::StoppedByGuard);
                continue;
            }
            if self.shape.review {
                fail!(
                    self,
                    round,
                    "a sync set to review its first run let target {} go ahead unasked",
                    i + 1
                );
            }
            if pair.conflicts > 0 {
                fail!(
                    self,
                    round,
                    "a first run nobody approved raised {} conflict(s) on target {}",
                    pair.conflicts,
                    i + 1
                );
            }
            let side = i + 1;
            for (path, content) in &before[side].user {
                if after[side].user.get(path) != Some(content) {
                    fail!(
                        self,
                        round,
                        "a first run nobody approved moved or replaced {path} on target {side}"
                    );
                }
            }
            if before[side].trash != after[side].trash {
                fail!(
                    self,
                    round,
                    "a first run nobody approved put something in the trash of target {side}"
                );
            }
            self.stats.first_unasked += 1;
        }
        // The hub, when every pair's run was a first run that went ahead.
        let all_went_ahead = report
            .pairs
            .iter()
            .all(|pair| matches!(pair.result, RunResult::Done | RunResult::DoneWithIssues));
        if every_pair_first && all_went_ahead {
            for (path, content) in &before[0].user {
                if after[0].user.get(path) != Some(content) {
                    fail!(
                        self,
                        round,
                        "a first run nobody approved moved or replaced {path} on the hub"
                    );
                }
            }
            if before[0].trash != after[0].trash {
                fail!(
                    self,
                    round,
                    "a first run nobody approved put something in the hub's trash"
                );
            }
        }
    }

    /// P9 for a run nobody approved that went ahead: it stayed under the
    /// threshold on every side.
    fn check_bounds(&mut self, round: usize, before: &[View], after: &[View], report: &RunReport) {
        let percent = 25_usize;
        let lost = |i: usize| -> (usize, usize) {
            let now: BTreeSet<&Bytes> = after[i].user.values().collect();
            let scope: Vec<&Bytes> = before[i]
                .user
                .iter()
                .filter(|(path, _)| !before[i].left_out(path))
                .map(|(_, content)| content)
                .collect();
            let gone = scope.iter().filter(|c| !now.contains(*c)).count();
            (gone, scope.len())
        };
        let allowed = |files: usize, passes: u32| -> usize {
            (10.max(files * percent / 100) + 1) * passes.max(1) as usize
        };
        let mut hub_allowed = 0;
        for (pair, pair_report) in report.pairs.iter().enumerate() {
            let (gone, files) = lost(pair + 1);
            let limit = allowed(files, pair_report.passes);
            if gone > limit {
                fail!(
                    self,
                    round,
                    "P9: an unapproved run removed or replaced {gone} of {files} files \
                     on target {} (limit {limit})",
                    pair + 1
                );
            }
            hub_allowed += allowed(before[0].user.len(), pair_report.passes);
        }
        let (gone, files) = lost(0);
        if gone > hub_allowed {
            fail!(
                self,
                round,
                "P9: an unapproved run removed or replaced {gone} of {files} files on the hub \
                 (limit {hub_allowed})"
            );
        }
        self.stats.p9_bounded += 1;
    }

    fn finished(report: &RunReport) -> bool {
        matches!(
            report.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        )
    }

    fn quiet(report: &RunReport) -> bool {
        Self::finished(report)
            && report
                .pairs
                .iter()
                .all(|pair| pair.summary.changes == 0 && pair.failed == 0)
    }

    fn after_report(&mut self, report: &RunReport) {
        self.stats.runs += 1;
        self.stats.conflicts += report.pairs.iter().map(|p| p.conflicts).sum::<u64>();
        self.stats.round_conflicts += report.pairs.iter().map(|p| p.conflicts).sum::<u64>();
        self.stats.items += report.pairs.iter().map(|p| p.done).sum::<u64>();
        // A pair's first run is over once its snapshot is established
        // (SPEC §6.10), which a pass with failed items also does, and
        // which the pair's result alone does not show: a pair that
        // finished and then could not be reached for its extra pass
        // (SPEC §6.11) ends the run waiting.
        for (i, pair) in report.pairs.iter().enumerate() {
            let established = !self.w.db.pair(pair.pair).unwrap().is_first_run();
            if established || matches!(pair.result, RunResult::Done | RunResult::DoneWithIssues) {
                self.first[i] = false;
            }
        }
    }

    /// The names that have lost a name collision (SPEC §6.5), as the
    /// sync's Issues list has them now: which target's pair, and the name
    /// as it is spelled.
    fn collisions(&self) -> BTreeSet<(usize, String)> {
        self.w
            .db
            .issues(self.w.sync, ferry_db::PageRequest::first(1000))
            .unwrap()
            .items
            .into_iter()
            .filter(|issue| issue.code == "case_collision" || issue.code == "unicode_collision")
            .map(|issue| {
                let pair = self.w.pairs.iter().position(|id| *id == issue.pair_id);
                (pair.unwrap(), issue.path)
            })
            .collect()
    }

    /// Prints a run and what it did, when a seed is being replayed.
    fn trace_report(&self, report: &RunReport) {
        if self.trace {
            println!(
                "    run {:?} -> {:?} {:?}",
                report.run.id,
                report.run.result,
                report
                    .pairs
                    .iter()
                    .map(|p| (p.result, p.passes, p.done, p.failed, p.skipped, p.conflicts))
                    .collect::<Vec<_>>()
            );
            let items = self
                .w
                .db
                .run_items(
                    report.run.id,
                    ferry_db::ItemFilter::default(),
                    ferry_db::PageRequest::first(1000),
                )
                .unwrap()
                .items;
            for item in items {
                if item.state != ferry_db::ItemState::Done
                    || std::env::var("FERRY_SCENARIO_ITEMS").is_ok()
                {
                    println!(
                        "      {:?} {:?} {:?} {} {:?} {:?}",
                        item.state, item.action, item.side, item.path, item.error_code, item.detail
                    );
                }
            }
            if std::env::var("FERRY_SCENARIO_ITEMS").is_ok() {
                let issues = self
                    .w
                    .db
                    .issues(self.w.sync, ferry_db::PageRequest::first(1000))
                    .unwrap();
                for issue in issues.items {
                    println!(
                        "      issue {} {:?} {:?}",
                        issue.code, issue.pair_id, issue.path
                    );
                }
                for (i, store) in self.stores().into_iter().enumerate() {
                    let folders: Vec<String> = store
                        .tree()
                        .iter()
                        .filter(|(path, item)| {
                            item.kind == EntryKind::Folder && !is_internal(path.as_str())
                        })
                        .map(|(path, _)| path.to_string())
                        .collect();
                    println!("      folders of side {i} after it: {folders:?}");
                }
            }
        }
    }

    /// One run with the checks around it.
    async fn run_checked(&mut self, round: usize, what: &str, options: RunOptions) -> RunReport {
        let before = self.views();
        let first = self.first.clone();
        let report = self.w.engine.run(self.w.sync, options).await.unwrap();
        let after = self.views();
        self.trace_report(&report);
        // A pair that was planned more than once in this run (SPEC §6.11's
        // extra pass) finished its first run at the first pass; what
        // followed was an ordinary run from the snapshot just made.
        if what == "unapproved" {
            self.check_first_unasked(round, &before, &after, &first, &report);
        }
        let first: Vec<bool> = first
            .iter()
            .zip(&report.pairs)
            .map(|(first, pair)| *first && pair.passes <= 1)
            .collect();
        self.check_run(round, what, &before, &after, &first);
        if !self.w.db.open_runs().unwrap().is_empty() {
            fail!(self, round, "{what}: a run was left open");
        }
        self.after_report(&report);
        report
    }

    /// Plays one round: edits, a run (perhaps cut short), and runs until
    /// nothing is left to do. Returns the user's files on every side.
    async fn round(&mut self, round: usize, cut: Option<Cut>) -> Vec<BTreeMap<String, Bytes>> {
        let mut rng = Rng::new(self.shape.seed ^ ((round as u64 + 1) << 40));
        self.stats.round_conflicts = 0;
        self.w
            .set_clock(common::T0 + 3_600_000 * (round as i64 + 1));
        self.meddle(round, &mut rng).await;
        self.edits(round, &mut rng).await;
        self.ignore_edits(round).await;
        let emptied = self.empty_a_side(round, &mut rng);
        if self.trace {
            println!("round {round}: first={:?} cut={cut:?}", self.first);
            for (i, v) in self.views().iter().enumerate() {
                println!("  side {i}: {:?}", v.user.keys().collect::<Vec<_>>());
                if std::env::var("FERRY_SCENARIO_ITEMS").is_ok() {
                    for (path, content) in &v.user {
                        println!("    {path}: {:?}", String::from_utf8_lossy(content));
                    }
                }
            }
        }

        match cut {
            None => {
                // Unattended first: a guard must stop it, or it must stay
                // under the threshold (P9).
                let before = self.views();
                let first_before = self.first.clone();
                let mut report = self
                    .run_checked(round, "unapproved", RunOptions::manual())
                    .await;
                if let Some(side) = emptied {
                    self.check_emptied(round, side, &first_before, &report);
                }
                if report.run.result == Some(RunResult::StoppedByGuard) {
                    self.stats.stopped += 1;
                    let after = self.views();
                    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
                        if b.user != a.user || b.trash != a.trash {
                            fail!(self, round, "P9: a run stopped by a guard changed side {i}");
                        }
                    }
                    let mut tries = 0;
                    while report.run.result == Some(RunResult::StoppedByGuard) {
                        tries += 1;
                        let options = if tries > 3 {
                            RunOptions::manual().approve_everything()
                        } else {
                            RunOptions::manual().with_approval(report.approval())
                        };
                        report = self.run_checked(round, "approved", options).await;
                        if tries > 5 {
                            fail!(self, round, "the run keeps stopping: {report:?}");
                        }
                    }
                } else {
                    if Self::finished(&report) {
                        let after = self.views();
                        self.check_bounds(round, &before, &after, &report);
                    }
                    // With several targets a pair may be held by a guard
                    // on the plan made again after an earlier pair changed
                    // the hub, while the others finished.
                    let held = |r: &RunReport| {
                        r.pairs
                            .iter()
                            .any(|pair| pair.result == RunResult::StoppedByGuard)
                    };
                    if held(&report) {
                        self.stats.stopped += 1;
                        report = self
                            .w
                            .engine
                            .approve(&report, RunOptions::manual())
                            .await
                            .unwrap();
                        self.after_report(&report);
                    }
                }
                self.settle(round, report, false).await;
            }
            Some(Cut::Never) => {
                let report = self
                    .run_checked(round, "approved", RunOptions::manual().approve_everything())
                    .await;
                self.settle(round, report, true).await;
            }
            Some(cut) => {
                self.stats.interrupted += 1;
                let options = RunOptions::manual().approve_everything();
                let before_cut = self.views();
                let first_cut = self.first.clone();
                match cut {
                    Cut::Outage { side, calls } => {
                        let store = self.stores()[side].clone();
                        store.fail_after(calls, StoreError::unreachable("the network went away"));
                        let report = self.run_checked(round, "outage", options).await;
                        store.clear_faults();
                        let _ = report;
                    }
                    Cut::Lost(lost) => {
                        let store = self.stores()[lost.side].clone();
                        store.inject(lost.fault());
                        self.run_checked(round, "lost", options).await;
                        store.clear_faults();
                    }
                    Cut::Never => {}
                    Cut::Crash { calls, after } => {
                        let before = self.views();
                        // With several targets a killed run may already
                        // have been in its extra pass, which is no first
                        // run; nothing here can tell, so P8 is checked for
                        // a killed run only when there is one target.
                        let single = self.shape.targets.len() == 1;
                        let first: Vec<bool> = self.first.iter().map(|f| *f && single).collect();
                        self.w.gate.arm(calls, after);
                        let outcome = {
                            let run = self.w.engine.run(self.w.sync, options);
                            tokio::pin!(run);
                            tokio::select! {
                                biased;
                                report = &mut run => Some(report.unwrap()),
                                () = self.w.gate.tripped() => None,
                            }
                        };
                        // The process is gone; a new one starts.
                        self.w.restart();
                        let after = self.views();
                        self.check_run(round, "crash", &before, &after, &first);
                        if !self.w.db.open_runs().unwrap().is_empty() {
                            fail!(self, round, "recovery left a run open");
                        }
                        if let Some(report) = outcome {
                            self.trace_report(&report);
                            self.after_report(&report);
                        }
                        // The killed run may have finished a pair's first
                        // run before it died. The database says whether it
                        // did: the snapshot is trusted, and the ID it
                        // remembers of each top folder is the one there.
                        for i in 0..self.first.len() {
                            let pair = self.w.db.pair(self.w.pairs[i]).unwrap();
                            let other = |known: &Option<String>, s: &SimStore| {
                                known.is_some() && *known != s.top_id()
                            };
                            let still_first = pair.is_first_run()
                                || other(&pair.hub_marker, &self.w.hub)
                                || other(&pair.target_marker, &self.w.targets[i]);
                            self.first[i] = self.first[i] && still_first;
                        }
                    }
                }
                let report = self
                    .run_checked(round, "resumed", RunOptions::manual().approve_everything())
                    .await;
                // P8 across the cut: a first run that was stopped half-way
                // through replacing a file has it in trash for a moment;
                // once resumed, everything that was there is there.
                let after = self.views();
                self.check_p6(round, "cut and resumed", &before_cut, &after);
                if self.shape.targets.len() == 1 && report.pairs[0].passes <= 1 {
                    self.check_p8(round, "cut and resumed", &before_cut, &after, &first_cut);
                }
                self.settle(round, report, true).await;
            }
        }
        if self.trace {
            for (i, v) in self.views().iter().enumerate() {
                println!("  round {round} ends, side {i}:");
                for (path, content) in &v.user {
                    println!("    {path}: {:?}", String::from_utf8_lossy(content));
                }
            }
        }
        self.views().into_iter().map(|v| v.user).collect()
    }

    /// Every file in a trash is one that Ferry lists (SPEC §6.8): it can be
    /// put back, and it expires. However the run that put it there ended.
    fn check_trash_listed(&self, round: usize) {
        for (side, store) in self.stores().into_iter().enumerate() {
            // A place is listed as it was asked for. Where a store takes
            // `Docs` for `docs`, the folder may be there by the other name.
            let cased = store.abilities().has(Ability::CaseSensitive);
            let key = |path: &str| key_of(&p(path), cased);
            let listed: BTreeSet<String> = self
                .w
                .pairs
                .iter()
                .enumerate()
                .flat_map(|(i, pair)| self.w.trash(*pair).into_iter().map(move |row| (i, row)))
                .filter(|(i, row)| match row.side {
                    ferry_db::Side::Hub => side == 0,
                    ferry_db::Side::Target => side == i + 1,
                })
                .map(|(_, row)| key(&row.trash_path))
                .collect();
            for path in store.files().keys() {
                if path.starts_with(".sync-trash/") && !listed.contains(&key(path)) {
                    fail!(self, round, "side {side}: no trash lists {path}");
                }
            }
        }
    }

    /// The list the app shows (SPEC §6.15) names every folder a file skips
    /// as a whole, unless one above it is out in any case, and no other.
    fn check_known_skips(&self, round: usize) {
        let views = self.views();
        for (i, pair) in self.w.pairs.iter().enumerate() {
            if self.w.db.pair(*pair).unwrap().is_first_run() {
                continue;
            }
            let rules = &views[i + 1].rules[0];
            let known: BTreeSet<(usize, String)> = self
                .w
                .engine
                .skipped_folders(self.w.sync)
                .unwrap()
                .into_iter()
                .filter(|row| row.pair == *pair && !row.gone)
                .map(|row| {
                    (
                        usize::from(row.side == ferry_db::Side::Target),
                        key_of(&p(&row.path), !rules.fold),
                    )
                })
                .collect();
            let whole =
                |lines: &Option<Vec<String>>| lines.as_ref().is_some_and(|lines| everything(lines));
            for (side, dir, lines) in &rules.files {
                let outer = above(dir);
                let top_is_out = rules
                    .files
                    .iter()
                    .any(|(_, at, lines)| at.is_empty() && (whole(lines) || lines.is_none()));
                let reached = dir.is_empty()
                    || !top_is_out
                        && (outer.is_empty()
                            || !(rules.out(outer, true) || views[0].is_excluded(outer)));
                if whole(lines)
                    && reached
                    && !views[0].is_excluded(dir)
                    && !known.contains(&(*side, dir.clone()))
                {
                    fail!(
                        self,
                        round,
                        "pair {i} does not list {dir}, skipped by side {side}"
                    );
                }
            }
            for (side, dir) in &known {
                if !rules.files.iter().any(|(of, at, lines)| {
                    of == side && at == dir && (whole(lines) || lines.is_none())
                }) {
                    fail!(
                        self,
                        round,
                        "pair {i} lists {dir} on side {side}, not skipped"
                    );
                }
            }
        }
    }

    /// Runs until a run has nothing to do, then checks P2 and P3.
    async fn settle(&mut self, round: usize, mut report: RunReport, was_cut: bool) {
        // With several targets, SPEC §6.11 allows one extra pass and no
        // more, so a second run may still carry a change onward.
        let allowed = if was_cut || self.shape.targets.len() > 1 {
            5
        } else {
            1
        };
        let mut runs = 0;
        loop {
            // P3: a second run does nothing.
            let before = self.views();
            let next = self
                .run_checked(round, "again", RunOptions::manual().approve_everything())
                .await;
            runs += 1;
            let unchanged = before == self.views();
            if Self::quiet(&next) && unchanged {
                if runs == 1 && Self::finished(&report) {
                    self.stats.p3_checked += 1;
                }
                report = next;
                break;
            }
            if runs >= allowed {
                let diff: Vec<String> = before
                    .iter()
                    .zip(self.views())
                    .enumerate()
                    .filter(|(_, (b, a))| *b != a)
                    .map(|(i, (b, a))| {
                        format!(
                            "side {i}: {:?} -> {:?}",
                            b.user.keys().collect::<Vec<_>>(),
                            a.user.keys().collect::<Vec<_>>()
                        )
                    })
                    .collect();
                fail!(
                    self,
                    round,
                    "P3: run {runs} after a finished run still had work to do: {:?}\n{diff:?}\nfirst: {report:?}",
                    next.pairs
                );
            }
            report = next;
        }
        self.check_known_skips(round);
        self.check_trash_listed(round);
        // The preview agrees: nothing planned.
        let preview = self
            .w
            .engine
            .preview(self.w.sync, &Environment::default())
            .await
            .unwrap();
        for pair in &preview {
            match &pair.plan {
                Ok(plan) if plan.is_noop() => {}
                other => fail!(
                    self,
                    round,
                    "P3: the preview still plans something: {other:?}"
                ),
            }
        }
        // No temporary file survives a finished run.
        for (i, store) in self.stores().into_iter().enumerate() {
            if let Some(path) = store.files().keys().find(|p| p.contains(".~tmp-")) {
                fail!(
                    self,
                    round,
                    "side {i} still holds the temporary file {path}"
                );
            }
        }
        // Every trash record points at a file that is there.
        for (i, pair) in self.w.pairs.clone().into_iter().enumerate() {
            for entry in self.w.trash(pair) {
                let store = match entry.side {
                    ferry_db::Side::Hub => &self.w.hub,
                    ferry_db::Side::Target => &self.w.targets[i],
                };
                if store.get(&p(&entry.trash_path)).is_none() {
                    fail!(
                        self,
                        round,
                        "the trash record {} of pair {i} points at nothing",
                        entry.trash_path
                    );
                }
            }
        }
        // P2: two-way converges. After a run with no conflicts and no
        // skipped files, both sides are identical.
        if self.mode == SyncMode::TwoWay && report.run.result == Some(RunResult::Done) {
            let views = self.views();
            for i in 1..views.len() {
                let case = self.shape.hub.has(Ability::CaseSensitive)
                    && self.shape.targets[i - 1].has(Ability::CaseSensitive);
                let rules = &views[i].rules[0];
                // A `.syncignore` whose folder is gone from the other side
                // goes on speaking for what it leaves out where it is.
                let folders = |v: &View| -> BTreeSet<String> {
                    v.tree
                        .iter()
                        .filter(|(_, item)| item.kind == EntryKind::Folder)
                        .map(|(path, _)| key_of(path, case))
                        .chain([String::new()])
                        .collect()
                };
                let on_both: BTreeSet<String> = folders(&views[0])
                    .intersection(&folders(&views[i]))
                    .cloned()
                    .collect();
                let speaks_alone =
                    |key: &str| p(key).name() == ".syncignore" && !on_both.contains(above(key));
                let scope = |v: &View| -> BTreeMap<String, Bytes> {
                    v.user
                        .iter()
                        .filter(|(path, _)| {
                            !v.is_excluded(path)
                                && !rules.out(path, false)
                                && !speaks_alone(&key_of(&p(path), case))
                        })
                        .map(|(path, content)| (key_of(&p(path), case), content.clone()))
                        .collect()
                };
                let (hub, target) = (scope(&views[0]), scope(&views[i]));
                if hub != target {
                    let diff: Vec<&String> = hub
                        .keys()
                        .chain(target.keys())
                        .filter(|k| hub.get(*k) != target.get(*k))
                        .collect();
                    fail!(self, round, "P2: the hub and target {i} differ at {diff:?}");
                }
                // The snapshot says what is there, no more and no less.
                let rows: BTreeSet<String> = self
                    .w
                    .db
                    .load_snapshot(self.w.pairs[i - 1])
                    .unwrap()
                    .into_iter()
                    .filter(|row| row.kind == ferry_db::EntryKind::File)
                    .map(|row| row.path)
                    .filter(|path| !speaks_alone(path))
                    .collect();
                let files: BTreeSet<String> = hub.into_keys().collect();
                if rows != files {
                    let diff: Vec<&String> = rows.symmetric_difference(&files).collect();
                    fail!(
                        self,
                        round,
                        "the snapshot of pair {i} is out of step at {diff:?}"
                    );
                }
            }
            self.stats.p2_checked += 1;
        }
    }
}

/// Plays a whole history. With an interruption, stops after that round.
async fn play(shape: &Shape, interrupt: Option<Interrupt>) -> Played {
    let mut driver = Driver::new(shape);
    let mut states = Vec::new();
    for round in 0..shape.rounds {
        let cut = interrupt.filter(|i| i.round == round).map(|i| i.cut);
        states.push(driver.round(round, cut).await);
        if interrupt.is_some_and(|i| i.round == round) {
            break;
        }
    }
    Played {
        states,
        stats: driver.stats,
        collisions: driver.collisions(),
    }
}

/// What a history came to.
struct Played {
    /// The user's files on every side, after each round played.
    states: Vec<Vec<BTreeMap<String, Bytes>>>,
    stats: Stats,
    /// The names that had lost a name collision (SPEC §6.5) when the last
    /// round played ended: the target, and the name as spelled.
    collisions: BTreeSet<(usize, String)>,
}

/// The keys at which two histories gave a target different names out of
/// several that collide: both report a collision there, and not of the
/// same names.
///
/// A name a target already holds keeps its place (SPEC §6.5), so two
/// histories that reach the same files report the same collisions. They
/// can differ in one way only. When two colliding names are both new to
/// a target, it is given the first in sort order if its pair meets them
/// together, and whichever it met first if a kill and a second start put
/// a meeting between their arrivals (SPEC §6.20, 22; the test
/// `spec_6_20_of_two_new_colliding_names_the_one_a_target_gets_depends_on_the_order`
/// in `engine.rs` plays both by hand). Then each history reports the
/// name the other one kept.
fn given_differently(
    whole: &BTreeSet<(usize, String)>,
    cut: &BTreeSet<(usize, String)>,
) -> BTreeSet<String> {
    let by_key = |set: &BTreeSet<(usize, String)>| -> BTreeMap<(usize, String), BTreeSet<String>> {
        let mut map: BTreeMap<(usize, String), BTreeSet<String>> = BTreeMap::new();
        for (pair, path) in set {
            map.entry((*pair, key_of(&p(path), false)))
                .or_default()
                .insert(path.clone());
        }
        map
    };
    let (whole, cut) = (by_key(whole), by_key(cut));
    whole
        .iter()
        .filter(|(at, names)| cut.get(*at).is_some_and(|other| other != *names))
        .map(|((_, key), _)| key.clone())
        .collect()
}

/// Whether `key` is one of `roots` or below one.
fn under(roots: &BTreeSet<String>, key: &str) -> bool {
    roots.iter().any(|root| {
        key == root
            || key
                .strip_prefix(root.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// What the first run of a round asks of the stores, uninterrupted.
struct Calls {
    /// How many calls there are.
    all: i64,
    /// Every call that changes something: the store, the operation, and how
    /// many calls of that operation came to that store before it.
    changing: Vec<(usize, Op, u64)>,
}

async fn calls_of_round(shape: &Shape, round: usize) -> Calls {
    let mut driver = Driver::new(shape);
    for r in 0..round {
        driver.round(r, None).await;
    }
    // The same preparation the round itself would do, then one run.
    let mut rng = Rng::new(shape.seed ^ ((round as u64 + 1) << 40));
    driver
        .w
        .set_clock(common::T0 + 3_600_000 * (round as i64 + 1));
    driver.meddle(round, &mut rng).await;
    driver.edits(round, &mut rng).await;
    driver.ignore_edits(round).await;
    for store in driver.stores() {
        store.take_log();
    }
    let before = driver.w.gate.calls();
    driver
        .w
        .engine
        .run(driver.w.sync, RunOptions::manual().approve_everything())
        .await
        .unwrap();
    let mut changing = Vec::new();
    for (side, store) in driver.stores().into_iter().enumerate() {
        for op in Lost::OPS {
            changing.extend((0..store.count(op) as u64).map(|calls| (side, op, calls)));
        }
    }
    Calls {
        all: driver.w.gate.calls() - before,
        changing,
    }
}

/// P4: stopping after any action and running again reaches the same end
/// state as never having stopped.
async fn check_p4(shape: &Shape, whole: &Played, interrupt: Interrupt) -> Stats {
    let cut = play(shape, Some(interrupt)).await;
    let (cut_states, mut stats) = (cut.states, cut.stats);
    let (clean, whole_conflicts) = (&whole.states, whole.stats.round_conflicts);
    let round = interrupt.round;
    // With several targets, the pairs meet the hub one after another, and
    // where two targets disagree about a file the outcome depends on the
    // order (SPEC §6.11). An outage of one target leaves that pair
    // waiting while the others run; a kill part-way through a later pair
    // has the earlier pairs meet a half-changed hub when the run resumes.
    // Either way the order is another, and a conflict between targets may
    // fall another way (SPEC §6.20, 22). Every promise was still checked
    // along the way; "the same end state" is compared only where the
    // order cannot matter: one target, or a kill in a round without
    // conflicts.
    if shape.targets.len() > 1
        && (matches!(interrupt.cut, Cut::Outage { .. })
            || whole_conflicts > 0
            || stats.round_conflicts > 0)
    {
        stats.p4_order += 1;
        return stats;
    }
    let (expected, got) = (&clean[round], &cut_states[round]);
    // A name collision (SPEC §6.5) raises no conflict, and the name a
    // target already holds keeps its place whatever the order, so what
    // lies below a collision is compared like everything else (seed 2689
    // is what the older rule, first in sort order, made of it). One case
    // is left out, and only with several targets: two colliding names
    // both new to a target, which the two histories gave it in different
    // orders. See `given_differently`.
    let unordered: BTreeSet<String> = if shape.targets.len() > 1 {
        given_differently(&whole.collisions, &cut.collisions)
    } else {
        BTreeSet::new()
    };
    // Where a side ignores case, which spelling a new folder gets depends
    // on what was there when it was made (SPEC §6.20, 4): `Docs` or
    // `docs` is one folder to such a pair, and is compared as one.
    let cased = shape.hub.has(Ability::CaseSensitive)
        && shape.targets.iter().all(|t| t.has(Ability::CaseSensitive));
    let fold = |files: &BTreeMap<String, Bytes>| -> BTreeMap<String, Bytes> {
        files
            .iter()
            .filter(|(path, _)| !under(&unordered, &key_of(&p(path), false)))
            .map(|(path, content)| (key_of(&p(path), cased), content.clone()))
            .collect()
    };
    if !unordered.is_empty() {
        stats.p4_collisions += 1;
    }
    // One target brings a new `.syncignore` and another a file it leaves
    // out. A third is given the file if its pair meets the hub between the
    // two, and in no case once the patterns are there: the order of targets
    // again (SPEC §6.20, 22). Such a file is the hub's, word for word, or is
    // not there, and the hub itself is compared like everything else.
    let late_to_leave = |side: usize, path: &str| {
        if shape.targets.len() < 2 || side == 0 || expected[0] != got[0] {
            return false;
        }
        let hub = &got[0];
        let says = |dir: &str| {
            let file = if dir.is_empty() {
                ".syncignore".to_owned()
            } else {
                format!("{dir}/.syncignore")
            };
            let text = String::from_utf8(hub.get(&file)?.to_vec()).ok()?;
            let lines: Vec<String> = text
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_owned)
                .collect();
            let rest = path[dir.len()..].trim_start_matches('/');
            Rules::line_says(&lines, rest, false)
        };
        let mut dir = above(path);
        let out = loop {
            match says(dir) {
                Some(out) => break out,
                None if dir.is_empty() => break false,
                None => dir = above(dir),
            }
        };
        out && [&expected[side], &got[side]].into_iter().all(|files| {
            files
                .get(path)
                .is_none_or(|text| hub.get(path) == Some(text))
        })
    };
    for (i, (a, b)) in expected.iter().zip(got).enumerate() {
        let (a, b) = (&fold(a), &fold(b));
        if a != b {
            let diff: Vec<String> = a
                .keys()
                .chain(b.keys())
                .filter(|k| a.get(*k) != b.get(*k) && !late_to_leave(i, k))
                .map(|k| {
                    format!(
                        "{k}: uninterrupted {:?}, interrupted {:?}",
                        a.get(k).map(|c| String::from_utf8_lossy(c).into_owned()),
                        b.get(k).map(|c| String::from_utf8_lossy(c).into_owned())
                    )
                })
                .collect();
            if diff.is_empty() {
                stats.p4_order += 1;
                return stats;
            }
            panic!(
                "\n\nseed {} round {round}: P4: after {:?}, side {i} ends differently:\n  {}\n\n\
                 replay: make test-scenarios ONLY={}\n",
                shape.seed,
                interrupt.cut,
                diff.join("\n  "),
                shape.seed
            );
        }
    }
    stats.p4_checked += 1;
    stats
}

/// One seed: the history uninterrupted, then again cut short at a point
/// the seed chooses, by an outage and by a kill.
async fn scenario(seed: u64, exhaustive: bool) -> Stats {
    scenario_cut(seed, exhaustive, &[]).await
}

/// As [`scenario`], and with `pinned` not empty and `exhaustive` false,
/// cut at exactly those points.
async fn scenario_cut(seed: u64, exhaustive: bool, pinned: &[Cut]) -> Stats {
    let shape = Shape::of(seed);
    let mut stats = play(&shape, None).await.stats;
    let mut rng = Rng::new(seed ^ 0xC0FFEE);
    let round = rng.below(shape.rounds);
    let Calls {
        all: calls,
        changing,
    } = calls_of_round(&shape, round).await;
    let sides = shape.targets.len() + 1;
    // What the cut runs are compared with: the same history, with the
    // chosen round's run started the same way and left to finish.
    let never = Interrupt {
        round,
        cut: Cut::Never,
    };
    let whole = play(&shape, Some(never)).await;
    stats.add(&whole.stats);
    let cuts: Vec<Cut> = if let Some(cut) = one_cut() {
        vec![cut]
    } else if !exhaustive && !pinned.is_empty() {
        pinned.to_vec()
    } else if exhaustive {
        // Every possible number of operations, both ways of dying.
        (0..=calls)
            .flat_map(|n| {
                [
                    Cut::Crash {
                        calls: n,
                        after: false,
                    },
                    Cut::Crash {
                        calls: n,
                        after: true,
                    },
                    Cut::Outage {
                        side: (n as usize) % sides,
                        calls: n as u64,
                    },
                ]
            })
            .chain(changing.iter().flat_map(|(side, op, calls)| {
                [Answer::Silence, Answer::Refusal, Answer::Damage]
                    .into_iter()
                    .flat_map(move |answer| {
                        [false, true].map(|lasting| {
                            Cut::Lost(Lost {
                                side: *side,
                                op: *op,
                                calls: *calls,
                                answer,
                                lasting,
                            })
                        })
                    })
            }))
            .collect()
    } else {
        let at = |rng: &mut Rng| rng.below(calls.max(1) as usize + 1) as i64;
        let mut cuts = vec![
            Cut::Crash {
                calls: at(&mut rng),
                after: rng.chance(50),
            },
            Cut::Crash {
                calls: at(&mut rng),
                after: rng.chance(50),
            },
            Cut::Outage {
                side: rng.below(sides),
                calls: at(&mut rng) as u64,
            },
        ];
        // One answer lost, and every answer from some point on.
        for lasting in [false, true] {
            if !changing.is_empty() {
                let (side, op, calls) = *rng.pick(&changing);
                let answer = *rng.pick(&[
                    Answer::Silence,
                    Answer::Silence,
                    Answer::Refusal,
                    Answer::Refusal,
                    Answer::Damage,
                ]);
                cuts.push(Cut::Lost(Lost {
                    side,
                    op,
                    calls,
                    answer,
                    lasting,
                }));
            }
        }
        cuts
    };
    for cut in cuts {
        let cut = Interrupt { round, cut };
        stats.add(&check_p4(&shape, &whole, cut).await);
    }
    stats
}

/// `FERRY_SCENARIO_CUT`: the one cut to play when a seed is replayed, as
/// `crash:<calls>:before`, `crash:<calls>:after` or
/// `outage:<side>:<calls>` or
/// `lost:<side>:<operation>:<calls>:<answer>:<once or lasting>`, in place of
/// every cut there is.
fn one_cut() -> Option<Cut> {
    let text = std::env::var("FERRY_SCENARIO_CUT").ok()?;
    let parts: Vec<&str> = text.split(':').collect();
    match parts.as_slice() {
        ["crash", calls, when] => Some(Cut::Crash {
            calls: calls.parse().ok()?,
            after: *when == "after",
        }),
        ["outage", side, calls] => Some(Cut::Outage {
            side: side.parse().ok()?,
            calls: calls.parse().ok()?,
        }),
        ["lost", side, op, calls, answer, times] => Some(Cut::Lost(Lost {
            side: side.parse().ok()?,
            op: Lost::OPS
                .into_iter()
                .find(|known| format!("{known:?}").eq_ignore_ascii_case(op))?,
            calls: calls.parse().ok()?,
            answer: [Answer::Silence, Answer::Refusal, Answer::Damage]
                .into_iter()
                .find(|known| format!("{known:?}").eq_ignore_ascii_case(answer))?,
            lasting: *times == "lasting",
        })),
        _ => None,
    }
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn runtime() -> tokio::runtime::Runtime {
    // One thread, so that a seed plays the same way every time.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn report(what: &str, seeds: u64, stats: &Stats, started: Instant) {
    println!(
        "{what}: {seeds} seeds, {} runs ({} cut short, {} stopped by a guard), {} items applied, \
         {} conflicts; checked P2 {} times, P3 {}, P4 {} (and {} cut runs with several targets \
         in conflict, where only the promises were checked, not the end state; {} of the P4 \
         checks left out what lies below two colliding names that were both new to a target \
         and reached it in another order), \
         P9 bound {}; first runs that went ahead unasked and only added {}, that stopped to ask {}; \
         top folders swapped for another {} where the store gives IDs and {} where it gives none; \
         sides emptied before a run {}, pairs then checked to carry no deletion across unasked {}; \
         .syncignore files put, changed or taken away {}, files left alone because of one {}; \
         {:.1}s",
        stats.runs,
        stats.interrupted,
        stats.stopped,
        stats.items,
        stats.conflicts,
        stats.p2_checked,
        stats.p3_checked,
        stats.p4_checked,
        stats.p4_order,
        stats.p4_collisions,
        stats.p9_bounded,
        stats.first_unasked,
        stats.first_asked,
        stats.swapped_with_id,
        stats.swapped_without_id,
        stats.emptied,
        stats.emptied_checked,
        stats.ignore_edits,
        stats.left_alone,
        started.elapsed().as_secs_f64()
    );
}

/// The nine promises over generated histories. The bounded subset every
/// `cargo test` runs; `make test-scenarios` runs it for longer.
#[test]
fn the_promises_hold_over_generated_histories() {
    let started = Instant::now();
    let rt = runtime();
    let mut total = Stats::default();
    if let Some(seed) = env_u64("FERRY_SCENARIO_SEED") {
        println!("seed {seed}: {:?}", Shape::of(seed));
        total.add(&rt.block_on(scenario(seed, true)));
        report("replayed", 1, &total, started);
        return;
    }
    let base = env_u64("FERRY_SCENARIO_BASE").unwrap_or(1);
    let seconds = env_u64("FERRY_SCENARIO_SECONDS");
    let count = env_u64("FERRY_SCENARIO_COUNT").unwrap_or(60);
    let mut seeds = 0;
    loop {
        let seed = base + seeds;
        match seconds {
            Some(limit) if started.elapsed() >= Duration::from_secs(limit) => break,
            None if seeds >= count => break,
            _ => {}
        }
        total.add(&rt.block_on(scenario(seed, false)));
        seeds += 1;
    }
    report("scenarios", seeds, &total, started);
    println!(
        "seeds {base}..{} (replay one with: make test-scenarios ONLY=<n>)",
        base + seeds
    );
    assert!(total.p2_checked > 0 && total.p3_checked > 0 && total.p4_checked > 0);
}

/// Histories that once broke a promise, with the cut that did it. Every
/// `cargo test` plays each at that cut; `make test-scenarios` plays each
/// cut at every store call.
const ONCE_FAILED: &[(u64, Cut, &str)] = &[
    (
        2689,
        Cut::Crash {
            calls: 57,
            after: true,
        },
        "three targets, one of which ignores case: `Docs/` reaches the hub from the third \
         while `docs/s.txt` changes on the second. Under the rule of the time, first in sort \
         order, which version the first held under the name it stopped following depended on \
         the order the pairs met the hub. Now the name it holds keeps its place, and the end \
         states are compared there again (SPEC §6.5; §6.20, 22)",
    ),
    (
        1_798_045_758,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "a file put where a synced folder was; the run was killed after the folder's file \
         reached trash and before its row was dropped, and the next run took the emptied \
         folder for one that still held something and kept both (SPEC §6.20, 10)",
    ),
    (
        1984,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "a `.syncignore` that leaves out something in its own folder, and the folder deleted on \
         the other side: the file brought the folder back by itself, and the next run took it \
         for one deleted there and put the hub's in the trash (SPEC §6.14)",
    ),
    (
        3211,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "a file on the hub where the target has a folder with something a `.syncignore` leaves \
         out: keeping both renamed the folder, and what was left out with it (SPEC §6.14)",
    ),
    (
        51431,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "the copies of a skipped folder removed where the target held a file of the folder's \
         name: the file was deleted for an emptied folder (SPEC §6.15)",
    ),
    (
        51543,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "a `.syncignore` emptied on one side: the empty file silenced the other side's patterns \
         although it was not carried over them (SPEC §6.14)",
    ),
    (
        1_798_803_652,
        Cut::Crash {
            calls: 12,
            after: true,
        },
        "a `.syncignore` deleted on the hub, whose copy on a target no longer spoke, while \
         another target brought a new one that left out the same folder: what the run synced \
         in between looked left out before it and after it. The check was wrong, not the \
         engine (SPEC §6.14)",
    ),
    (
        1_798_883_739,
        Cut::Outage { side: 0, calls: 6 },
        "a `.syncignore` with `*` and `!a.txt`, and `a.txt` edited on both sides: the conflict \
         copy's own name is left out, and it went to the hub all the same, unless the run was \
         cut before that (SPEC §6.14)",
    ),
    (
        1_798_992_744,
        Cut::Outage { side: 0, calls: 12 },
        "the hub emptied, with a `.syncignore` that had left everything out. The first target \
         filled it again, and the second had another version of one file: the hub's won by the \
         rule, and the old one went to the trash. The check called that a deletion carried \
         across; a file that is replaced is not one. The check was wrong, not the engine \
         (SPEC §6.9, §6.15)",
    ),
    (
        1_798_999_935,
        Cut::Outage { side: 0, calls: 12 },
        "a `.syncignore` deleted on the hub and resumed on the second target. The first \
         target's copy no longer spoke and went to the trash, a file it had left out was \
         settled, and the second target's file then came back to all three with the same \
         words. The check took it for one that had spoken all along. The check was wrong, not \
         the engine (SPEC §6.14)",
    ),
    (
        1_798_884_032,
        Cut::Outage { side: 1, calls: 17 },
        "a file on its way from a mounted disk to the trash, and the store away in between: \
         the copy under its hidden name stayed, and nothing remembered it (SPEC §6.13)",
    ),
    (
        31,
        Cut::Lost(Lost {
            side: 0,
            op: Op::Write,
            calls: 0,
            answer: Answer::Silence,
            lasting: false,
        }),
        "a store that copies and replaces in one step: a file was overwritten and the \
         answer lost, and the copy of the old version was deleted from the trash as if \
         nothing had happened (SPEC §6.8)",
    ),
    (
        14,
        Cut::Lost(Lost {
            side: 1,
            op: Op::Write,
            calls: 0,
            answer: Answer::Silence,
            lasting: true,
        }),
        "the same, with every answer lost from there on",
    ),
    (
        17,
        Cut::Lost(Lost {
            side: 0,
            op: Op::Copy,
            calls: 0,
            answer: Answer::Refusal,
            lasting: false,
        }),
        "the copy to the trash was made, and called taken by the second request for it: \
         every further name was taken in the same way, and the file could not be replaced \
         that day (SPEC §6.8)",
    ),
    (
        42,
        Cut::Lost(Lost {
            side: 1,
            op: Op::Copy,
            calls: 0,
            answer: Answer::Refusal,
            lasting: false,
        }),
        "a conflict copy on a store that cannot rename, made and not heard of: it was made \
         again under a second name (SPEC §6.7)",
    ),
    (
        21294,
        Cut::Lost(Lost {
            side: 1,
            op: Op::Delete,
            calls: 0,
            answer: Answer::Refusal,
            lasting: true,
        }),
        "a conflict copy whose original was gone unheard, and whose name was filled again: \
         the next run took that file for the original, deleted it, and carried the deletion \
         over (SPEC §6.13)",
    ),
    (
        20183,
        Cut::Lost(Lost {
            side: 1,
            op: Op::Write,
            calls: 0,
            answer: Answer::Silence,
            lasting: true,
        }),
        "a folder kept as a conflict copy on a store that cannot rename: each try left an \
         empty one and took the next name (SPEC §6.7)",
    ),
    (
        33696,
        Cut::Lost(Lost {
            side: 1,
            op: Op::Write,
            calls: 0,
            answer: Answer::Damage,
            lasting: true,
        }),
        "a folder renamed on one side, with a `.syncignore` that brings names back: the \
         file went to the trash before what only it brought in was copied (SPEC §6.14)",
    ),
    (
        31779,
        Cut::Crash {
            calls: 105,
            after: true,
        },
        "the same with a folder that was deleted, and the run killed between the two",
    ),
    (
        31,
        Cut::Outage { side: 1, calls: 13 },
        "a file that reached the trash while the store went away was listed nowhere: it could \
         not be put back, and never expired (SPEC §6.8)",
    ),
    (
        1_798_887_087,
        Cut::Outage { side: 0, calls: 12 },
        "a store that ignores case, read by its change feed: `docs` was removed as `Docs`, and \
         the kept listing held on to it, so that the run was finished with the folder still on \
         the other side (SPEC §6.23)",
    ),
    (
        1_799_001_240,
        Cut::Outage { side: 0, calls: 12 },
        "the same, by another history",
    ),
    (
        54295,
        Cut::Crash {
            calls: 83,
            after: true,
        },
        "a `.syncignore` deleted on the hub: the target's copy no longer spoke, a file it had \
         left out was renamed as a conflict copy, and the run was killed before it came to \
         the copy. The check took the copy for one that spoke. The check was wrong, not the \
         engine (SPEC §6.14)",
    ),
    (
        52607,
        Cut::Crash {
            calls: 169,
            after: true,
        },
        "one target brought a new `.syncignore` and another a file it leaves out: the third \
         got the file or not, by the order in which the pairs met the hub (SPEC §6.20, 22)",
    ),
    (
        1_798_998_720,
        Cut::Outage { side: 0, calls: 12 },
        "a store that holds no empty folders, read by its change feed: the last file of `thing/` \
         went, and with it the folder, of which the feed said nothing. A file `thing` was then \
         taken for a conflict with a folder that was not there (SPEC §6.23)",
    ),
    (
        36531,
        Cut::Outage { side: 1, calls: 8 },
        "the same, in an add-only sync",
    ),
    (
        55215,
        Cut::Outage { side: 1, calls: 8 },
        "the same, and the run had said that it was done",
    ),
    (
        1_799_011_727,
        Cut::Crash {
            calls: 30,
            after: false,
        },
        "`Docs` lost its last file, and the run was killed before it removed the folder: the \
         empty one kept the name, and `docs/s.txt` was not copied (SPEC §6.5)",
    ),
    (
        1_798_886_052,
        Cut::Outage { side: 0, calls: 24 },
        "a file went to the trash on another disk, and the hub went away in between: the copy \
         under its hidden name stayed, remembered by nobody (SPEC §6.13)",
    ),
];

/// The seeds in [`ONCE_FAILED`] still hold.
#[test]
fn histories_that_once_failed_still_hold() {
    if env_u64("FERRY_SCENARIO_SEED").is_some() {
        return;
    }
    let started = Instant::now();
    let rt = runtime();
    let everywhere = env_u64("FERRY_SCENARIO_EXHAUSTIVE").is_some();
    let mut total = Stats::default();
    for (seed, cut, _why) in ONCE_FAILED {
        let one = rt.block_on(scenario_cut(*seed, everywhere, &[*cut]));
        // Its cut run came and was looked at: to the end state, or, with
        // several targets in conflict, for the promises alone.
        assert!(
            one.p4_checked + one.p4_order > 0,
            "seed {seed}: its cut run was never checked"
        );
        total.add(&one);
    }
    report(
        "histories that once failed",
        ONCE_FAILED.len() as u64,
        &total,
        started,
    );
}

/// P4, exhaustively: a run cut after every possible number of store
/// calls, by a kill before the call, a kill after it, and an outage.
///
/// `cargo test` does this for a few short histories; `make test-scenarios`
/// for more and longer ones (`FERRY_SCENARIO_EXHAUSTIVE`, and
/// `FERRY_SCENARIO_MAX_CALLS` for the longest run it will cut everywhere).
#[test]
fn interruption_is_safe_at_every_possible_point() {
    let started = Instant::now();
    let rt = runtime();
    let mut total = Stats::default();
    if env_u64("FERRY_SCENARIO_SEED").is_some() {
        return;
    }
    let base = env_u64("FERRY_SCENARIO_BASE").unwrap_or(1) + 1000;
    let count = env_u64("FERRY_SCENARIO_EXHAUSTIVE").unwrap_or(3);
    let max_calls = env_u64("FERRY_SCENARIO_MAX_CALLS").unwrap_or(60) as i64;
    let mut seed = base;
    let mut done = 0;
    let mut seeds = Vec::new();
    while done < count && seed < base + 10_000 {
        // A history whose chosen run is longer than the limit is left
        // for the long run.
        let shape = Shape::of(seed);
        let round = Rng::new(seed ^ 0xC0FFEE).below(shape.rounds);
        let calls = rt.block_on(calls_of_round(&shape, round)).all;
        if calls <= max_calls {
            total.add(&rt.block_on(scenario(seed, true)));
            seeds.push(seed);
            done += 1;
        }
        seed += 1;
    }
    report("exhaustive interruption", done, &total, started);
    println!("seeds {seeds:?}");
    assert!(total.p4_checked > 0);
}
