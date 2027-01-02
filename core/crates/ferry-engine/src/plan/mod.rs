//! The planner: a pure function from two listings, a snapshot and a sync's
//! settings to a plan (ARCHITECTURE §1).
//!
//! It performs no I/O and reads no clock, which is what lets thousands of
//! generated scenarios run in seconds. Everything it decides is one of the
//! rules of SPEC §6, and every item it emits says which.
//!
//! # How a pair is planned
//!
//! 1. **Scope.** Each listing is reduced to the paths the sync covers:
//!    Ferry's own names, filtered paths and exclusions are dropped
//!    (SPEC §6.14, §6.15); links are reported and special files ignored
//!    (SPEC §6.3); names that collide by case or Unicode form are settled,
//!    the name already there keeping its place (SPEC §6.5). A path the
//!    planner cannot see properly is *blocked*: no action is ever planned
//!    for it or below it.
//! 2. **Keys.** Each path gets a key: its NFC form, case-folded when either
//!    side ignores case. The snapshot is keyed the same way.
//! 3. **Renames** are recognised by stable ID (SPEC §6.4).
//! 4. **Type changes**, a file on one side and a folder on the other, are
//!    settled for whole subtrees (SPEC §6.3).
//! 5. **Every remaining key** is classified per side against its own
//!    snapshot record (SPEC §6.1) and looked up in the table of SPEC §6.2.
//! 6. **Folders** emptied by the plan are removed (SPEC §6.3).
//! 7. **Guards** are evaluated over the finished plan (SPEC §6.9).

mod types;

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ferry_db::{
    ConflictKind, ConflictResolution, ConflictRule, EntryKind as RowKind, Side, SideState,
    SnapshotChange, SnapshotEntry, SyncMode,
};
use ferry_store::{Abilities, Ability, Entry, EntryKind, RelPath, Timestamp};

use crate::filter::{
    Filter, FilterMemo, Standing, is_ignore_name, is_internal_name, skips_everything,
};
use crate::names::{conflict_name, join, split_parent};

pub use types::{
    Action, Compare, Excluded, Guard, IgnoreFile, Limits, Moved, PairInput, Plan, PlanIssue,
    PlanItem, PlanSummary, Reason, SideInput, SkippedFolder, db_hash, hash_kind, side_state,
};

/// The key a path has in a pair's snapshot (SPEC §6.5): its NFC form,
/// case-folded unless both sides tell case apart.
#[must_use]
pub fn key_of(path: &RelPath, case_sensitive: bool) -> String {
    path.key(case_sensitive).as_str().to_owned()
}

/// Whether a pair keys its paths with case (both sides tell `a` from `A`).
#[must_use]
pub fn pair_case_sensitive(hub: &Abilities, target: &Abilities) -> bool {
    hub.has(Ability::CaseSensitive) && target.has(Ability::CaseSensitive)
}

/// Whether a file on one side is unchanged since its snapshot record
/// (SPEC §6.1).
///
/// The size must match, and then the best evidence that both the record
/// and the listing carry decides: the version tag; else the modified time,
/// to within two seconds; else the content hash. A store that offers none
/// of the three can only be judged by size.
#[must_use]
pub fn unchanged(entry: &Entry, record: &SideState, hash: Option<&ferry_db::ContentHash>) -> bool {
    if entry.size != record.size {
        return false;
    }
    if let (Some(now), Some(then)) = (&entry.version, &record.version) {
        return now.as_str() == then;
    }
    if let (Some(now), Some(then)) = (entry.modified, record.modified) {
        return now.same_as(Timestamp::from_millis(then));
    }
    if let (Some(now), Some(then)) = (&entry.hash, hash)
        && hash_kind(now.algorithm) == then.kind
    {
        return now.digest.as_ref() == then.digest.as_slice();
    }
    true
}

/// What two files' details say about their contents, without reading
/// either (SPEC §6.1, §6.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Likeness {
    /// The same content.
    Same,
    /// Different content.
    Different,
    /// The details cannot say.
    Unknown,
}

/// Compares two files by size, then by hash where both stores supply one
/// of the same kind, then by modified time to within two seconds.
#[must_use]
pub fn likeness(hub: &Entry, target: &Entry) -> Likeness {
    if hub.size != target.size {
        return Likeness::Different;
    }
    if let (Some(a), Some(b)) = (&hub.hash, &target.hash)
        && a.algorithm == b.algorithm
    {
        return if a.digest == b.digest {
            Likeness::Same
        } else {
            Likeness::Different
        };
    }
    if let (Some(a), Some(b)) = (hub.modified, target.modified)
        && a.same_as(b)
    {
        return Likeness::Same;
    }
    Likeness::Unknown
}

/// Whether both stores supply a hash of one kind and the two agree. Only
/// this is proof without reading; a matching size and time is not.
fn same_by_hash(hub: &Entry, target: &Entry) -> bool {
    hub.size == target.size
        && matches!(
            (&hub.hash, &target.hash),
            (Some(a), Some(b)) if a.algorithm == b.algorithm && a.digest == b.digest
        )
}

#[derive(Clone, Debug)]
enum Node<'a> {
    File(&'a Entry),
    Folder { actual: String },
}

#[derive(Debug, Default)]
struct SideMap<'a> {
    /// Keyed by a shared string: the planner walks every key of both
    /// sides while it changes itself, and a shared key is a count to
    /// raise where an owned one was the whole path to copy, for every
    /// file of both sides (SPEC §23).
    nodes: HashMap<Arc<str>, Node<'a>>,
    /// How many entries of any kind each folder holds, by the folder's
    /// path as found. Counts what the sync does not cover too, because a
    /// folder holding such a thing is not empty.
    raw_children: HashMap<String, u32>,
    /// Folders, by path as found, that hold something at any depth that
    /// is left out of the sync.
    holds_left_out: HashSet<String>,
    /// The same, for what was left out by hand or by a `.syncignore`.
    holds_skipped: HashSet<String>,
    files: u64,
}

/// Adds every folder above `path` to `set`.
fn mark_above(set: &mut HashSet<String>, path: &str) {
    let mut at = path;
    loop {
        at = split_parent(at).0;
        if at.is_empty() || !set.insert(at.to_owned()) {
            return;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Absent,
    New,
    Unchanged,
    Changed,
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mixed {
    /// The file's side trashes its file; the folder then syncs as new.
    TrashFile { file_side: Side },
    /// The folder's side loses its (wholly synced, unchanged) folder; the
    /// file then syncs as new.
    RemoveFolder { file_side: Side },
    /// Keep both: the target's item is renamed aside.
    KeepBoth,
    /// Left for the user.
    Open,
}

struct Scope<'a> {
    memo: FilterMemo<'a>,
    exclusions: &'a [Excluded],
}

impl Scope<'_> {
    fn standing(&mut self, key: &str, is_dir: bool) -> Standing {
        if self.exclusions.iter().any(|x| x.covers(key)) {
            return Standing::Out;
        }
        self.memo.standing(key, is_dir)
    }

    /// Whether somebody left this out in so many words, by hand or in a
    /// `.syncignore`, and not the built-in list or the sync's own text:
    /// those are about litter, which goes where its folder goes.
    fn left_out_on_purpose(&mut self, key: &str, is_dir: bool) -> bool {
        self.memo.skips(key)
            || self.exclusions.iter().any(|x| x.covers(key))
            || self.memo.left_out_by_file(key, is_dir)
    }
}

/// One reading of a side's listing (see `Planner::build_side`).
struct SideRead<'a> {
    map: SideMap<'a>,
    /// Keys nothing is planned for or below.
    blocked: Vec<String>,
    /// Folders an earlier run owes the removal of: the key, the path, and
    /// whether another name contends with it.
    owed: Vec<(String, String, bool)>,
    /// The names found contending for one key: the key, the name that
    /// held it in this reading, and the one that came after.
    contests: Vec<(String, &'a Entry, &'a Entry)>,
}

struct Planner<'a> {
    input: &'a PairInput<'a>,
    case_sensitive: bool,
    empty_dirs: bool,
    hub: SideMap<'a>,
    target: SideMap<'a>,
    snap: HashMap<&'a str, &'a SnapshotEntry>,
    snap_files: u64,
    blocked: HashSet<String>,
    shadow: HashSet<String>,
    handled: HashSet<String>,
    claimed: HashSet<String>,
    doomed: HashSet<String>,
    /// Folders whose removal an earlier run still owes, by side and key.
    owed: HashSet<(Side, String)>,
    dir_candidates: Vec<(Side, String, String, bool)>,
    /// `.syncignore` files whose folder the other side does not have: the
    /// key, the side without it, the file, and why it would be sent.
    ignore_alone: Vec<(String, Side, Entry, Reason)>,
    /// The keys of every folder each side lists, made when first asked for.
    listed_folders: [OnceCell<HashSet<String>>; 2],
    asked: HashSet<String>,
    /// What is left out of this pair, the `.syncignore` files included.
    filter: Filter,
    plan: Plan,
}

/// Plans one pair. Pure and deterministic: the same input gives the same
/// plan, item for item.
#[must_use]
pub fn plan_pair(input: &PairInput<'_>) -> Plan {
    let case_sensitive = pair_case_sensitive(&input.hub.abilities, &input.target.abilities);
    let mut planner = Planner {
        input,
        case_sensitive,
        empty_dirs: input.hub.abilities.has(Ability::EmptyFolders)
            && input.target.abilities.has(Ability::EmptyFolders),
        hub: SideMap::default(),
        target: SideMap::default(),
        snap: HashMap::new(),
        snap_files: 0,
        blocked: HashSet::new(),
        shadow: HashSet::new(),
        handled: HashSet::new(),
        claimed: HashSet::new(),
        doomed: HashSet::new(),
        owed: HashSet::new(),
        dir_candidates: Vec::new(),
        ignore_alone: Vec::new(),
        listed_folders: [OnceCell::new(), OnceCell::new()],
        asked: HashSet::new(),
        filter: Filter::empty(),
        plan: Plan {
            first_run: input.first_run,
            ..Plan::default()
        },
    };
    planner.run();
    planner.plan
}

fn covered(set: &HashSet<String>, key: &str, include_self: bool) -> bool {
    if set.is_empty() {
        return false;
    }
    if include_self && set.contains(key) {
        return true;
    }
    let mut at = key;
    while let Some(cut) = at.rfind('/') {
        at = &at[..cut];
        if set.contains(at) {
            return true;
        }
    }
    false
}

fn depth(path: &str) -> usize {
    if path.is_empty() {
        0
    } else {
        path.bytes().filter(|b| *b == b'/').count() + 1
    }
}

impl<'a> Planner<'a> {
    fn side(&self, side: Side) -> &SideMap<'a> {
        match side {
            Side::Hub => &self.hub,
            Side::Target => &self.target,
        }
    }

    fn abilities(&self, side: Side) -> &Abilities {
        match side {
            Side::Hub => &self.input.hub.abilities,
            Side::Target => &self.input.target.abilities,
        }
    }

    fn run(&mut self) {
        let filter = self.lay_ignore_files();
        let mut scope = Scope {
            memo: FilterMemo::new(&filter),
            exclusions: self.input.exclusions,
        };
        self.name_skipped(&mut scope);
        if self.input.first_run {
            // SPEC §6.10: no trustworthy snapshot. Whatever rows an
            // interrupted first run left are set aside; every one that is
            // still true is written again by this plan.
            if !self.input.snapshot.is_empty() {
                self.plan
                    .bookkeeping
                    .push(SnapshotChange::ForgetTree(String::new()));
            }
        } else {
            for row in self.input.snapshot {
                let is_dir = row.kind == RowKind::Folder;
                match scope.standing(&row.path, is_dir) {
                    Standing::In => {}
                    Standing::Out => {
                        // SPEC §6.14: a path that becomes excluded is
                        // dropped from the snapshot and left alone on both
                        // sides.
                        self.plan
                            .bookkeeping
                            .push(SnapshotChange::Forget(row.path.clone()));
                        continue;
                    }
                    // Left alone too, but only until the file that speaks
                    // about it can be read: the row is still true.
                    Standing::Held => continue,
                }
                if !is_dir {
                    self.snap_files += 1;
                }
                self.snap.insert(row.path.as_str(), row);
            }
        }
        // The sides are read after the snapshot: which of two colliding
        // names a side is given is settled by what the other side holds
        // and by what the snapshot says was synced (SPEC §6.5).
        let (hub, target) = (self.input.hub.entries, self.input.target.entries);
        self.hub = self.build_side(Side::Hub, hub, target, &mut scope);
        self.target = self.build_side(Side::Target, target, hub, &mut scope);
        drop(scope);
        self.filter = filter;

        let mut keys: Vec<&str> = Vec::with_capacity(
            self.hub.nodes.len().max(self.target.nodes.len()) + self.snap.len() / 8,
        );
        let mut seen: HashSet<&str> = HashSet::new();
        // The keys borrow from maps that are not touched again.
        let hub_keys: Vec<Arc<str>> = self.hub.nodes.keys().cloned().collect();
        let target_keys: Vec<Arc<str>> = self.target.nodes.keys().cloned().collect();
        for key in hub_keys.iter().chain(target_keys.iter()) {
            if seen.insert(&**key) {
                keys.push(&**key);
            }
        }
        let snap_keys: Vec<&'a str> = self.snap.keys().copied().collect();
        for key in snap_keys {
            if seen.insert(key) {
                keys.push(key);
            }
        }
        drop(seen);
        keys.sort_unstable();

        if !self.input.first_run {
            match self.input.mode {
                SyncMode::TwoWay => {
                    self.detect_renames(Side::Hub);
                    self.detect_renames(Side::Target);
                }
                SyncMode::Mirror => self.detect_renames(Side::Hub),
                // SPEC §6.4 meets P6: following a rename removes a name
                // from the target, and an add-only sync never does.
                SyncMode::AddOnly => {}
            }
        }

        let mixed = self.settle_type_changes(&keys);

        for key in &keys {
            let key = *key;
            if self.handled.contains(key)
                || covered(&self.blocked, key, true)
                || covered(&self.shadow, key, false)
            {
                continue;
            }
            if let Some(decision) = mixed.get(key) {
                self.mixed_key(key, *decision);
                continue;
            }
            let row = self.snap.get(key).copied();
            let h = self.hub.nodes.get(key).cloned();
            let t = self.target.nodes.get(key).cloned();
            let file = |node: &Option<Node<'a>>| match node {
                Some(Node::File(entry)) => Some(*entry),
                _ => None,
            };
            let folder = |node: &Option<Node<'a>>| match node {
                Some(Node::Folder { actual }) => Some(actual.clone()),
                _ => None,
            };
            let (hf, tf) = (file(&h), file(&t));
            let (hd, td) = (folder(&h), folder(&t));
            let row_is_folder = row.is_some_and(|r| r.kind == RowKind::Folder);
            if hf.is_some() || tf.is_some() {
                if row_is_folder {
                    self.plan
                        .bookkeeping
                        .push(SnapshotChange::Forget(key.to_owned()));
                }
                self.file_key(key, hf, tf, row.filter(|r| r.kind == RowKind::File));
            } else if hd.is_some() || td.is_some() {
                if row.is_some() && !row_is_folder {
                    // The file is gone from both sides; a folder took its
                    // place on at least one.
                    self.plan
                        .bookkeeping
                        .push(SnapshotChange::Forget(key.to_owned()));
                }
                self.folder_key(key, hd.as_deref(), td.as_deref(), row_is_folder);
            } else if row_is_folder {
                self.plan
                    .bookkeeping
                    .push(SnapshotChange::Forget(key.to_owned()));
            } else if row.is_some() {
                self.push(key, Action::Forget, Reason::GoneFromBoth);
            }
        }

        self.send_with_their_folders();
        self.remove_emptied_folders();
        // The folders something is copied into, and those above them.
        let mut filled = HashSet::from([String::new()]);
        let mut last_rules = HashSet::new();
        for item in &self.plan.items {
            match &item.action {
                Action::Copy { .. } => mark_above(&mut filled, &item.key),
                Action::Trash { side, .. }
                    if self.is_ignore_file(&item.key)
                        && !self.lists_folder(side.other(), split_parent(&item.key).0) =>
                {
                    last_rules.insert(item.key.clone());
                }
                _ => {}
            }
        }
        self.plan.items.sort_by_key(|item| {
            if last_rules.contains(&item.key) {
                // Before its folder is removed, or after what goes into it:
                // never both. The deepest first, for the ones above may
                // speak of it.
                let folder = split_parent(&item.key).0;
                let stage = if filled.contains(folder) { 4 } else { 1 };
                return (stage, 1, usize::MAX - depth(folder));
            }
            let order = match &item.action {
                Action::RemoveDir { path, .. } => usize::MAX - depth(path.as_str()),
                Action::CreateDir { path, .. } => depth(path.as_str()),
                _ => 0,
            };
            (item.stage(), 0, order)
        });
        self.plan.last_rules = last_rules;
        self.summarise();
        self.guards();
    }

    // ---- .syncignore files (SPEC §6.14) ------------------------------------

    fn is_ignore_file(&self, key: &str) -> bool {
        is_ignore_name(split_parent(key).1, self.case_sensitive)
    }

    /// The patterns of this run: the sync's own with every `.syncignore`
    /// that speaks laid over them.
    fn lay_ignore_files(&self) -> Filter {
        let mut filter = self.input.filter.clone();
        let files = self.input.ignore_files;
        if files.is_empty() && self.input.gone_skips.is_empty() {
            return filter;
        }
        let key = |entry: &Entry| key_of(&entry.path, self.case_sensitive);
        let mut by_key: HashMap<(Side, String), &Entry> = HashMap::new();
        for file in files {
            by_key.insert((file.side, key(&file.entry)), &file.entry);
        }
        let rows: HashMap<&str, &SnapshotEntry> = if self.input.first_run {
            HashMap::new()
        } else {
            self.input
                .snapshot
                .iter()
                .filter(|row| row.kind == RowKind::File && self.is_ignore_file(&row.path))
                .map(|row| (row.path.as_str(), row))
                .collect()
        };
        let mut hushed: Vec<(Side, String, &str)> = Vec::new();
        for file in files {
            let key = key(&file.entry);
            let dir = split_parent(&key).0;
            let Some(text) = &file.text else {
                filter.hold(dir);
                continue;
            };
            // A copy does not outvote its original: the side that still
            // has what a run put there says nothing when the other side
            // has changed it, or taken away the file and not the folder.
            let as_synced = |side: Side, entry: &Entry| {
                rows.get(key.as_str()).is_some_and(|row| {
                    let record = match side {
                        Side::Hub => &row.hub,
                        Side::Target => &row.target,
                    };
                    unchanged(entry, record, row.hash.as_ref())
                })
            };
            let other = file.side.other();
            // An empty file is not carried over one that says something
            // (SPEC §6.2), and does not outvote it either: both speak
            // until the conflict is settled.
            let emptied =
                |theirs: &Entry| theirs.size == Some(0) && file.entry.size.unwrap_or(0) > 0;
            // Outside two-way sync the hub's file is the only original.
            let silent = (self.input.mode == SyncMode::TwoWay || file.side == Side::Target)
                && as_synced(file.side, &file.entry)
                && match by_key.get(&(other, key.clone())) {
                    Some(theirs) => !as_synced(other, theirs) && !emptied(theirs),
                    None => self.lists_folder(other, dir),
                };
            if silent {
                hushed.push((file.side, key, text));
            } else {
                filter.nest(file.side, dir, text);
            }
        }
        for gone in self.input.gone_skips {
            if let Ok(path) = RelPath::new(&gone.path) {
                filter.skip(&key_of(&path, self.case_sensitive));
            }
        }
        // A copy is silent because this run replaces it or takes it away.
        // Where the other side's file is not synced any more (it names
        // itself, say), the copy stays, and so do its patterns.
        loop {
            let mut memo = FilterMemo::new(&filter);
            let Some(at) = hushed
                .iter()
                .position(|(_, key, _)| memo.standing(key, false) != Standing::In)
            else {
                return filter;
            };
            let (side, key, text) = hushed.swap_remove(at);
            filter.nest(side, split_parent(&key).0, text);
        }
    }

    /// Whether a side's listing has a folder with this key, whether listed
    /// itself or by something in it, and whether synced or not.
    fn lists_folder(&self, side: Side, dir: &str) -> bool {
        if dir.is_empty() {
            return true;
        }
        let (cell, entries) = match side {
            Side::Hub => (&self.listed_folders[0], self.input.hub.entries),
            Side::Target => (&self.listed_folders[1], self.input.target.entries),
        };
        cell.get_or_init(|| {
            let mut folders = HashSet::new();
            for entry in entries {
                let key = key_of(&entry.path, self.case_sensitive);
                mark_above(&mut folders, &key);
                if entry.kind == EntryKind::Folder {
                    folders.insert(key);
                }
            }
            folders
        })
        .contains(dir)
    }

    /// Says which folders are skipped, and reports the files that cannot
    /// be read. What lies inside a folder that is out in any case is not
    /// worth saying.
    fn name_skipped(&mut self, scope: &mut Scope<'_>) {
        for file in self.input.ignore_files {
            let key = key_of(&file.entry.path, self.case_sensitive);
            let dir = split_parent(&key).0;
            let above = split_parent(dir).0;
            if (!dir.is_empty() && scope.memo.skips(""))
                || (!above.is_empty() && scope.standing(above, true) != Standing::In)
                || self.input.exclusions.iter().any(|x| x.covers(dir))
            {
                continue;
            }
            match &file.text {
                Some(text) if skips_everything(text) => self.plan.skipped.push(SkippedFolder {
                    side: file.side,
                    path: split_parent(file.entry.path.as_str()).0.to_owned(),
                    gone: false,
                }),
                Some(_) => {}
                None if dir.is_empty() || scope.standing(dir, true) == Standing::Held => {
                    self.plan.issues.push(PlanIssue {
                        path: file.entry.path.as_str().to_owned(),
                        code: "ignore_unreadable".to_owned(),
                        side: Some(file.side),
                    });
                }
                None => {}
            }
        }
        self.plan
            .skipped
            .extend(self.input.gone_skips.iter().cloned());
        self.plan
            .skipped
            .sort_by(|a, b| (&a.path, a.side.as_str()).cmp(&(&b.path, b.side.as_str())));
    }

    /// Settles a `.syncignore` where the table of SPEC §6.2 would do the
    /// wrong thing with it (SPEC §6.14). `true` when nothing is left to do.
    fn ignore_file_key(
        &mut self,
        key: &str,
        (hs, h): (St, Option<&Entry>),
        (ts, t): (St, Option<&Entry>),
    ) -> bool {
        // The other side does not have the folder. The file is sent only
        // along with something else in the folder, and until then it
        // speaks where it is: a folder that was deleted there does not
        // come back for the sake of the file, and what the file leaves out
        // here goes on being left out.
        let dir = split_parent(key).0;
        for (side, entry, here, there) in [(Side::Hub, h, hs, ts), (Side::Target, t, ts, hs)] {
            // Only two-way sync carries what happens on the target.
            let carried = self.input.mode == SyncMode::TwoWay;
            let Some(entry) = entry.filter(|_| !self.lists_folder(side.other(), dir)) else {
                continue;
            };
            let reason = match (here, there) {
                (St::New, St::Absent) if carried || side == Side::Hub => match side {
                    Side::Hub => Reason::NewOnHub,
                    Side::Target => Reason::NewOnTarget,
                },
                (St::Unchanged | St::Changed, St::Deleted)
                    if (carried || side == Side::Target)
                        && self.input.mode != SyncMode::AddOnly
                        && matches!(
                            self.side(side).nodes.get(dir),
                            Some(Node::Folder { actual })
                                if self.side(side).holds_left_out.contains(actual)
                        ) =>
                {
                    // Not a copy of anything any more.
                    self.plan
                        .bookkeeping
                        .push(SnapshotChange::Forget(key.to_owned()));
                    Reason::ChangeBeatsDelete
                }
                _ => continue,
            };
            if carried || side == Side::Hub {
                self.ignore_alone
                    .push((key.to_owned(), side.other(), entry.clone(), reason));
            }
            return true;
        }
        match (self.input.mode, hs, ts) {
            (SyncMode::TwoWay, _, _) => false,
            // The target's own. It speaks for the target and stays there.
            (_, St::Absent, St::New) => true,
            (_, St::New, St::New) | (SyncMode::AddOnly, St::Changed, St::Changed) => {
                matches!((h, t), (Some(h), Some(t)) if !self.same_content(key, h, t))
            }
            (SyncMode::Mirror, St::Deleted, St::Changed) => {
                self.push(key, Action::Forget, Reason::LetGo);
                true
            }
            // P6 keeps the target's copy. The row stays, which is what
            // says that it is a copy, and silent.
            (SyncMode::AddOnly, St::Deleted, St::Unchanged) => true,
            _ => false,
        }
    }

    /// Sends the `.syncignore` files whose folder this plan makes on the
    /// other side.
    fn send_with_their_folders(&mut self) {
        for (key, to, entry, reason) in std::mem::take(&mut self.ignore_alone) {
            let dir = split_parent(&key).0;
            let inside = |path: &RelPath| {
                key_of(path, self.case_sensitive)
                    .strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'))
            };
            let made = self.plan.items.iter().any(|item| match &item.action {
                Action::CreateDir { side, path } => {
                    *side == to && (inside(path) || key_of(path, self.case_sensitive) == dir)
                }
                Action::Copy { to: side, dest, .. } => *side == to && inside(dest),
                Action::Rename { side, to: dest, .. } => *side == to && inside(dest),
                _ => false,
            });
            if made {
                self.copy(&key, to, &entry, None, reason);
            }
        }
    }

    // ---- scope -------------------------------------------------------------

    /// Reads one side's listing into the map the planner works from.
    ///
    /// Names that collide (SPEC §6.5) are settled here. The listing is
    /// read with the first in sort order holding each contested name; if
    /// the other side or the snapshot shows that a later one is the name
    /// already there, the earlier ones are set down and the listing is
    /// read again. A listing without such a name, which is nearly every
    /// listing, is read once.
    fn build_side(
        &mut self,
        side: Side,
        entries: &'a [Entry],
        other: &'a [Entry],
        scope: &mut Scope<'_>,
    ) -> SideMap<'a> {
        let mut order: Vec<&'a Entry> = entries.iter().filter(|e| !e.path.is_root()).collect();
        order.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
        let owed = self.owed_on(side, &order, other);
        let mut demoted: HashSet<&'a str> = HashSet::new();
        let mut there: Option<HashMap<String, Vec<&'a RelPath>>> = None;
        loop {
            let (items, issues) = (self.plan.items.len(), self.plan.issues.len());
            let read = self.read_side(side, &order, &demoted, &owed, scope);
            let mut contested: HashMap<&str, Vec<&'a Entry>> = HashMap::new();
            for (key, holder, newcomer) in &read.contests {
                let names = contested.entry(key.as_str()).or_default();
                for entry in [*holder, *newcomer] {
                    if !names.iter().any(|have| have.path == entry.path) {
                        names.push(entry);
                    }
                }
            }
            let mut changed = false;
            for (key, mut names) in contested {
                names.sort_by(|a, b| a.path.as_str().cmp(b.path.as_str()));
                let there = there.get_or_insert_with(|| {
                    let mut map: HashMap<String, Vec<&'a RelPath>> = HashMap::new();
                    for entry in other.iter().filter(|e| !e.path.is_root()) {
                        map.entry(key_of(&entry.path, self.case_sensitive))
                            .or_default()
                            .push(&entry.path);
                    }
                    map
                });
                let held = there.get(key).map_or(&[][..], Vec::as_slice);
                let Some(keeps) = self.incumbent(side, key, &names, held, &order) else {
                    continue;
                };
                // The first in sort order holds the name in this reading.
                if keeps != 0 {
                    for (i, entry) in names.iter().enumerate() {
                        if i != keeps {
                            changed |= demoted.insert(entry.path.as_str());
                        }
                    }
                }
            }
            if !changed {
                self.blocked.extend(read.blocked);
                for (key, actual, contested) in read.owed {
                    if contested {
                        self.dir_candidates.push((side, key, actual, true));
                    } else {
                        self.owed.insert((side, key));
                    }
                }
                return read.map;
            }
            self.plan.items.truncate(items);
            self.plan.issues.truncate(issues);
        }
    }

    /// The folders on `side` whose removal a run that was cut off still owes
    /// (SPEC §6.5): still there, with nothing in them but one another, and
    /// not a folder of the other side under that exact name.
    /// With each, whether another name on this side contends with it, or with
    /// a folder above it.
    fn owed_on(&self, side: Side, order: &[&'a Entry], other: &[Entry]) -> HashMap<&'a str, bool> {
        let carried = match self.input.mode {
            SyncMode::TwoWay => true,
            SyncMode::Mirror => side == Side::Target,
            SyncMode::AddOnly => false,
        };
        let mut owed: HashMap<&'a str, bool> = HashMap::new();
        let mut paths: Vec<&str> = self
            .input
            .owed
            .iter()
            .filter(|(at, _)| *at == side)
            .map(|(_, path)| path.as_str())
            .collect();
        if self.input.first_run || !carried || paths.is_empty() {
            return owed;
        }
        let mut folders: HashMap<&str, &'a str> = HashMap::new();
        let mut holds: HashMap<&str, usize> = HashMap::new();
        let mut names: HashMap<String, usize> = HashMap::new();
        for entry in order {
            let path = entry.path.as_str();
            if entry.kind == EntryKind::Folder {
                folders.insert(path, path);
            }
            *holds.entry(split_parent(path).0).or_insert(0) += 1;
            *names
                .entry(key_of(&entry.path, self.case_sensitive))
                .or_insert(0) += 1;
        }
        let mut theirs: HashSet<String> = HashSet::new();
        for entry in other {
            mark_above(&mut theirs, entry.path.as_str());
            if entry.kind == EntryKind::Folder {
                theirs.insert(entry.path.as_str().to_owned());
            }
        }
        // The deepest first: one may be empty but for the other.
        paths.sort_by_key(|path| std::cmp::Reverse(depth(path)));
        for path in paths {
            let Some(here) = folders.get(path) else {
                continue;
            };
            if holds.get(path).is_some_and(|n| *n > 0) || theirs.contains(path) {
                continue;
            }
            let mut contested = false;
            let mut at = RelPath::new(path).ok();
            while let Some(name) = at.filter(|name| !name.is_root()) {
                let key = key_of(&name, self.case_sensitive);
                contested |= names.get(&key).is_some_and(|n| *n > 1);
                at = name.parent();
            }
            owed.insert(*here, contested);
            if let Some(left) = holds.get_mut(split_parent(path).0) {
                *left -= 1;
            }
        }
        owed
    }

    /// Which of the names contending for one key on `side` is the one
    /// already there (SPEC §6.5), as an index into `names`; `None` when
    /// neither is, and sort order decides.
    ///
    /// The other side's listing is asked first: the name it holds under
    /// this key, letter for letter, then by Unicode form alone. Then the
    /// snapshot: the name whose entry is the one the row was written for
    /// (the same stable ID, or a file unchanged since), or the folder
    /// that holds such a file. Evidence that fits more than one name, or
    /// none, is no evidence.
    fn incumbent(
        &self,
        side: Side,
        key: &str,
        names: &[&'a Entry],
        held: &[&'a RelPath],
        order: &[&'a Entry],
    ) -> Option<usize> {
        let only = |fits: &dyn Fn(&'a Entry) -> bool| -> Option<usize> {
            let mut found = names.iter().enumerate().filter(|(_, entry)| fits(entry));
            match (found.next(), found.next()) {
                (Some((i, _)), None) => Some(i),
                _ => None,
            }
        };
        if !held.is_empty() {
            let exact = only(&|entry| held.iter().any(|path| path.name() == entry.path.name()));
            if exact.is_some() {
                return exact;
            }
            let form = |path: &RelPath| path.key(true).name().to_owned();
            let held: Vec<String> = held.iter().map(|path| form(path)).collect();
            let alike = only(&|entry| held.contains(&form(&entry.path)));
            if alike.is_some() {
                return alike;
            }
        }
        if self.snap.is_empty() {
            return None;
        }
        let record = |row: &'a SnapshotEntry| match side {
            Side::Hub => &row.hub,
            Side::Target => &row.target,
        };
        let is_the_row = |entry: &Entry, row: &'a SnapshotEntry| {
            let was = record(row);
            match (&entry.store_id, &was.store_id) {
                (Some(now), Some(then)) => now.as_str() == then,
                _ => {
                    entry.kind == EntryKind::File
                        && row.kind == RowKind::File
                        && unchanged(entry, was, row.hash.as_ref())
                }
            }
        };
        only(&|entry| {
            if self.snap.get(key).is_some_and(|row| is_the_row(entry, row)) {
                return true;
            }
            if entry.kind != EntryKind::Folder {
                return false;
            }
            // A folder is the one that was synced when a file in it is.
            let prefix = format!("{}/", entry.path.as_str());
            let start = order.partition_point(|e| e.path.as_str() < prefix.as_str());
            order[start..]
                .iter()
                .take_while(|e| e.path.as_str().starts_with(prefix.as_str()))
                .filter(|e| e.kind == EntryKind::File)
                .any(|e| {
                    self.snap
                        .get(key_of(&e.path, self.case_sensitive).as_str())
                        .is_some_and(|row| is_the_row(e, row))
                })
        })
    }

    /// One reading of a side's listing, with `demoted` names set down.
    fn read_side(
        &mut self,
        side: Side,
        order: &[&'a Entry],
        demoted: &HashSet<&'a str>,
        owed: &HashMap<&'a str, bool>,
        scope: &mut Scope<'_>,
    ) -> SideRead<'a> {
        let mut map = SideMap::default();
        let mut blocked: Vec<String> = Vec::new();
        let mut owing: Vec<(String, String, bool)> = Vec::new();
        let mut contests: Vec<(String, &'a Entry, &'a Entry)> = Vec::new();
        let code = if self.case_sensitive {
            "unicode_collision"
        } else {
            "case_collision"
        };
        // Folders, by path as found, whose contents are not the sync's:
        // Ferry's own, or the loser of a name collision.
        let mut internal: HashSet<&'a str> = HashSet::new();
        let mut losers: HashSet<&'a str> = HashSet::new();
        let mut lost: Vec<String> = Vec::new();
        for &entry in order {
            let actual = entry.path.as_str();
            let (parent, name) = split_parent(actual);
            *map.raw_children.entry(parent.to_owned()).or_insert(0) += 1;
            let is_dir = entry.kind == EntryKind::Folder;
            if is_internal_name(name) || internal.contains(parent) {
                if is_dir {
                    internal.insert(actual);
                }
                continue;
            }
            let key = key_of(&entry.path, self.case_sensitive);
            if losers.contains(parent) {
                if is_dir {
                    losers.insert(actual);
                }
                lost.push(key);
                continue;
            }
            if scope.standing(&key, is_dir) != Standing::In {
                mark_above(&mut map.holds_left_out, actual);
                if scope.left_out_on_purpose(&key, is_dir) {
                    mark_above(&mut map.holds_skipped, actual);
                }
                continue;
            }
            if let Some(contested) = owed.get(actual) {
                owing.push((key.clone(), actual.to_owned(), *contested));
                // It gives way to the other name.
                if *contested {
                    continue;
                }
            }
            match entry.kind {
                EntryKind::File | EntryKind::Folder => {}
                EntryKind::Link => {
                    // SPEC §6.3: not followed, not copied, reported.
                    blocked.push(key.clone());
                    self.plan.items.push(PlanItem {
                        key,
                        action: Action::Skip {
                            side: Some(side),
                            code: "link".to_owned(),
                        },
                        reason: Reason::Link,
                    });
                    continue;
                }
                _ => {
                    // SPEC §6.3: special files are skipped silently. A
                    // file its store cannot read (a vault's, cut short:
                    // SPEC §10.4) is not synced either, and is said:
                    // nothing is done at its name on either side, so it
                    // is never taken for a file that was removed.
                    if entry.damaged {
                        self.plan.issues.push(PlanIssue {
                            path: actual.to_owned(),
                            code: "damaged".to_owned(),
                            side: Some(side),
                        });
                    }
                    blocked.push(key);
                    continue;
                }
            }
            // The folders above it, when the store did not list them.
            if !self.ensure_parents(&mut map, &key, parent) {
                lost.push(key);
                continue;
            }
            if demoted.contains(actual) {
                // SPEC §6.5: the name already there keeps its place, and
                // this one, though first in sort order, is the collision.
                if losers.insert(actual) {
                    self.plan.issues.push(PlanIssue {
                        path: actual.to_owned(),
                        code: code.to_owned(),
                        side: Some(side),
                    });
                }
                continue;
            }
            match map.nodes.get(key.as_str()) {
                None => {
                    if is_dir {
                        map.nodes.insert(
                            Arc::from(key),
                            Node::Folder {
                                actual: actual.to_owned(),
                            },
                        );
                    } else {
                        map.files += 1;
                        map.nodes.insert(Arc::from(key), Node::File(entry));
                    }
                }
                Some(Node::Folder { actual: have }) if is_dir && have == actual => {}
                Some(Node::File(have)) if !is_dir && have.path.as_str() == actual => {
                    // SPEC §6.5: two files with one name in one folder
                    // (Drive allows it). The newest is synced.
                    let newer = entry.modified > have.modified;
                    self.plan.issues.push(PlanIssue {
                        path: actual.to_owned(),
                        code: "duplicate_name".to_owned(),
                        side: Some(side),
                    });
                    if newer {
                        map.nodes.insert(Arc::from(key), Node::File(entry));
                    }
                }
                Some(holder) => {
                    // SPEC §6.5: names that differ only by case, or by
                    // Unicode form. In this reading the first in sort
                    // order holds the name; `build_side` asks whether a
                    // later one was there before it. A folder no entry
                    // was listed for is not asked about.
                    let holder = match holder {
                        Node::File(have) => Some(*have),
                        Node::Folder { actual: have } => order
                            .binary_search_by(|e| e.path.as_str().cmp(have.as_str()))
                            .ok()
                            .map(|at| order[at]),
                    };
                    if let Some(holder) = holder {
                        contests.push((key, holder, entry));
                    }
                    self.plan.issues.push(PlanIssue {
                        path: actual.to_owned(),
                        code: code.to_owned(),
                        side: Some(side),
                    });
                    if is_dir {
                        losers.insert(actual);
                    }
                }
            }
        }
        // A path below the loser of a collision is blocked, unless the
        // winner holds something under the same key.
        for key in lost {
            if !map.nodes.contains_key(key.as_str()) {
                blocked.push(key);
            }
        }
        SideRead {
            owed: owing,
            map,
            blocked,
            contests,
        }
    }

    /// Makes sure every folder above `key` is in the map. Returns `false`
    /// when a file is in the way, which only a name collision can cause.
    fn ensure_parents(&self, map: &mut SideMap<'a>, key: &str, actual_parent: &str) -> bool {
        let (parent_key, _) = split_parent(key);
        if parent_key.is_empty() {
            return true;
        }
        match map.nodes.get(parent_key) {
            Some(Node::Folder { .. }) => return true,
            Some(Node::File(_)) => return false,
            None => {}
        }
        let (grand_actual, _) = split_parent(actual_parent);
        if !self.ensure_parents(map, parent_key, grand_actual) {
            return false;
        }
        map.nodes.insert(
            Arc::from(parent_key),
            Node::Folder {
                actual: actual_parent.to_owned(),
            },
        );
        true
    }

    // ---- emitting ----------------------------------------------------------

    fn push(&mut self, key: &str, action: Action, reason: Reason) {
        self.plan.items.push(PlanItem {
            key: key.to_owned(),
            action,
            reason,
        });
    }

    fn skip(&mut self, key: &str, side: Side, path: &str, code: &str, reason: Reason) {
        self.plan.issues.push(PlanIssue {
            path: path.to_owned(),
            code: code.to_owned(),
            side: Some(side),
        });
        self.push(
            key,
            Action::Skip {
                side: Some(side),
                code: code.to_owned(),
            },
            reason,
        );
    }

    /// Where `source` goes on `to`: under the folders `to` already has,
    /// spelled as `to` spells them, and below those as the source spells
    /// its own (SPEC §6.5: a name is written as it was found).
    fn dest_path(&self, to: Side, key: &str, source: &RelPath) -> RelPath {
        let key_segments: Vec<&str> = key.split('/').collect();
        let source_segments: Vec<&str> = source.segments().collect();
        if key_segments.len() != source_segments.len() {
            return source.clone();
        }
        let nodes = &self.side(to).nodes;
        for keep in (1..key_segments.len()).rev() {
            let prefix = key_segments[..keep].join("/");
            if let Some(Node::Folder { actual }) = nodes.get(prefix.as_str()) {
                let rest = source_segments[keep..].join("/");
                return RelPath::new(join(actual, &rest)).unwrap_or_else(|_| source.clone());
            }
        }
        source.clone()
    }

    /// Checks that `path` can be created on `side`; emits the skip when it
    /// cannot.
    fn writable(&mut self, key: &str, side: Side, path: &RelPath) -> bool {
        if !self.abilities(side).has(Ability::Write) {
            self.skip(key, side, path.as_str(), "read_only", Reason::ReadOnly);
            return false;
        }
        if let Err(violation) = self.abilities(side).names.check_path(path) {
            // SPEC §6.5: Ferry never rewrites a name to make it fit.
            self.skip(
                key,
                side,
                path.as_str(),
                violation.code(),
                Reason::NameNotAllowed,
            );
            return false;
        }
        true
    }

    fn copy(
        &mut self,
        key: &str,
        to: Side,
        source: &Entry,
        replaces: Option<&Entry>,
        reason: Reason,
    ) {
        if let Some(old) = replaces {
            // SPEC §6.2: never replace a file with an empty one.
            if source.size == Some(0) && old.size.unwrap_or(0) > 0 {
                let (hub, target) = match to {
                    Side::Target => (source, old),
                    Side::Hub => (old, source),
                };
                self.conflict(
                    key,
                    ConflictKind::EmptyReplacement,
                    Some(hub),
                    Some(target),
                    None,
                    None,
                    Reason::EmptyReplacement,
                );
                return;
            }
        }
        let dest = match replaces {
            Some(old) => old.path.clone(),
            None => self.dest_path(to, key, &source.path),
        };
        if !self.writable(key, to, &dest) {
            return;
        }
        self.push(
            key,
            Action::Copy {
                to,
                source: source.clone(),
                dest,
                replaces: replaces.cloned(),
            },
            reason,
        );
    }

    fn trash(&mut self, key: &str, side: Side, entry: &Entry, reason: Reason) {
        if !self.abilities(side).has(Ability::Write) {
            self.skip(
                key,
                side,
                entry.path.as_str(),
                "read_only",
                Reason::ReadOnly,
            );
            return;
        }
        self.push(
            key,
            Action::Trash {
                side,
                entry: entry.clone(),
            },
            reason,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn conflict(
        &mut self,
        key: &str,
        kind: ConflictKind,
        hub: Option<&Entry>,
        target: Option<&Entry>,
        resolution: Option<ConflictResolution>,
        kept_copy: Option<String>,
        reason: Reason,
    ) {
        self.push(
            key,
            Action::Conflict {
                kind,
                hub: hub.cloned(),
                target: target.cloned(),
                resolution,
                kept_copy,
            },
            reason,
        );
    }

    fn same_content(&mut self, key: &str, hub: &Entry, target: &Entry) -> bool {
        match likeness(hub, target) {
            Likeness::Same => true,
            Likeness::Different => false,
            Likeness::Unknown => match self.input.compared.get(key) {
                Some(same) => *same,
                None => {
                    if self.asked.insert(key.to_owned()) {
                        self.plan.wants_compare.push(Compare {
                            key: key.to_owned(),
                            hub: hub.clone(),
                            target: target.clone(),
                        });
                    }
                    false
                }
            },
        }
    }

    // ---- renames (SPEC §6.4) -----------------------------------------------

    fn detect_renames(&mut self, x: Side) {
        if !self.abilities(x).has(Ability::StableIds) {
            return;
        }
        let y = x.other();
        let record = |row: &'a SnapshotEntry, side: Side| match side {
            Side::Hub => &row.hub,
            Side::Target => &row.target,
        };
        // New files on X, by identity.
        let mut new_by_id: HashMap<&str, Vec<(&Arc<str>, &'a Entry)>> = HashMap::new();
        for (key, node) in &self.side(x).nodes {
            if let Node::File(entry) = node {
                if self.snap.contains_key(&**key) {
                    continue;
                }
                // A `.syncignore` is not moved out of a folder where it may
                // still be needed: it is new in one and gone from the
                // other (SPEC §6.14).
                if self.is_ignore_file(key) {
                    continue;
                }
                if let Some(id) = &entry.store_id {
                    new_by_id.entry(id.as_str()).or_default().push((key, entry));
                }
            }
        }
        if new_by_id.is_empty() {
            return;
        }
        let mut gone_ids: HashMap<&str, u32> = HashMap::new();
        for row in self.input.snapshot {
            if row.kind == RowKind::File
                && !self.side(x).nodes.contains_key(row.path.as_str())
                && let Some(id) = &record(row, x).store_id
            {
                *gone_ids.entry(id.as_str()).or_insert(0) += 1;
            }
        }
        let mut found: Vec<(String, String, Entry, Entry, RelPath)> = Vec::new();
        let mut taken: HashSet<&str> = HashSet::new();
        for row in self.input.snapshot {
            if row.kind != RowKind::File || !self.snap.contains_key(row.path.as_str()) {
                continue;
            }
            let old_key = row.path.as_str();
            if self.side(x).nodes.contains_key(old_key)
                || self.handled.contains(old_key)
                || covered(&self.blocked, old_key, true)
            {
                continue;
            }
            let Some(id) = record(row, x).store_id.as_deref() else {
                continue;
            };
            if gone_ids.get(id).copied() != Some(1) {
                continue;
            }
            let Some([(new_key, new_entry)]) = new_by_id.get(id).map(Vec::as_slice) else {
                continue;
            };
            let new_key: &str = new_key;
            // SPEC §6.4: the same ID, size and modified time.
            let was = record(row, x);
            if new_entry.size != was.size
                || new_entry.modified.map(Timestamp::as_millis) != was.modified
            {
                continue;
            }
            // The other side must still hold the file as it was synced,
            // and have nothing where it is going.
            let Some(Node::File(theirs)) = self.side(y).nodes.get(old_key) else {
                continue;
            };
            if !unchanged(theirs, record(row, y), row.hash.as_ref()) {
                continue;
            }
            if self.side(y).nodes.contains_key(new_key)
                || self.handled.contains(new_key)
                || taken.contains(new_key)
                || covered(&self.blocked, new_key, true)
                || self.file_above(y, new_key)
            {
                continue;
            }
            if !self.abilities(y).has(Ability::Write) {
                continue;
            }
            let to = self.dest_path(y, new_key, &new_entry.path);
            if self.abilities(y).names.check_path(&to).is_err() {
                continue;
            }
            found.push((
                old_key.to_owned(),
                new_key.to_owned(),
                (*theirs).clone(),
                (*new_entry).clone(),
                to,
            ));
            taken.insert(new_key);
        }
        drop(taken);
        drop(new_by_id);
        for (old_key, new_key, theirs, other, to) in found {
            self.handled.insert(old_key.clone());
            self.handled.insert(new_key.clone());
            let reason = match x {
                Side::Hub => Reason::RenamedOnHub,
                Side::Target => Reason::RenamedOnTarget,
            };
            self.push(
                &new_key,
                Action::Rename {
                    side: y,
                    from: theirs,
                    to,
                    moved: Some(Moved {
                        from_key: old_key,
                        other,
                    }),
                },
                reason,
            );
        }
    }

    fn file_above(&self, side: Side, key: &str) -> bool {
        let mut at = key;
        while let Some(cut) = at.rfind('/') {
            at = &at[..cut];
            if matches!(self.side(side).nodes.get(at), Some(Node::File(_))) {
                return true;
            }
        }
        false
    }

    // ---- type changes (SPEC §6.3) ------------------------------------------

    fn settle_type_changes(&mut self, keys: &[&str]) -> HashMap<String, Mixed> {
        let mut mixed = HashMap::new();
        for (index, key) in keys.iter().enumerate() {
            let key = *key;
            let (file_side, file, folder_actual) =
                match (self.hub.nodes.get(key), self.target.nodes.get(key)) {
                    (Some(Node::File(f)), Some(Node::Folder { actual })) => {
                        (Side::Hub, *f, actual.clone())
                    }
                    (Some(Node::Folder { actual }), Some(Node::File(f))) => {
                        (Side::Target, *f, actual.clone())
                    }
                    _ => continue,
                };
            if self.handled.contains(key)
                || covered(&self.blocked, key, true)
                || covered(&self.shadow, key, false)
            {
                continue;
            }
            let folder_side = file_side.other();
            let row = self.snap.get(key).copied();
            let file_row = row.filter(|r| r.kind == RowKind::File);
            let file_unchanged = file_row.is_some_and(|r| {
                let record = match file_side {
                    Side::Hub => &r.hub,
                    Side::Target => &r.target,
                };
                unchanged(file, record, r.hash.as_ref())
            });
            // May this mode delete on that side?
            let may_delete = |side: Side| match self.input.mode {
                SyncMode::TwoWay => true,
                SyncMode::Mirror => side == Side::Target,
                SyncMode::AddOnly => false,
            };
            let below = subtree(keys, index);
            let decision = if file_unchanged && may_delete(file_side) {
                Mixed::TrashFile { file_side }
            } else if file_row.is_none()
                && may_delete(folder_side)
                && self.folder_is_clean(folder_side, &folder_actual, below)
            {
                Mixed::RemoveFolder { file_side }
            } else if self.input.mode == SyncMode::TwoWay
                // Keeping both renames the target's folder, and what is
                // left out inside it would go along (P7).
                && !(folder_side == Side::Target
                    && self.target.holds_skipped.contains(&folder_actual))
            {
                Mixed::KeepBoth
            } else {
                Mixed::Open
            };
            match decision {
                Mixed::KeepBoth | Mixed::Open => {
                    self.shadow.insert(key.to_owned());
                }
                Mixed::RemoveFolder { .. } => {
                    for below_key in below {
                        if matches!(
                            self.side(folder_side).nodes.get(*below_key),
                            Some(Node::Folder { .. })
                        ) {
                            self.doomed.insert((*below_key).to_owned());
                        }
                    }
                }
                Mixed::TrashFile { .. } => {}
            }
            mixed.insert(key.to_owned(), decision);
        }
        mixed
    }

    /// Whether everything in a folder is a file Ferry synced there and
    /// that has not changed since: only then may the folder make way for a
    /// file (SPEC §6.2: only delete what Ferry put there).
    fn folder_is_clean(&self, side: Side, folder_actual: &str, below: &[&str]) -> bool {
        let map = self.side(side);
        let other = self.side(side.other());
        let mut nodes = 0_u32;
        let mut raw = map.raw_children.get(folder_actual).copied().unwrap_or(0);
        for key in below {
            if other.nodes.contains_key(*key) || covered(&self.blocked, key, true) {
                return false;
            }
            match map.nodes.get(*key) {
                // On neither side: a row of the snapshot and nothing
                // else. That is a file a run moved to trash and was
                // killed before it could say so (the row goes with the
                // item, SPEC §6.6 step 7). Nothing is there to lose, and
                // counting it as something would keep both where the
                // run, left alone, would have let the folder make way
                // (P4). The row itself is forgotten by its own key.
                None => {}
                Some(Node::Folder { actual }) => {
                    nodes += 1;
                    raw += map.raw_children.get(actual).copied().unwrap_or(0);
                }
                Some(Node::File(entry)) => {
                    nodes += 1;
                    let Some(row) = self.snap.get(*key).filter(|r| r.kind == RowKind::File) else {
                        return false;
                    };
                    let record = match side {
                        Side::Hub => &row.hub,
                        Side::Target => &row.target,
                    };
                    if !unchanged(entry, record, row.hash.as_ref()) {
                        return false;
                    }
                }
            }
        }
        // Everything the folder holds is in the sync's view of it. A
        // folder that holds nothing at all loses nothing by making way,
        // whoever made it: that is also what is left of a folder whose
        // files a run had moved to trash when it was cut short (P4). It
        // is so on a first run too: no file is deleted (P8), and a rule
        // that held on the first run only would leave the second run
        // with something to do (P3).
        raw == nodes
    }

    fn mixed_key(&mut self, key: &str, decision: Mixed) {
        let hub = self.hub.nodes.get(key).cloned();
        let target = self.target.nodes.get(key).cloned();
        let entry_of = |node: &Option<Node<'a>>| match node {
            Some(Node::File(entry)) => (*entry).clone(),
            Some(Node::Folder { actual }) => {
                Entry::folder(RelPath::new(actual).unwrap_or_else(|_| RelPath::root()))
            }
            None => Entry::folder(RelPath::root()),
        };
        let (hub_entry, target_entry) = (entry_of(&hub), entry_of(&target));
        match decision {
            Mixed::TrashFile { file_side } => {
                let (file, folder) = match file_side {
                    Side::Hub => (&hub_entry, &target_entry),
                    Side::Target => (&target_entry, &hub_entry),
                };
                self.trash(key, file_side, file, Reason::ReplacedByFolder);
                if self.empty_dirs {
                    self.create_dir(key, file_side, folder.path.as_str(), Reason::NewFolder);
                }
            }
            Mixed::RemoveFolder { file_side } => {
                let (file, folder) = match file_side {
                    Side::Hub => (&hub_entry, &target_entry),
                    Side::Target => (&target_entry, &hub_entry),
                };
                let folder_side = file_side.other();
                self.dir_candidates.push((
                    folder_side,
                    key.to_owned(),
                    folder.path.as_str().to_owned(),
                    true,
                ));
                if self.writable(key, folder_side, &folder.path) {
                    self.push(
                        key,
                        Action::Copy {
                            to: folder_side,
                            source: file.clone(),
                            dest: folder.path.clone(),
                            replaces: None,
                        },
                        Reason::ReplacedByFile,
                    );
                }
            }
            Mixed::Open => {
                self.conflict(
                    key,
                    ConflictKind::TypeChanged,
                    Some(&hub_entry),
                    Some(&target_entry),
                    None,
                    None,
                    Reason::TypeChanged,
                );
            }
            Mixed::KeepBoth => {
                // SPEC §6.7: the target's item is renamed beside the
                // hub's. What follows is planned from the listing after
                // the rename.
                match self.conflict_copy(key, &target_entry.path, true) {
                    Some((copy_key, copy_path)) => {
                        self.conflict(
                            key,
                            ConflictKind::TypeChanged,
                            Some(&hub_entry),
                            Some(&target_entry),
                            Some(ConflictResolution::KeepBoth),
                            Some(copy_key.clone()),
                            Reason::TypeChanged,
                        );
                        self.push(
                            &copy_key,
                            Action::Rename {
                                side: Side::Target,
                                from: target_entry.clone(),
                                to: copy_path,
                                moved: None,
                            },
                            Reason::ConflictCopy,
                        );
                        self.plan.needs_follow_up = true;
                    }
                    None => self.conflict(
                        key,
                        ConflictKind::TypeChanged,
                        Some(&hub_entry),
                        Some(&target_entry),
                        None,
                        None,
                        Reason::TypeChanged,
                    ),
                }
            }
        }
    }

    /// Whether the sync leaves a file of this name alone.
    fn left_out(&self, path: &RelPath) -> bool {
        let mut scope = Scope {
            memo: FilterMemo::new(&self.filter),
            exclusions: self.input.exclusions,
        };
        !matches!(scope.standing(path.as_str(), false), Standing::In)
    }

    /// Picks the key and the target path of a conflict copy of the
    /// target's item at `target_path` (SPEC §6.7). `None` when no side can
    /// hold the name, in which case the conflict is left open.
    fn conflict_copy(
        &mut self,
        key: &str,
        target_path: &RelPath,
        to_hub_too: bool,
    ) -> Option<(String, RelPath)> {
        if !self.abilities(Side::Target).has(Ability::Write) {
            return None;
        }
        let (parent, name) = split_parent(target_path.as_str());
        for ordinal in 1..=99 {
            let copy_name = conflict_name(
                name,
                self.input.target.label,
                self.input.now,
                self.input.utc_offset_minutes,
                ordinal,
            );
            let Ok(copy_path) = RelPath::new(join(parent, &copy_name)) else {
                return None;
            };
            let copy_key = key_of(&copy_path, self.case_sensitive);
            if self.hub.nodes.contains_key(copy_key.as_str())
                || self.target.nodes.contains_key(copy_key.as_str())
                || self.snap.contains_key(copy_key.as_str())
                || self.claimed.contains(&copy_key)
                || covered(&self.blocked, &copy_key, true)
            {
                continue;
            }
            if self
                .abilities(Side::Target)
                .names
                .check_path(&copy_path)
                .is_err()
            {
                return None;
            }
            if to_hub_too {
                let on_hub = self.dest_path(Side::Hub, &copy_key, &copy_path);
                if !self.abilities(Side::Hub).has(Ability::Write)
                    || self.abilities(Side::Hub).names.check_path(&on_hub).is_err()
                {
                    return None;
                }
            }
            let _ = key;
            self.claimed.insert(copy_key.clone());
            return Some((copy_key, copy_path));
        }
        None
    }

    // ---- files (SPEC §6.2) -------------------------------------------------

    fn over_limits(&self, entry: Option<&Entry>) -> bool {
        let Some(entry) = entry else { return false };
        let limits = &self.input.limits;
        if let (Some(max), Some(size)) = (limits.max_size, entry.size)
            && size > max
        {
            return true;
        }
        if let (Some(oldest), Some(modified)) = (limits.oldest_modified, entry.modified)
            && modified.as_millis() < oldest
        {
            return true;
        }
        false
    }

    fn file_key(
        &mut self,
        key: &str,
        h: Option<&'a Entry>,
        t: Option<&'a Entry>,
        row: Option<&'a SnapshotEntry>,
    ) {
        if self.over_limits(h) || self.over_limits(t) {
            // SPEC §6.14: outside the sync's limits. Dropped from the
            // snapshot and left alone on both sides.
            if row.is_some() {
                self.plan
                    .bookkeeping
                    .push(SnapshotChange::Forget(key.to_owned()));
            }
            return;
        }
        let state = |entry: Option<&Entry>, record: Option<&SideState>| match (entry, record) {
            (None, None) => St::Absent,
            (Some(_), None) => St::New,
            (None, Some(_)) => St::Deleted,
            (Some(entry), Some(record)) => {
                if unchanged(entry, record, row.and_then(|r| r.hash.as_ref())) {
                    St::Unchanged
                } else {
                    St::Changed
                }
            }
        };
        let hs = state(h, row.map(|r| &r.hub));
        let ts = state(t, row.map(|r| &r.target));
        let mode = self.input.mode;
        if self.is_ignore_file(key) && self.ignore_file_key(key, (hs, h), (ts, t)) {
            return;
        }
        match (hs, ts, h, t) {
            (St::Unchanged, St::Unchanged, _, _) | (St::Absent, St::Absent, _, _) => {}
            (St::Deleted, St::Deleted, _, _) => {
                self.push(key, Action::Forget, Reason::GoneFromBoth)
            }

            // Never seen.
            (St::New, St::Absent, Some(h), _) => {
                self.copy(key, Side::Target, h, None, Reason::NewOnHub)
            }
            (St::Absent, St::New, _, Some(t)) => match mode {
                SyncMode::TwoWay => self.copy(key, Side::Hub, t, None, Reason::NewOnTarget),
                // SPEC §6.2: only delete what Ferry put there; a mirror
                // keeps the file and raises a conflict.
                SyncMode::Mirror => self.conflict(
                    key,
                    ConflictKind::UnknownInMirror,
                    None,
                    Some(t),
                    None,
                    None,
                    Reason::UnknownInMirror,
                ),
                SyncMode::AddOnly => {}
            },
            (St::New, St::New, Some(h), Some(t)) => {
                if self.same_content(key, h, t) {
                    self.record(key, h, t, true, Reason::AlreadyInSync);
                } else if mode == SyncMode::Mirror {
                    self.conflict(
                        key,
                        ConflictKind::UnknownInMirror,
                        Some(h),
                        Some(t),
                        None,
                        None,
                        Reason::UnknownInMirror,
                    );
                } else {
                    self.both_changed(key, h, t);
                }
            }

            // Seen before. One side's file looks changed (a new time, a
            // new version), but both stores name its content, and it is
            // the content the other side holds: a file touched, or put
            // back as it was. Nothing to carry; note how it looks now.
            (St::Changed, St::Unchanged, Some(h), Some(t))
            | (St::Unchanged, St::Changed, Some(h), Some(t))
                if same_by_hash(h, t) =>
            {
                self.record(key, h, t, true, Reason::SameContent);
            }
            (St::Changed, St::Unchanged, Some(h), Some(t)) => {
                self.copy(key, Side::Target, h, Some(t), Reason::ChangedOnHub);
            }
            (St::Unchanged, St::Changed, Some(h), Some(t)) => match mode {
                SyncMode::TwoWay => self.copy(key, Side::Hub, t, Some(h), Reason::ChangedOnTarget),
                SyncMode::Mirror => {
                    self.copy(key, Side::Target, h, Some(t), Reason::MirrorRestores)
                }
                SyncMode::AddOnly => {}
            },
            (St::Deleted, St::Unchanged, _, Some(t)) => match mode {
                SyncMode::TwoWay | SyncMode::Mirror => {
                    if self.absence_is_no_deletion(key, Side::Hub, t) {
                        return;
                    }
                    self.trash(key, Side::Target, t, Reason::DeletedOnHub);
                }
                SyncMode::AddOnly => self.push(key, Action::Forget, Reason::LetGo),
            },
            (St::Unchanged, St::Deleted, Some(h), _) => match mode {
                SyncMode::TwoWay => {
                    if self.absence_is_no_deletion(key, Side::Target, h) {
                        return;
                    }
                    self.trash(key, Side::Hub, h, Reason::DeletedOnTarget);
                }
                SyncMode::Mirror | SyncMode::AddOnly => {
                    self.copy(key, Side::Target, h, None, Reason::MissingOnTarget);
                }
            },
            (St::Changed, St::Changed, Some(h), Some(t)) => {
                if self.same_content(key, h, t) {
                    self.record(key, h, t, true, Reason::SameContent);
                } else if mode == SyncMode::Mirror {
                    self.copy(key, Side::Target, h, Some(t), Reason::HubWinsInMirror);
                } else {
                    self.both_changed(key, h, t);
                }
            }
            (St::Changed, St::Deleted, Some(h), _) => {
                self.copy(key, Side::Target, h, None, Reason::ChangeBeatsDelete);
            }
            (St::Deleted, St::Changed, _, Some(t)) => match mode {
                SyncMode::TwoWay => self.copy(key, Side::Hub, t, None, Reason::ChangeBeatsDelete),
                SyncMode::Mirror => self.conflict(
                    key,
                    ConflictKind::UnknownInMirror,
                    None,
                    Some(t),
                    None,
                    None,
                    Reason::UnknownInMirror,
                ),
                SyncMode::AddOnly => self.push(key, Action::Forget, Reason::LetGo),
            },
            // A record exists for both sides or for neither, so the
            // remaining combinations cannot be formed.
            _ => {}
        }
    }

    /// A file is missing from `side`, but `side` could not hold its name
    /// at all (SPEC §6.5). Its absence there says nothing: it is not a
    /// deletion to carry to the other side. The stale row is dropped and
    /// the file reported, as it would be were it new.
    fn absence_is_no_deletion(&mut self, key: &str, side: Side, other: &Entry) -> bool {
        let path = self.dest_path(side, key, &other.path);
        let Err(violation) = self.abilities(side).names.check_path(&path) else {
            return false;
        };
        self.plan
            .bookkeeping
            .push(SnapshotChange::Forget(key.to_owned()));
        self.skip(
            key,
            side,
            path.as_str(),
            violation.code(),
            Reason::NameNotAllowed,
        );
        true
    }

    fn record(&mut self, key: &str, h: &Entry, t: &Entry, same: bool, reason: Reason) {
        self.push(
            key,
            Action::Record {
                hub: h.clone(),
                target: t.clone(),
                same,
            },
            reason,
        );
    }

    /// Both sides hold different content and neither is the synced one
    /// (SPEC §6.7). Two-way and add-only only: a mirror never asks.
    fn both_changed(&mut self, key: &str, h: &Entry, t: &Entry) {
        #[derive(PartialEq)]
        enum Keep {
            Both,
            Hub(Reason),
            Target(Reason),
        }
        let keep = match self.input.rule {
            ConflictRule::KeepBoth => Keep::Both,
            ConflictRule::HubWins => Keep::Hub(Reason::RuleHubWins),
            ConflictRule::TargetWins => Keep::Target(Reason::RuleTargetWins),
            // SPEC §6.7: the one place the two clocks meet. Within two
            // seconds, or without a time on a side, both are kept.
            ConflictRule::NewestWins => match (h.modified, t.modified) {
                (Some(a), Some(b)) if !a.same_as(b) => {
                    if a > b {
                        Keep::Hub(Reason::RuleNewestWins)
                    } else {
                        Keep::Target(Reason::RuleNewestWins)
                    }
                }
                _ => Keep::Both,
            },
        };
        let empty_over_full =
            |winner: &Entry, loser: &Entry| winner.size == Some(0) && loser.size.unwrap_or(0) > 0;
        match keep {
            Keep::Hub(_) if empty_over_full(h, t) => self.conflict(
                key,
                ConflictKind::EmptyReplacement,
                Some(h),
                Some(t),
                None,
                None,
                Reason::EmptyReplacement,
            ),
            Keep::Target(_) if empty_over_full(t, h) && self.input.mode == SyncMode::TwoWay => self
                .conflict(
                    key,
                    ConflictKind::EmptyReplacement,
                    Some(h),
                    Some(t),
                    None,
                    None,
                    Reason::EmptyReplacement,
                ),
            Keep::Hub(reason) => {
                let before = self.plan.items.len();
                self.copy(key, Side::Target, h, Some(t), reason);
                let copied = matches!(
                    self.plan.items.get(before).map(|i| &i.action),
                    Some(Action::Copy { .. })
                );
                self.conflict(
                    key,
                    ConflictKind::BothChanged,
                    Some(h),
                    Some(t),
                    copied.then_some(ConflictResolution::KeepHub),
                    None,
                    Reason::BothChanged,
                );
            }
            Keep::Target(reason) => {
                if self.input.mode == SyncMode::TwoWay {
                    let before = self.plan.items.len();
                    self.copy(key, Side::Hub, t, Some(h), reason);
                    let copied = matches!(
                        self.plan.items.get(before).map(|i| &i.action),
                        Some(Action::Copy { .. })
                    );
                    self.conflict(
                        key,
                        ConflictKind::BothChanged,
                        Some(h),
                        Some(t),
                        copied.then_some(ConflictResolution::KeepTarget),
                        None,
                        Reason::BothChanged,
                    );
                } else {
                    // P5: an add-only sync never changes the hub. The
                    // target keeps its version; the row records both as
                    // they are, so neither is copied over the other.
                    self.record(key, h, t, false, reason);
                    self.conflict(
                        key,
                        ConflictKind::BothChanged,
                        Some(h),
                        Some(t),
                        Some(ConflictResolution::KeepTarget),
                        None,
                        Reason::BothChanged,
                    );
                }
            }
            Keep::Both => {
                let two_way = self.input.mode == SyncMode::TwoWay;
                let Some((copy_key, copy_path)) = self.conflict_copy(key, &t.path, two_way) else {
                    self.conflict(
                        key,
                        ConflictKind::BothChanged,
                        Some(h),
                        Some(t),
                        None,
                        None,
                        Reason::BothChanged,
                    );
                    return;
                };
                self.conflict(
                    key,
                    ConflictKind::BothChanged,
                    Some(h),
                    Some(t),
                    Some(ConflictResolution::KeepBoth),
                    Some(copy_key.clone()),
                    Reason::BothChanged,
                );
                self.push(
                    &copy_key,
                    Action::Rename {
                        side: Side::Target,
                        from: t.clone(),
                        to: copy_path.clone(),
                        moved: None,
                    },
                    Reason::ConflictCopy,
                );
                self.push(
                    key,
                    Action::Copy {
                        to: Side::Target,
                        source: h.clone(),
                        dest: t.path.clone(),
                        replaces: None,
                    },
                    Reason::ConflictHubVersion,
                );
                // SPEC §6.14: a copy whose own name is left out stays on the
                // side it was made on.
                if two_way && !self.left_out(&copy_path) {
                    let dest = self.dest_path(Side::Hub, &copy_key, &copy_path);
                    self.push(
                        &copy_key,
                        Action::Copy {
                            to: Side::Hub,
                            source: t.clone().at(copy_path),
                            dest,
                            replaces: None,
                        },
                        Reason::ConflictCopy,
                    );
                }
            }
        }
    }

    // ---- folders (SPEC §6.3) -----------------------------------------------

    fn create_dir(&mut self, key: &str, side: Side, other_actual: &str, reason: Reason) {
        let Ok(source) = RelPath::new(other_actual) else {
            return;
        };
        let path = self.dest_path(side, key, &source);
        if self.writable(key, side, &path) {
            self.push(key, Action::CreateDir { side, path }, reason);
        }
    }

    fn folder_key(&mut self, key: &str, h: Option<&str>, t: Option<&str>, has_row: bool) {
        let mode = self.input.mode;
        if self.doomed.contains(key) {
            let (side, actual) = match (h, t) {
                (Some(actual), None) => (Side::Hub, actual),
                (None, Some(actual)) => (Side::Target, actual),
                _ => return,
            };
            self.dir_candidates
                .push((side, key.to_owned(), actual.to_owned(), true));
            return;
        }
        if let (Some(actual), None, side) | (None, Some(actual), side) =
            (h, t, if h.is_some() { Side::Hub } else { Side::Target })
            && self.owed.contains(&(side, key.to_owned()))
        {
            self.dir_candidates
                .push((side, key.to_owned(), actual.to_owned(), true));
            return;
        }
        match (h, t) {
            (Some(_), Some(_)) => {
                if self.empty_dirs && !has_row {
                    self.plan
                        .bookkeeping
                        .push(SnapshotChange::Put(SnapshotEntry::folder(
                            key,
                            SideState::default(),
                            SideState::default(),
                            self.input.now,
                        )));
                }
            }
            (Some(hub), None) => {
                if has_row {
                    match mode {
                        // Deleted on the target: gone from the hub once
                        // it is empty there.
                        SyncMode::TwoWay => self.dir_candidates.push((
                            Side::Hub,
                            key.to_owned(),
                            hub.to_owned(),
                            true,
                        )),
                        SyncMode::Mirror | SyncMode::AddOnly => {
                            if self.empty_dirs {
                                self.create_dir(key, Side::Target, hub, Reason::MissingOnTarget);
                            }
                        }
                    }
                } else if self.empty_dirs {
                    self.create_dir(key, Side::Target, hub, Reason::NewFolder);
                } else if mode == SyncMode::TwoWay {
                    self.dir_candidates
                        .push((Side::Hub, key.to_owned(), hub.to_owned(), false));
                }
            }
            (None, Some(target)) => {
                if has_row {
                    match mode {
                        SyncMode::TwoWay | SyncMode::Mirror => self.dir_candidates.push((
                            Side::Target,
                            key.to_owned(),
                            target.to_owned(),
                            true,
                        )),
                        SyncMode::AddOnly => self
                            .plan
                            .bookkeeping
                            .push(SnapshotChange::Forget(key.to_owned())),
                    }
                } else if self.empty_dirs {
                    if mode == SyncMode::TwoWay {
                        self.create_dir(key, Side::Hub, target, Reason::NewFolder);
                    }
                } else if mode != SyncMode::AddOnly {
                    self.dir_candidates.push((
                        Side::Target,
                        key.to_owned(),
                        target.to_owned(),
                        false,
                    ));
                }
            }
            (None, None) => {
                if has_row {
                    self.plan
                        .bookkeeping
                        .push(SnapshotChange::Forget(key.to_owned()));
                }
            }
        }
    }

    /// SPEC §6.3: a deleted folder is handled file by file, and is removed
    /// on the other side once it is empty there. A folder that still holds
    /// anything the plan does not remove stays.
    fn remove_emptied_folders(&mut self) {
        if self.dir_candidates.is_empty() {
            return;
        }
        let mut leaving: HashMap<(Side, String), u32> = HashMap::new();
        let mut arriving: HashMap<(Side, String), u32> = HashMap::new();
        let parent_of = |path: &RelPath| split_parent(path.as_str()).0.to_owned();
        for item in &self.plan.items {
            match &item.action {
                Action::Trash { side, entry } => {
                    *leaving.entry((*side, parent_of(&entry.path))).or_insert(0) += 1;
                }
                Action::Rename { side, from, to, .. } => {
                    *leaving.entry((*side, parent_of(&from.path))).or_insert(0) += 1;
                    *arriving.entry((*side, parent_of(to))).or_insert(0) += 1;
                }
                Action::Copy {
                    to,
                    dest,
                    replaces: None,
                    ..
                } => {
                    *arriving.entry((*to, parent_of(dest))).or_insert(0) += 1;
                }
                Action::CreateDir { side, path } => {
                    *arriving.entry((*side, parent_of(path))).or_insert(0) += 1;
                }
                _ => {}
            }
        }
        let mut candidates = std::mem::take(&mut self.dir_candidates);
        candidates.sort_by(|a, b| depth(&b.2).cmp(&depth(&a.2)).then_with(|| a.2.cmp(&b.2)));
        for (side, key, actual, has_row) in candidates {
            let raw = self
                .side(side)
                .raw_children
                .get(&actual)
                .copied()
                .unwrap_or(0);
            let slot = (side, actual.clone());
            let gone = leaving.get(&slot).copied().unwrap_or(0);
            let come = arriving.get(&slot).copied().unwrap_or(0);
            let empty_after = raw + come == gone;
            if !empty_after || !(has_row || gone > 0) {
                continue;
            }
            if !self.abilities(side).has(Ability::Write) {
                continue;
            }
            let Ok(path) = RelPath::new(&actual) else {
                continue;
            };
            *leaving
                .entry((side, split_parent(&actual).0.to_owned()))
                .or_insert(0) += 1;
            self.push(
                &key,
                Action::RemoveDir { side, path },
                Reason::FolderDeleted,
            );
        }
    }

    // ---- the finished plan -------------------------------------------------

    fn summarise(&mut self) {
        let mut s = PlanSummary {
            hub_files: self.hub.files,
            target_files: self.target.files,
            ..PlanSummary::default()
        };
        for item in &self.plan.items {
            if item.is_change() {
                s.changes += 1;
            }
            match &item.action {
                Action::Copy {
                    to,
                    source,
                    replaces,
                    ..
                } => {
                    let bytes = source.size.unwrap_or(0);
                    match to {
                        Side::Target => {
                            s.copy_to_target += 1;
                            s.bytes_to_target += bytes;
                            s.removes_on_target += u64::from(replaces.is_some());
                        }
                        Side::Hub => {
                            s.copy_to_hub += 1;
                            s.bytes_to_hub += bytes;
                            s.removes_on_hub += u64::from(replaces.is_some());
                        }
                    }
                }
                Action::Trash { side, .. } => match side {
                    Side::Target => s.removes_on_target += 1,
                    Side::Hub => s.removes_on_hub += 1,
                },
                Action::Rename { .. } => s.renames += 1,
                Action::CreateDir { .. } => s.create_dirs += 1,
                Action::RemoveDir { .. } => s.remove_dirs += 1,
                Action::Record { .. } => s.records += 1,
                Action::Forget => s.forgets += 1,
                Action::Conflict { resolution, .. } => {
                    s.conflicts += 1;
                    s.open_conflicts += u64::from(resolution.is_none());
                }
                Action::Skip { .. } => s.skips += 1,
            }
        }
        self.plan.summary = s;
        // SPEC §6.5: a name that lost a collision is left alone. When
        // this plan takes names away, the one it lost to may be among
        // them, and then the loser is free. Look again once it is done,
        // so that one run settles what one run can.
        let takes_names_away =
            s.removes_on_hub + s.removes_on_target + s.remove_dirs + s.renames > 0;
        if takes_names_away
            && self
                .plan
                .issues
                .iter()
                .any(|issue| issue.code.ends_with("_collision"))
        {
            self.plan.needs_follow_up = true;
        }
        // SPEC §6.14: this plan was made by the `.syncignore` files as
        // they are, and it changes one.
        if self
            .plan
            .items
            .iter()
            .any(|item| item.stage() <= 4 && self.touches_ignore_file(item))
        {
            self.plan.needs_follow_up = true;
        }
    }

    fn touches_ignore_file(&self, item: &PlanItem) -> bool {
        let is = |path: &RelPath| is_ignore_name(path.name(), self.case_sensitive);
        match &item.action {
            Action::Copy { dest, .. } => is(dest),
            Action::Trash { entry, .. } => is(&entry.path),
            Action::Rename { from, to, .. } => is(&from.path) || is(to),
            _ => false,
        }
    }

    /// SPEC §6.9.
    fn guards(&mut self) {
        let s = self.plan.summary;
        let guards = &mut self.plan.guards;
        if self.input.first_run {
            // SPEC §6.10: a first run deletes nothing (P8), so it asks
            // only when it is more than copying what a side lacks and
            // noting what already matches.
            if self.input.review_first_run {
                guards.push(Guard::FirstRun);
            }
            // Everything a first run does to a file that is already there
            // (a conflict copy, a standing rule's overwrite) comes with a
            // conflict. The other counts are zero on a first run; they
            // are asked so that this stays true if the planner changes.
            if s.conflicts > 0 || s.removes_on_hub + s.removes_on_target + s.renames > 0 {
                guards.push(Guard::FirstRunConflicts {
                    conflicts: s.conflicts,
                });
            } else if s.records == 0 && s.copy_to_hub > 0 && s.copy_to_target > 0 {
                guards.push(Guard::UnrelatedFolders {
                    to_hub: s.copy_to_hub,
                    to_target: s.copy_to_target,
                });
            }
        }
        if self.input.needs_preview {
            guards.push(Guard::NeedsPreview);
        }
        for (side, ok) in [
            (Side::Hub, self.input.hub.identity_ok),
            (Side::Target, self.input.target.identity_ok),
        ] {
            if !ok {
                guards.push(Guard::Identity { side });
            }
        }
        if !self.input.first_run && self.snap_files > 0 {
            // The engine never treats an empty listing as "everything was
            // deleted".
            for (side, files) in [(Side::Hub, s.hub_files), (Side::Target, s.target_files)] {
                if files == 0 {
                    guards.push(Guard::EmptySide { side });
                }
            }
        }
        let percent = self.input.guard_percent;
        for (side, removes, files) in [
            (Side::Hub, s.removes_on_hub, s.hub_files),
            (Side::Target, s.removes_on_target, s.target_files),
        ] {
            if removes > Guard::FILE_LIMIT
                && removes.saturating_mul(100) > u64::from(percent).saturating_mul(files)
            {
                guards.push(Guard::TooManyDeletes {
                    side,
                    removes,
                    files,
                    percent,
                });
            }
        }
        // SPEC §6.17.
        for (side, needed, free) in [
            (Side::Hub, s.bytes_to_hub, self.input.hub.free),
            (Side::Target, s.bytes_to_target, self.input.target.free),
        ] {
            if let Some(available) = free
                && needed > available
            {
                guards.push(Guard::NoSpace {
                    side,
                    needed,
                    available,
                });
            }
        }
    }
}

/// The keys below `keys[index]`, which are the ones that follow it in sort
/// order and start with it and a slash.
fn subtree<'k, 's>(keys: &'k [&'s str], index: usize) -> &'k [&'s str] {
    let prefix = format!("{}/", keys[index]);
    // Keys between a folder and its contents in byte order (`a.txt`
    // between `a` and `a/b`) are skipped over.
    let rest = &keys[index + 1..];
    let start = rest.partition_point(|k| *k < prefix.as_str());
    let tail = &rest[start..];
    let len = tail.partition_point(|k| k.starts_with(prefix.as_str()));
    &tail[..len]
}
