//! The planner against the tables of SPEC §6, row by row.
//!
//! Each test is named for the section and row it proves. The planner is a
//! pure function, so every case here is two listings, a snapshot, and the
//! list of actions expected.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use ferry_db::{ConflictRule, Side, SnapshotChange, SnapshotEntry, SyncMode};
use ferry_engine::filter::Filter;
use ferry_engine::plan::{
    Action, Excluded, Guard, IgnoreFile, Limits, PairInput, Plan, SideInput, SkippedFolder, key_of,
    plan_pair, side_state,
};
use ferry_store::{
    Abilities, Ability, ContentHash, Entry, EntryKind, HashAlgorithm, NameRules, RelPath, StoreId,
    Timestamp, Version,
};

const T: i64 = 1_800_000_000_000;
const MODES: [SyncMode; 3] = [SyncMode::TwoWay, SyncMode::Mirror, SyncMode::AddOnly];

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A file whose size, time and hash all follow from `content`, the way a
/// real store's would.
fn file(path: &str, content: &str, at_secs: i64) -> Entry {
    let digest: Vec<u8> = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut h);
        h.finish().to_be_bytes().to_vec()
    };
    Entry::file(p(path), content.len() as u64)
        .with_modified(Some(Timestamp::from_millis(T + at_secs * 1000)))
        .with_hash(Some(ContentHash::new(HashAlgorithm::Sha256, digest)))
}

fn folder(path: &str) -> Entry {
    Entry::folder(p(path))
}

/// A row saying the two entries were in sync.
fn synced(hub: &Entry, target: &Entry) -> SnapshotEntry {
    SnapshotEntry::file(hub.path.as_str(), side_state(hub), side_state(target), T)
}

/// A row for a folder both sides held.
fn dir_row(key: &str) -> SnapshotEntry {
    SnapshotEntry::folder(
        key,
        ferry_db::SideState::default(),
        ferry_db::SideState::default(),
        T,
    )
}

struct Case {
    mode: SyncMode,
    rule: ConflictRule,
    first_run: bool,
    review_first_run: bool,
    hub: Vec<Entry>,
    target: Vec<Entry>,
    snapshot: Vec<SnapshotEntry>,
    hub_abilities: Abilities,
    target_abilities: Abilities,
    filter: Filter,
    exclusions: Vec<Excluded>,
    ignore_files: Vec<IgnoreFile>,
    gone_skips: Vec<SkippedFolder>,
    limits: Limits,
    hub_free: Option<u64>,
    target_free: Option<u64>,
    hub_ok: bool,
    target_ok: bool,
    compared: HashMap<String, bool>,
}

impl Case {
    fn new(mode: SyncMode) -> Self {
        Self {
            mode,
            rule: ConflictRule::KeepBoth,
            first_run: false,
            review_first_run: false,
            hub: Vec::new(),
            target: Vec::new(),
            snapshot: Vec::new(),
            hub_abilities: Abilities::all(),
            target_abilities: Abilities::all(),
            filter: Filter::for_sync("", None, false, false),
            exclusions: Vec::new(),
            ignore_files: Vec::new(),
            gone_skips: Vec::new(),
            limits: Limits::default(),
            hub_free: None,
            target_free: None,
            hub_ok: true,
            target_ok: true,
            compared: HashMap::new(),
        }
    }

    fn hub(mut self, entry: Entry) -> Self {
        self.hub.push(entry);
        self
    }

    fn target(mut self, entry: Entry) -> Self {
        self.target.push(entry);
        self
    }

    fn row(mut self, row: SnapshotEntry) -> Self {
        self.snapshot.push(row);
        self
    }

    /// A file that was in sync as `was`, and is now `hub` on the hub and
    /// `target` on the target (`None`: deleted).
    fn history(mut self, was: &Entry, hub: Option<Entry>, target: Option<Entry>) -> Self {
        self.snapshot.push(synced(was, was));
        self.hub.extend(hub);
        self.target.extend(target);
        self
    }

    fn rule(mut self, rule: ConflictRule) -> Self {
        self.rule = rule;
        self
    }

    fn first(mut self) -> Self {
        self.first_run = true;
        self
    }

    fn plan(&self) -> Plan {
        plan_pair(&PairInput {
            mode: self.mode,
            rule: self.rule,
            first_run: self.first_run,
            needs_preview: false,
            review_first_run: self.review_first_run,
            hub: SideInput {
                entries: &self.hub,
                abilities: self.hub_abilities,
                label: "Hub",
                free: self.hub_free,
                identity_ok: self.hub_ok,
            },
            target: SideInput {
                entries: &self.target,
                abilities: self.target_abilities,
                label: "Phone",
                free: self.target_free,
                identity_ok: self.target_ok,
            },
            snapshot: &self.snapshot,
            filter: &self.filter,
            ignore_files: &self.ignore_files,
            gone_skips: &self.gone_skips,
            owed: &[],
            exclusions: &self.exclusions,
            limits: self.limits,
            guard_percent: 25,
            compared: &self.compared,
            now: T,
            utc_offset_minutes: 0,
        })
    }

    /// The plan in words, sorted: one short phrase per item.
    fn shape(&self) -> Vec<String> {
        shape(&self.plan())
    }
}

fn side(side: Side) -> &'static str {
    match side {
        Side::Hub => "hub",
        Side::Target => "target",
    }
}

fn shape(plan: &Plan) -> Vec<String> {
    let mut out: Vec<String> = plan
        .items
        .iter()
        .map(|item| match &item.action {
            Action::Copy { to, replaces, .. } => format!(
                "copy {} to {}{}",
                item.key,
                side(*to),
                if replaces.is_some() {
                    ", old to trash"
                } else {
                    ""
                }
            ),
            Action::Trash { side: s, entry } => format!("trash {} on {}", entry.path, side(*s)),
            Action::Rename {
                side: s,
                from,
                to,
                moved,
                ..
            } => format!(
                "{} {} to {} on {}",
                if moved.is_some() { "move" } else { "rename" },
                from.path,
                if to.as_str().contains("(conflict, ") {
                    "a conflict copy"
                } else {
                    to.as_str()
                },
                side(*s)
            ),
            Action::CreateDir { side: s, path } => format!("mkdir {} on {}", path, side(*s)),
            Action::RemoveDir { side: s, path } => format!("rmdir {} on {}", path, side(*s)),
            Action::Record { .. } => format!("record {}", item.key),
            Action::Forget => format!("forget {}", item.key),
            Action::Conflict {
                kind, resolution, ..
            } => format!(
                "conflict {} {:?} {}",
                item.key,
                kind,
                resolution.map_or_else(|| "open".to_owned(), |r| format!("{r:?}"))
            ),
            Action::Skip { code, .. } => format!("skip {} {}", item.key, code),
            _ => "?".to_owned(),
        })
        .map(|line| {
            // A conflict copy's own key carries a time; name it plainly.
            match line.find(" (conflict, ") {
                Some(at) if line.starts_with("copy ") => {
                    let rest = &line[line.find(" to ").unwrap_or(at)..];
                    let rest = &rest[rest.rfind(" to ").unwrap_or(0)..];
                    format!("copy a conflict copy{rest}")
                }
                _ => line,
            }
        })
        .collect();
    out.sort();
    out
}

fn expect(case: &Case, expected: &[&str]) {
    let mut expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    expected.sort();
    assert_eq!(case.shape(), expected, "mode {:?}", case.mode);
}

fn was() -> Entry {
    file("f.txt", "original", 0)
}
fn hub_edit() -> Entry {
    file("f.txt", "hub edited it", 100)
}
fn target_edit() -> Entry {
    file("f.txt", "target edited it too", 200)
}

// =============================================================================
// SPEC §6.1: detecting a change
// =============================================================================

#[test]
fn spec_6_1_unchanged_when_size_and_time_match_within_two_seconds() {
    let was = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T)));
    let near = was
        .clone()
        .with_modified(Some(Timestamp::from_millis(T + 2000)));
    let case = Case::new(SyncMode::TwoWay).history(&was, Some(near), Some(was.clone()));
    expect(&case, &[]);
    let far = was
        .clone()
        .with_modified(Some(Timestamp::from_millis(T + 2001)));
    let case = Case::new(SyncMode::TwoWay).history(&was, Some(far), Some(was.clone()));
    expect(&case, &["copy f.txt to target, old to trash"]);
}

#[test]
fn spec_6_1_a_different_size_is_a_change_whatever_the_time_says() {
    let was = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T)));
    let grown = was.clone().with_size(Some(11));
    let case = Case::new(SyncMode::TwoWay).history(&was, Some(grown), Some(was.clone()));
    expect(&case, &["copy f.txt to target, old to trash"]);
}

#[test]
fn spec_6_1_a_matching_version_tag_outranks_the_time() {
    let was = Entry::file(p("f.txt"), 10)
        .with_modified(Some(Timestamp::from_millis(T)))
        .with_version(Some(Version::new("v7")));
    // Same tag, a different time: unchanged. (A server that re-stamps.)
    let restamped = was
        .clone()
        .with_modified(Some(Timestamp::from_millis(T + 900_000)));
    let case = Case::new(SyncMode::TwoWay).history(&was, Some(restamped), Some(was.clone()));
    expect(&case, &[]);
    // A different tag, the same time and size: changed.
    let rewritten = was.clone().with_version(Some(Version::new("v8")));
    let case = Case::new(SyncMode::TwoWay).history(&was, Some(rewritten), Some(was.clone()));
    expect(&case, &["copy f.txt to target, old to trash"]);
}

#[test]
fn spec_6_1_each_side_is_compared_with_its_own_record_never_the_other_side() {
    // The two clocks disagree by an hour. Neither side changed.
    let hub = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T)));
    let target =
        Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T + 3_600_000)));
    let case = Case::new(SyncMode::TwoWay)
        .row(SnapshotEntry::file(
            "f.txt",
            side_state(&hub),
            side_state(&target),
            T,
        ))
        .hub(hub)
        .target(target);
    expect(&case, &[]);
}

#[test]
fn spec_6_1_equal_sizes_with_no_hash_ask_for_a_comparison_and_obey_it() {
    let was = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T)));
    let h = was
        .clone()
        .with_modified(Some(Timestamp::from_millis(T + 50_000)));
    let t = was
        .clone()
        .with_modified(Some(Timestamp::from_millis(T + 90_000)));
    let mut case = Case::new(SyncMode::TwoWay).history(&was, Some(h), Some(t));
    let plan = case.plan();
    assert_eq!(plan.wants_compare.len(), 1, "{plan:?}");
    assert_eq!(plan.wants_compare[0].key, "f.txt");
    case.compared.insert("f.txt".to_owned(), true);
    expect(&case, &["record f.txt"]);
    case.compared.insert("f.txt".to_owned(), false);
    assert!(case.shape().iter().any(|l| l.starts_with("conflict f.txt")));
}

// =============================================================================
// SPEC §6.2: the table of actions by mode, row by row
// =============================================================================

fn by_mode(build: impl Fn(SyncMode) -> Case, expected: [&[&str]; 3]) {
    for (mode, expected) in MODES.into_iter().zip(expected) {
        expect(&build(mode), expected);
    }
}

#[test]
fn spec_6_2_row_01_hub_changed_target_unchanged() {
    by_mode(
        |mode| Case::new(mode).history(&was(), Some(hub_edit()), Some(was())),
        [
            &["copy f.txt to target, old to trash"],
            &["copy f.txt to target, old to trash"],
            &["copy f.txt to target, old to trash"],
        ],
    );
}

#[test]
fn spec_6_2_row_01_hub_new_target_absent() {
    by_mode(
        |mode| Case::new(mode).hub(was()),
        [
            &["copy f.txt to target"],
            &["copy f.txt to target"],
            &["copy f.txt to target"],
        ],
    );
}

#[test]
fn spec_6_2_row_02_hub_unchanged_target_changed() {
    by_mode(
        |mode| Case::new(mode).history(&was(), Some(was()), Some(target_edit())),
        [
            &["copy f.txt to hub, old to trash"],
            // Restore the hub's version; the target's goes to trash.
            &["copy f.txt to target, old to trash"],
            // Leave both.
            &[],
        ],
    );
}

#[test]
fn spec_6_2_row_03_target_new_never_seen() {
    by_mode(
        |mode| Case::new(mode).target(was()),
        [
            &["copy f.txt to hub"],
            // Keep it and raise a conflict.
            &["conflict f.txt UnknownInMirror open"],
            // Leave it.
            &[],
        ],
    );
}

#[test]
fn spec_6_2_row_04_hub_deleted_target_unchanged() {
    by_mode(
        |mode| Case::new(mode).history(&was(), None, Some(was())),
        [
            &["trash f.txt on target"],
            &["trash f.txt on target"],
            // Leave it; forget the path.
            &["forget f.txt"],
        ],
    );
}

#[test]
fn spec_6_2_row_05_hub_unchanged_target_deleted() {
    by_mode(
        |mode| Case::new(mode).history(&was(), Some(was()), None),
        [
            &["trash f.txt on hub"],
            // Copy to target again.
            &["copy f.txt to target"],
            &["copy f.txt to target"],
        ],
    );
}

#[test]
fn spec_6_2_row_06_both_changed_to_the_same_content() {
    by_mode(
        |mode| {
            // The same bytes, written at different moments on each side.
            let h = file("f.txt", "the same edit", 100);
            let t = file("f.txt", "the same edit", 300);
            Case::new(mode).history(&was(), Some(h), Some(t))
        },
        [&["record f.txt"], &["record f.txt"], &["record f.txt"]],
    );
}

#[test]
fn spec_6_2_row_07_both_changed_to_different_content() {
    by_mode(
        |mode| Case::new(mode).history(&was(), Some(hub_edit()), Some(target_edit())),
        [
            // Conflict: keep both. The hub's keeps its name; the target's
            // is renamed beside it; both then exist on both sides.
            &[
                "conflict f.txt BothChanged KeepBoth",
                "rename f.txt to a conflict copy on target",
                "copy f.txt to target",
                "copy a conflict copy to hub",
            ],
            // The hub's version wins; the target's goes to trash.
            &["copy f.txt to target, old to trash"],
            // Conflict, and nothing flows back to the hub.
            &[
                "conflict f.txt BothChanged KeepBoth",
                "rename f.txt to a conflict copy on target",
                "copy f.txt to target",
            ],
        ],
    );
}

#[test]
fn spec_6_2_row_08_hub_changed_target_deleted() {
    by_mode(
        |mode| Case::new(mode).history(&was(), Some(hub_edit()), None),
        [
            &["copy f.txt to target"],
            &["copy f.txt to target"],
            &["copy f.txt to target"],
        ],
    );
}

#[test]
fn spec_6_2_row_09_hub_deleted_target_changed() {
    by_mode(
        |mode| Case::new(mode).history(&was(), None, Some(target_edit())),
        [
            // Restore to hub.
            &["copy f.txt to hub"],
            // Keep it and raise a conflict.
            &["conflict f.txt UnknownInMirror open"],
            // Leave it; forget the path.
            &["forget f.txt"],
        ],
    );
}

#[test]
fn spec_6_2_row_10_deleted_on_both() {
    by_mode(
        |mode| Case::new(mode).history(&was(), None, None),
        [&["forget f.txt"], &["forget f.txt"], &["forget f.txt"]],
    );
}

#[test]
fn spec_6_2_unchanged_on_both_plans_nothing() {
    for mode in MODES {
        let case = Case::new(mode).history(&was(), Some(was()), Some(was()));
        let plan = case.plan();
        assert!(plan.is_noop(), "{mode:?}: {plan:?}");
        assert!(plan.items.is_empty());
    }
}

#[test]
fn spec_6_2_rule_only_delete_what_ferry_put_there() {
    // A mirror target holds a file Ferry never synced, where the hub has a
    // different one. It is not overwritten.
    let case = Case::new(SyncMode::Mirror)
        .hub(file("f.txt", "the hub's", 0))
        .target(file("f.txt", "a stranger's file", 5));
    expect(&case, &["conflict f.txt UnknownInMirror open"]);
    assert_eq!(case.plan().summary.removes_on_target, 0);
}

#[test]
fn spec_6_2_rule_never_replace_a_file_with_an_empty_one() {
    for mode in MODES {
        let case = Case::new(mode).history(&was(), Some(file("f.txt", "", 100)), Some(was()));
        expect(&case, &["conflict f.txt EmptyReplacement open"]);
    }
    // The other way, in a two-way sync.
    let case =
        Case::new(SyncMode::TwoWay).history(&was(), Some(was()), Some(file("f.txt", "", 100)));
    expect(&case, &["conflict f.txt EmptyReplacement open"]);
    // An empty file where there was none is just a file.
    let case = Case::new(SyncMode::TwoWay).hub(file("new.txt", "", 0));
    expect(&case, &["copy new.txt to target"]);
    // Empty over empty is not a replacement of anything.
    let empty = file("f.txt", "", 0);
    let case = Case::new(SyncMode::TwoWay).history(
        &empty,
        Some(file("f.txt", "", 100).with_hash(None)),
        Some(empty.clone()),
    );
    assert!(
        !case.shape().iter().any(|l| l.contains("EmptyReplacement")),
        "{:?}",
        case.shape()
    );
}

#[test]
fn spec_6_2_mirror_and_add_only_plan_nothing_on_the_hub() {
    // P5 at the level of the plan: every row of the table, every rule.
    let states: [Option<Entry>; 3] = [None, Some(was()), Some(hub_edit())];
    let target_states: [Option<Entry>; 3] = [None, Some(was()), Some(target_edit())];
    for mode in [SyncMode::Mirror, SyncMode::AddOnly] {
        for rule in [
            ConflictRule::KeepBoth,
            ConflictRule::HubWins,
            ConflictRule::TargetWins,
            ConflictRule::NewestWins,
        ] {
            for h in &states {
                for t in &target_states {
                    for seen in [false, true] {
                        let mut case = Case::new(mode).rule(rule);
                        if seen {
                            case.snapshot.push(synced(&was(), &was()));
                        }
                        case.hub.extend(h.clone());
                        case.target.extend(t.clone());
                        let plan = case.plan();
                        for item in &plan.items {
                            assert_ne!(
                                item.side(),
                                Some(Side::Hub),
                                "{mode:?} {rule:?} {h:?} {t:?} {seen}: {item:?}"
                            );
                        }
                        assert_eq!(plan.summary.copy_to_hub, 0);
                        assert_eq!(plan.summary.removes_on_hub, 0);
                    }
                }
            }
        }
    }
}

#[test]
fn spec_6_2_add_only_never_plans_a_deletion() {
    // P6 at the level of the plan.
    let states: [Option<Entry>; 3] = [None, Some(was()), Some(hub_edit())];
    let target_states: [Option<Entry>; 3] = [None, Some(was()), Some(target_edit())];
    for h in &states {
        for t in &target_states {
            for seen in [false, true] {
                let mut case = Case::new(SyncMode::AddOnly);
                if seen {
                    case.snapshot.push(synced(&was(), &was()));
                }
                case.hub.extend(h.clone());
                case.target.extend(t.clone());
                let plan = case.plan();
                assert!(
                    !plan.items.iter().any(|i| matches!(
                        i.action,
                        Action::Trash { .. } | Action::RemoveDir { .. }
                    )),
                    "{h:?} {t:?} {seen}: {plan:?}"
                );
            }
        }
    }
}

// =============================================================================
// SPEC §6.3: folders, links and special files
// =============================================================================

#[test]
fn spec_6_3_an_empty_folder_is_synced_when_both_stores_can_hold_one() {
    let case = Case::new(SyncMode::TwoWay).hub(folder("empty"));
    expect(&case, &["mkdir empty on target"]);
    let mut case = Case::new(SyncMode::TwoWay).hub(folder("empty"));
    case.target_abilities = Abilities::all().without(Ability::EmptyFolders);
    expect(&case, &[]);
}

#[test]
fn spec_6_3_a_missing_folder_on_a_store_without_folders_is_not_a_deletion() {
    // The folder was synced when it held a file. The file is gone from
    // both; the bucket no longer lists the folder at all.
    let mut case = Case::new(SyncMode::TwoWay).hub(folder("photos"));
    case.target_abilities = Abilities::all().without(Ability::EmptyFolders);
    let plan = case.plan();
    assert_eq!(plan.summary.removes_on_hub, 0);
    assert!(
        !plan
            .items
            .iter()
            .any(|i| matches!(i.action, Action::RemoveDir { .. })),
        "{plan:?}"
    );
}

#[test]
fn spec_6_3_a_deleted_folder_goes_file_by_file_then_the_folder() {
    let a = file("album/a.jpg", "aaaa", 0);
    let b = file("album/sub/b.jpg", "bbbb", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(dir_row("album"))
        .row(dir_row("album/sub"))
        .row(synced(&a, &a))
        .row(synced(&b, &b))
        .target(folder("album"))
        .target(folder("album/sub"))
        .target(a.clone())
        .target(b.clone());
    expect(
        &case,
        &[
            "trash album/a.jpg on target",
            "trash album/sub/b.jpg on target",
            "rmdir album/sub on target",
            "rmdir album on target",
        ],
    );
    // Deepest first.
    let plan = case.plan();
    let order: Vec<&str> = plan
        .items
        .iter()
        .filter_map(|i| match &i.action {
            Action::RemoveDir { path, .. } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["album/sub", "album"]);
}

#[test]
fn spec_6_3_a_folder_holding_an_unseen_file_stays_with_the_file() {
    let a = file("album/a.jpg", "aaaa", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(dir_row("album"))
        .row(synced(&a, &a))
        .target(folder("album"))
        .target(a.clone())
        // Excluded by the built-in list, so the engine has not seen it.
        .target(file("album/.DS_Store", "finder", 0));
    expect(&case, &["trash album/a.jpg on target"]);
}

#[test]
fn spec_6_3_a_file_replaced_by_a_folder_is_a_deletion_and_a_new_item() {
    let old = file("thing", "was a file", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(folder("thing"))
        .hub(file("thing/inside.txt", "now a folder", 50))
        .target(old.clone());
    expect(
        &case,
        &[
            "trash thing on target",
            "mkdir thing on target",
            "copy thing/inside.txt to target",
        ],
    );
}

#[test]
fn spec_6_3_a_type_change_against_an_edit_is_a_conflict_that_keeps_both() {
    let old = file("thing", "was a file", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(folder("thing"))
        .hub(file("thing/inside.txt", "now a folder", 50))
        .target(file("thing", "edited as a file", 80));
    let shape = case.shape();
    assert!(
        shape.contains(&"conflict thing TypeChanged KeepBoth".to_owned()),
        "{shape:?}"
    );
    assert!(
        shape.contains(&"rename thing to a conflict copy on target".to_owned()),
        "{shape:?}"
    );
    assert!(!shape.iter().any(|l| l.starts_with("trash")), "{shape:?}");
}

/// SPEC §6.20, 10, and P4. A target put a file where a synced folder was.
/// The run trashes the folder's files on the hub, removes the folder and
/// copies the file. Killed after a file reached trash and before its item
/// was closed, it leaves the folder empty and the file's row in the
/// snapshot: the folder still makes way, with no conflict (scenario seed
/// 1798045758).
#[test]
fn spec_6_20_an_emptied_folder_makes_way_though_its_files_rows_remain() {
    let inner = file("thing/inner.txt", "synced", 0);
    for hub_folders in [true, false] {
        let mut case = Case::new(SyncMode::TwoWay)
            .row(synced(&inner, &inner))
            .hub(folder("thing"))
            .target(file("thing", "now a file", 50));
        if hub_folders {
            case = case.row(dir_row("thing"));
        }
        let shape = case.shape();
        assert!(
            !shape.iter().any(|l| l.contains("conflict")),
            "{hub_folders}: {shape:?}"
        );
        assert!(
            shape.contains(&"copy thing to hub".to_owned())
                && shape.contains(&"rmdir thing on hub".to_owned())
                && shape.contains(&"forget thing/inner.txt".to_owned()),
            "{hub_folders}: {shape:?}"
        );
    }
    // Not so while the folder holds anything the sync does not know.
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&inner, &inner))
        .hub(folder("thing"))
        .hub(file("thing/other.txt", "the user's", 60))
        .target(file("thing", "now a file", 50));
    let shape = case.shape();
    assert!(
        shape.contains(&"conflict thing TypeChanged KeepBoth".to_owned()),
        "{shape:?}"
    );
    assert!(!shape.iter().any(|l| l.starts_with("rmdir")), "{shape:?}");
}

#[test]
fn spec_6_3_links_are_skipped_and_reported_and_special_files_silently() {
    let case = Case::new(SyncMode::TwoWay)
        .hub(Entry::new(p("link"), EntryKind::Link))
        .hub(Entry::new(p("socket"), EntryKind::Other));
    let plan = case.plan();
    // In the run's report as skipped; not a standing issue.
    assert_eq!(shape(&plan), ["skip link link"]);
    assert_eq!(plan.summary.copy_to_target, 0);
}

#[test]
fn spec_6_3_a_link_is_never_mistaken_for_a_deletion() {
    // The file was synced; on the hub a link now stands in its place.
    let old = file("f.txt", "original", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(Entry::new(p("f.txt"), EntryKind::Link))
        .target(old.clone());
    let plan = case.plan();
    assert_eq!(plan.summary.removes_on_target, 0, "{plan:?}");
    assert_eq!(plan.summary.copy_to_hub, 0, "{plan:?}");
}

/// SPEC §10.4, "A file that is not whole": a vault lists a file it cannot
/// read as a damaged entry. A sync does nothing at its name on either
/// side, in any mode, and says so: the good copy on the other side is
/// neither deleted (the file was not removed) nor copied over it.
#[test]
fn spec_6_3_a_damaged_file_is_reported_and_never_mistaken_for_a_deletion() {
    let old = file("f.txt", "original", 0);
    let damaged = || Entry::new(p("f.txt"), EntryKind::Other).with_damaged(true);
    for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
        for on_hub in [true, false] {
            let case = Case::new(mode).row(synced(&old, &old));
            let case = if on_hub {
                case.hub(damaged()).target(old.clone())
            } else {
                case.hub(old.clone()).target(damaged())
            };
            let plan = case.plan();
            assert!(
                shape(&plan).is_empty(),
                "{mode:?} {on_hub}: {:?}",
                shape(&plan)
            );
            assert_eq!(plan.issues.len(), 1, "{mode:?} {on_hub}: {plan:?}");
            assert_eq!(plan.issues[0].code, "damaged");
            assert_eq!(plan.issues[0].path, "f.txt");
        }
        // Never synced, and damaged on one side: still nothing.
        let plan = Case::new(mode).hub(damaged()).plan();
        assert!(shape(&plan).is_empty(), "{mode:?}: {:?}", shape(&plan));
        assert_eq!(plan.issues.len(), 1);
    }
}

// =============================================================================
// SPEC §6.4: renames and moves
// =============================================================================

fn with_id(entry: Entry, id: &str) -> Entry {
    entry.with_store_id(Some(StoreId::new(id)))
}

#[test]
fn spec_6_4_a_rename_with_a_stable_id_transfers_nothing() {
    let old = with_id(file("old.txt", "content", 0), "id-1");
    let new = with_id(file("new.txt", "content", 0), "id-1");
    let t_old = with_id(file("old.txt", "content", 0), "t-9");
    for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
        let case = Case::new(mode)
            .row(SnapshotEntry::file(
                "old.txt",
                side_state(&old),
                side_state(&t_old),
                T,
            ))
            .hub(new.clone())
            .target(t_old.clone());
        expect(&case, &["move old.txt to new.txt on target"]);
        assert_eq!(case.plan().summary.bytes_to_target, 0);
    }
}

#[test]
fn spec_6_4_without_stable_ids_a_rename_is_a_deletion_and_a_new_file() {
    let old = file("old.txt", "content", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(file("new.txt", "content", 0))
        .target(old.clone());
    case.hub_abilities = Abilities::all().without(Ability::StableIds);
    expect(
        &case,
        &["copy new.txt to target", "trash old.txt on target"],
    );
}

#[test]
fn spec_6_4_an_edited_file_is_not_a_rename() {
    // Same ID, but the size differs: not "one rename".
    let old = with_id(file("old.txt", "content", 0), "id-1");
    let new = with_id(file("new.txt", "content, and more", 60), "id-1");
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(new)
        .target(old.clone());
    expect(
        &case,
        &["copy new.txt to target", "trash old.txt on target"],
    );
}

#[test]
fn spec_6_4_a_renamed_folder_moves_each_of_its_files() {
    let a = with_id(file("old/a.txt", "aaa", 0), "id-a");
    let b = with_id(file("old/b.txt", "bbbb", 0), "id-b");
    let case = Case::new(SyncMode::TwoWay)
        .row(dir_row("old"))
        .row(synced(&a, &a))
        .row(synced(&b, &b))
        .hub(folder("new"))
        .hub(with_id(file("new/a.txt", "aaa", 0), "id-a"))
        .hub(with_id(file("new/b.txt", "bbbb", 0), "id-b"))
        .target(folder("old"))
        .target(a.clone())
        .target(b.clone());
    expect(
        &case,
        &[
            "move old/a.txt to new/a.txt on target",
            "move old/b.txt to new/b.txt on target",
            "mkdir new on target",
            "rmdir old on target",
        ],
    );
    assert_eq!(case.plan().summary.bytes_to_target, 0);
}

#[test]
fn spec_6_4_add_only_never_follows_a_rename() {
    let old = with_id(file("old.txt", "content", 0), "id-1");
    let case = Case::new(SyncMode::AddOnly)
        .row(synced(&old, &old))
        .hub(with_id(file("new.txt", "content", 0), "id-1"))
        .target(old.clone());
    // The old name stays on the target (P6); the new one is added.
    expect(&case, &["copy new.txt to target", "forget old.txt"]);
}

// =============================================================================
// SPEC §6.5: the table of names, row by row
// =============================================================================

fn portable() -> Abilities {
    Abilities::all().with_names(NameRules::portable())
}

#[test]
fn spec_6_5_row_1_a_name_the_target_cannot_hold_is_skipped_and_reported() {
    for (name, code) in [
        ("what?.txt", "name_forbidden_character"),
        ("a:b.txt", "name_forbidden_character"),
        ("trailing.", "name_trailing_dot"),
        ("trailing ", "name_trailing_space"),
        ("CON", "name_reserved"),
        ("nul.txt", "name_reserved"),
        ("tab\there", "name_control_character"),
        ("dir?/inside.txt", "name_forbidden_character"),
    ] {
        let mut case = Case::new(SyncMode::TwoWay)
            .hub(file(name, "content", 0))
            .hub(file("fine.txt", "content", 0));
        case.target_abilities = portable();
        let plan = case.plan();
        let lines = shape(&plan);
        assert!(
            lines.contains(&"copy fine.txt to target".to_owned()),
            "{name}: {lines:?}"
        );
        assert_eq!(plan.summary.copy_to_target, 1, "{name}: {lines:?}");
        assert!(
            plan.issues.iter().any(|i| i.code == code),
            "{name}: {:?}",
            plan.issues
        );
    }
}

#[test]
fn spec_6_5_row_1_ferry_never_rewrites_a_name_to_make_it_fit() {
    let mut case = Case::new(SyncMode::TwoWay).hub(file("what?.txt", "content", 0));
    case.target_abilities = portable();
    let plan = case.plan();
    assert!(
        !plan.items.iter().any(|i| i.is_change()),
        "nothing is written under another name: {plan:?}"
    );
}

#[test]
fn spec_6_5_row_2_of_two_names_neither_of_which_is_there_the_first_in_sort_order_is_synced() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file("Readme.md", "capital", 0))
        .hub(file("readme.md", "small", 0));
    case.target_abilities = Abilities::all().without(Ability::CaseSensitive);
    let plan = case.plan();
    let lines = shape(&plan);
    assert_eq!(plan.summary.copy_to_target, 1, "{lines:?}");
    let copied = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Copy { source, .. } => Some(source.path.as_str().to_owned()),
            _ => None,
        })
        .unwrap();
    assert_eq!(copied, "Readme.md", "the first in sort order");
    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].path, "readme.md");
    assert_eq!(plan.issues[0].code, "case_collision");
}

#[test]
fn spec_6_5_row_2_the_skipped_twin_is_never_read_as_deleted() {
    // "Readme.md" is synced; "readme.md" is skipped. Neither is trashed
    // on any later run.
    let synced_one = file("Readme.md", "capital", 0);
    let mut row = synced(&synced_one, &synced_one);
    // Rows are kept under the pair's key: folded, where a side ignores case.
    row.path = key_of(&synced_one.path, false);
    assert_eq!(row.path, "readme.md");
    let mut case = Case::new(SyncMode::TwoWay)
        .row(row)
        .hub(synced_one.clone())
        .hub(file("readme.md", "small", 0))
        .target(synced_one.clone());
    case.target_abilities = Abilities::all().without(Ability::CaseSensitive);
    let plan = case.plan();
    assert_eq!(plan.summary.changes, 0, "{plan:?}");
}

/// The names of the files a plan copies, and the names it reports as
/// collisions.
fn copied_and_collided(plan: &Plan) -> (Vec<String>, Vec<String>) {
    let mut copied: Vec<String> = plan
        .items
        .iter()
        .filter_map(|i| match &i.action {
            Action::Copy { source, .. } => Some(source.path.as_str().to_owned()),
            _ => None,
        })
        .collect();
    copied.sort();
    let mut collided: Vec<String> = plan
        .issues
        .iter()
        .filter(|i| i.code.ends_with("_collision"))
        .map(|i| i.path.clone())
        .collect();
    collided.sort();
    (copied, collided)
}

fn no_case() -> Abilities {
    Abilities::all().without(Ability::CaseSensitive)
}

/// A row for a file synced under `key` as `hub` and `target`.
fn synced_as(key: &str, hub: &Entry, target: &Entry) -> SnapshotEntry {
    SnapshotEntry::file(key, side_state(hub), side_state(target), T)
}

#[test]
fn spec_6_5_row_2_the_name_already_there_keeps_its_place() {
    // The target holds `readme.md`. A `Readme.md` appears beside it on
    // the hub: it is first in sort order, and it is the one reported.
    let there = file("readme.md", "small", 0);
    let edited = file("readme.md", "small, edited", 90);
    for first in [false, true] {
        let mut case = Case::new(SyncMode::TwoWay)
            .hub(file("Readme.md", "capital", 50))
            .hub(edited.clone())
            .target(there.clone());
        if first {
            case = case.first();
        } else {
            case = case.row(synced(&there, &there));
        }
        case.target_abilities = no_case();
        let plan = case.plan();
        let (copied, collided) = copied_and_collided(&plan);
        assert_eq!(collided, ["Readme.md"], "first run: {first}");
        if first {
            // Two versions of one file on a first run: a conflict (§6.10),
            // between the two that share the name.
            assert_eq!(plan.summary.conflicts, 1, "{:?}", shape(&plan));
        } else {
            assert_eq!(copied, ["readme.md"], "{:?}", shape(&plan));
            assert_eq!(plan.summary.changes, 1, "{:?}", shape(&plan));
        }
        // Nothing is ever planned from or for the other name.
        assert!(
            !format!("{:?}", plan.items).contains("Readme.md"),
            "{:?}",
            plan.items
        );
    }
}

#[test]
fn spec_6_5_row_2_the_name_already_there_is_known_from_the_snapshot_when_the_other_side_lost_it() {
    // `readme.md` was synced; the target's copy has been deleted, and a
    // `Readme.md` has appeared on the hub. The deletion is of the file
    // that was synced, not of the one first in sort order.
    let was = file("readme.md", "small", 0);
    let newcomer = file("Readme.md", "capital", 50);
    let case = |mode| {
        let mut case = Case::new(mode)
            .row(synced(&was, &was))
            .hub(newcomer.clone())
            .hub(was.clone());
        case.target_abilities = no_case();
        case
    };
    let plan = case(SyncMode::TwoWay).plan();
    assert_eq!(shape(&plan), ["trash readme.md on hub"], "{plan:?}");
    assert_eq!(copied_and_collided(&plan).1, ["Readme.md"]);
    // A mirror puts back the file it had put there.
    let plan = case(SyncMode::Mirror).plan();
    assert_eq!(
        copied_and_collided(&plan),
        (vec!["readme.md".to_owned()], vec!["Readme.md".to_owned()])
    );

    // By stable ID, where the store has one, though the file has changed.
    let was = with_id(file("readme.md", "small", 0), "id-small");
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&was, &was))
        .hub(with_id(file("Readme.md", "capital", 50), "id-capital"))
        .hub(with_id(file("readme.md", "small, edited", 90), "id-small"));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(
        copied_and_collided(&plan),
        (vec!["readme.md".to_owned()], vec!["Readme.md".to_owned()])
    );
    assert_eq!(plan.summary.changes, 1, "{:?}", shape(&plan));
}

#[test]
fn spec_6_5_row_2_evidence_that_fits_both_names_or_neither_leaves_it_to_sort_order() {
    // A copy made with its times kept looks exactly like the original:
    // the snapshot cannot say which was synced.
    let was = file("readme.md", "small", 0);
    let mut case = Case::new(SyncMode::Mirror)
        .row(synced(&was, &was))
        .hub(file("Readme.md", "small", 0))
        .hub(was.clone());
    case.target_abilities = no_case();
    assert_eq!(copied_and_collided(&case.plan()).1, ["readme.md"]);

    // The target spells the name a third way: it is neither.
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(file("Readme.md", "same", 0))
        .hub(file("readme.md", "same", 0))
        .target(file("README.md", "same", 0));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(copied_and_collided(&plan).1, ["readme.md"]);
    assert_eq!(shape(&plan), ["record readme.md"]);
}

#[test]
fn spec_6_5_row_2_a_folder_already_there_keeps_its_place_with_all_below_it() {
    // The target holds `docs`. `Docs` appears on the hub with files of
    // its own, one of them under a name `docs` has too.
    let s = file("docs/s.txt", "old", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(dir_row("docs"))
        .row(synced(&s, &s))
        .hub(folder("Docs"))
        .hub(file("Docs/r.txt", "new", 50))
        .hub(file("Docs/s.txt", "another", 50))
        .hub(folder("docs"))
        .hub(file("docs/s.txt", "newer", 90))
        .hub(file("docs/t.txt", "added", 90))
        .target(folder("docs"))
        .target(s.clone())
        .target(file("docs/u.txt", "from the target", 90));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(
        shape(&plan),
        [
            "copy docs/s.txt to target, old to trash",
            "copy docs/t.txt to target",
            "copy docs/u.txt to hub",
        ]
    );
    assert_eq!(copied_and_collided(&plan).1, ["Docs"]);
    // What comes to the hub goes into the folder that is synced.
    let dest = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Copy {
                to: Side::Hub,
                dest,
                ..
            } => Some(dest.as_str().to_owned()),
            _ => None,
        })
        .unwrap();
    assert_eq!(dest, "docs/u.txt");
    // A file the target has under a name only the other folder holds is
    // not carried into either: nothing is done on the loser's account.
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(folder("Docs"))
        .hub(file("Docs/r.txt", "new", 50))
        .hub(folder("docs"))
        .target(folder("docs"))
        .target(file("docs/r.txt", "the target's", 90));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(plan.summary.changes, 0, "{:?}", shape(&plan));
    assert_eq!(copied_and_collided(&plan).1, ["Docs"]);
}

#[test]
fn spec_6_5_row_2_a_folder_is_known_from_the_snapshot_by_a_file_synced_in_it() {
    // The target's `docs` is gone, folder and all. The hub has `Docs`
    // and `docs`; the snapshot's rows are of the files in `docs`.
    let s = file("docs/s.txt", "old", 0);
    let mut case = Case::new(SyncMode::Mirror)
        .row(dir_row("docs"))
        .row(synced(&s, &s))
        .hub(folder("Docs"))
        .hub(file("Docs/s.txt", "another", 50))
        .hub(folder("docs"))
        .hub(s.clone());
    case.target_abilities = no_case();
    let plan = case.plan();
    let (copied, collided) = copied_and_collided(&plan);
    assert_eq!(copied, ["docs/s.txt"], "{:?}", shape(&plan));
    assert_eq!(collided, ["Docs"]);
}

#[test]
fn spec_6_5_row_2_of_three_names_the_one_there_is_synced_and_two_are_reported() {
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(folder("DOCS"))
        .hub(file("DOCS/a.txt", "1", 0))
        .hub(folder("Docs"))
        .hub(file("Docs/b.txt", "2", 0))
        .hub(folder("docs"))
        .hub(file("docs/c.txt", "3", 0))
        .target(folder("Docs"));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(
        copied_and_collided(&plan),
        (
            vec!["Docs/b.txt".to_owned()],
            vec!["DOCS".to_owned(), "docs".to_owned()]
        ),
        "{:?}",
        shape(&plan)
    );
    // Each is reported once, however many readings it took.
    assert_eq!(plan.issues.len(), 2, "{:?}", plan.issues);
}

#[test]
fn spec_6_5_row_2_the_rule_is_the_same_when_the_names_collide_on_the_target() {
    // The hub ignores case and holds `notes.txt`; the target tells
    // `Notes.txt` from `notes.txt` and holds both.
    let there = file("notes.txt", "small", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&there, &there))
        .hub(there.clone())
        .target(file("Notes.txt", "capital", 50))
        .target(file("notes.txt", "small, edited", 90));
    case.hub_abilities = no_case();
    let plan = case.plan();
    assert_eq!(shape(&plan), ["copy notes.txt to hub, old to trash"]);
    assert_eq!(plan.issues.len(), 1);
    assert_eq!(plan.issues[0].path, "Notes.txt");
    assert_eq!(plan.issues[0].side, Some(Side::Target));
}

#[test]
fn spec_6_5_row_2_a_collision_inside_a_folder_that_lost_is_not_reported() {
    // `Docs` loses to `docs`. That `Docs` holds two colliding names of
    // its own is nothing the target was ever going to be given.
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(folder("Docs"))
        .hub(file("Docs/A.txt", "1", 0))
        .hub(file("Docs/a.txt", "2", 0))
        .hub(folder("docs"))
        .hub(file("docs/c.txt", "3", 0))
        .target(folder("docs"));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(
        copied_and_collided(&plan),
        (vec!["docs/c.txt".to_owned()], vec!["Docs".to_owned()])
    );
}

#[test]
fn spec_6_5_row_3_of_two_unicode_forms_on_one_side_the_one_already_there_keeps_its_place() {
    // Both forms of one name on the hub; the target holds the decomposed
    // one, which is second in sort order.
    let composed = file("caf\u{e9}.txt", "composed", 50);
    let decomposed = file("cafe\u{301}.txt", "decomposed", 0);
    assert!(decomposed.path.as_str() < composed.path.as_str());
    for (held, reported) in [(&composed, &decomposed), (&decomposed, &composed)] {
        let case = Case::new(SyncMode::TwoWay)
            .row(synced_as("caf\u{e9}.txt", held, held))
            .hub(composed.clone())
            .hub(decomposed.clone())
            .target((*held).clone());
        let plan = case.plan();
        assert_eq!(plan.summary.changes, 0, "{:?}", shape(&plan));
        assert_eq!(plan.issues.len(), 1);
        assert_eq!(plan.issues[0].code, "unicode_collision");
        assert_eq!(plan.issues[0].path, reported.path.as_str());
    }
}

#[test]
fn spec_6_5_row_2_the_name_there_is_matched_through_its_unicode_form() {
    // The hub holds `Café` and `café`, composed. The target ignores case
    // and holds `café`, decomposed, as some file systems store it.
    let small = file("caf\u{e9}", "small", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(file("Caf\u{e9}", "capital", 0))
        .hub(small.clone())
        .target(file("cafe\u{301}", "small", 0));
    case.target_abilities = no_case();
    let plan = case.plan();
    assert_eq!(shape(&plan), ["record caf\u{e9}"]);
    assert_eq!(copied_and_collided(&plan).1, ["Caf\u{e9}"]);
}

#[test]
fn spec_6_5_row_3_one_name_in_two_unicode_forms_is_one_path() {
    // "é" composed on the hub, decomposed on the target.
    let composed = file("caf\u{e9}.txt", "content", 0);
    let decomposed = file("cafe\u{301}.txt", "content", 0);
    let case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(composed.clone())
        .target(decomposed.clone());
    expect(&case, &["record caf\u{e9}.txt"]);
    // An edit on the hub is written under the name the target already has.
    let edited = file("caf\u{e9}.txt", "content, edited", 90);
    let case = Case::new(SyncMode::TwoWay)
        .row(SnapshotEntry::file(
            "caf\u{e9}.txt",
            side_state(&composed),
            side_state(&decomposed),
            T,
        ))
        .hub(edited)
        .target(decomposed.clone());
    let plan = case.plan();
    let dest = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Copy { dest, .. } => Some(dest.as_str().to_owned()),
            _ => None,
        })
        .unwrap();
    assert_eq!(dest, "cafe\u{301}.txt");
}

#[test]
fn spec_6_5_row_4_two_files_with_one_name_the_newest_is_synced() {
    let case = Case::new(SyncMode::TwoWay)
        .hub(with_id(file("report.pdf", "older", 0), "d-1"))
        .hub(with_id(file("report.pdf", "the newer one", 500), "d-2"))
        .hub(with_id(file("report.pdf", "oldest!", -500), "d-3"));
    let plan = case.plan();
    assert_eq!(plan.summary.copy_to_target, 1);
    let source = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Copy { source, .. } => source.store_id.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(source.as_str(), "d-2");
    assert_eq!(plan.issues.len(), 2);
    assert!(plan.issues.iter().all(|i| i.code == "duplicate_name"));
}

#[test]
fn spec_6_5_row_5_a_path_longer_than_the_target_allows_is_skipped() {
    let long = format!("{}/{}.txt", "d".repeat(40), "n".repeat(40));
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file(&long, "content", 0))
        .hub(file("short.txt", "content", 0));
    case.target_abilities =
        Abilities::all().with_names(NameRules::unrestricted().with_max_path_bytes(60));
    let plan = case.plan();
    assert_eq!(plan.summary.copy_to_target, 1);
    assert!(
        plan.issues.iter().any(|i| i.code == "path_too_long"),
        "{:?}",
        plan.issues
    );
    let mut case = Case::new(SyncMode::TwoWay).hub(file(&"n".repeat(300), "content", 0));
    case.target_abilities =
        Abilities::all().with_names(NameRules::unrestricted().with_max_name_bytes(255));
    let plan = case.plan();
    assert_eq!(plan.summary.copy_to_target, 0);
    assert!(
        plan.issues.iter().any(|i| i.code == "name_too_long"),
        "{:?}",
        plan.issues
    );
}

#[test]
fn spec_6_5_a_file_that_cannot_be_named_on_the_other_side_is_never_deleted() {
    // It was synced once (the rules were looser); now the target cannot
    // hold the name. Its absence there is not a deletion.
    let odd = file("what?.txt", "content", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&odd, &odd))
        .hub(odd.clone());
    case.target_abilities = portable();
    let plan = case.plan();
    assert_eq!(plan.summary.removes_on_hub, 0, "{plan:?}");
    assert_eq!(shape(&plan), ["skip what?.txt name_forbidden_character"]);
    assert_eq!(
        plan.bookkeeping,
        [SnapshotChange::Forget("what?.txt".to_owned())]
    );
}

// =============================================================================
// SPEC §6.7: the table of conflicts, row by row, and the standing rules
// =============================================================================

#[test]
fn spec_6_7_row_1_both_changed_keeps_both_with_the_spec_s_name() {
    let case = Case::new(SyncMode::TwoWay).history(
        &file("notes.md", "original", 0),
        Some(file("notes.md", "hub edited it", 100)),
        Some(file("notes.md", "target edited it too", 200)),
    );
    let plan = case.plan();
    let to = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Rename { to, .. } => Some(to.as_str().to_owned()),
            _ => None,
        })
        .unwrap();
    // T is 2027-01-15 08:00 UTC.
    assert_eq!(to, "notes (conflict, Phone, 2027-01-15 08.00).md");
    let kept = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Conflict { kept_copy, .. } => kept_copy.clone(),
            _ => None,
        })
        .unwrap();
    assert_eq!(kept, to);
}

#[test]
fn spec_6_7_row_2_unknown_file_in_a_mirror_target_is_kept() {
    for case in [
        Case::new(SyncMode::Mirror).target(was()),
        Case::new(SyncMode::Mirror).history(&was(), None, Some(target_edit())),
        Case::new(SyncMode::Mirror)
            .first()
            .hub(hub_edit())
            .target(target_edit()),
    ] {
        let plan = case.plan();
        assert_eq!(shape(&plan), ["conflict f.txt UnknownInMirror open"]);
        assert_eq!(plan.summary.removes_on_target, 0);
        assert_eq!(plan.summary.open_conflicts, 1);
    }
}

#[test]
fn spec_6_7_row_3_empty_replacement_keeps_the_non_empty_file_and_asks() {
    // Under a standing rule that would pick the empty file.
    for rule in [ConflictRule::HubWins, ConflictRule::NewestWins] {
        let case = Case::new(SyncMode::TwoWay).rule(rule).history(
            &was(),
            Some(file("f.txt", "", 500)),
            Some(target_edit()),
        );
        expect(&case, &["conflict f.txt EmptyReplacement open"]);
    }
    // Keeping both replaces nothing: the non-empty file is kept beside it.
    let case = Case::new(SyncMode::TwoWay).history(
        &was(),
        Some(file("f.txt", "", 500)),
        Some(target_edit()),
    );
    let plan = case.plan();
    assert!(
        !plan.items.iter().any(|i| matches!(
            &i.action,
            Action::Copy {
                replaces: Some(_),
                ..
            } | Action::Trash { .. }
        )),
        "{plan:?}"
    );
}

#[test]
fn spec_6_7_row_4_type_changed_keeps_both() {
    let old = file("thing", "was a file", 0);
    let case = Case::new(SyncMode::TwoWay)
        .row(synced(&old, &old))
        .hub(file("thing", "edited as a file", 80))
        .target(folder("thing"))
        .target(file("thing/inside.txt", "now a folder", 50));
    let plan = case.plan();
    let lines = shape(&plan);
    assert!(
        lines.contains(&"conflict thing TypeChanged KeepBoth".to_owned()),
        "{lines:?}"
    );
    assert_eq!(
        plan.summary.removes_on_hub + plan.summary.removes_on_target,
        0
    );
    assert!(
        plan.needs_follow_up,
        "the rest is planned once the rename is done"
    );
}

#[test]
fn spec_6_7_rule_hub_wins_and_target_wins_trash_the_loser() {
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::HubWins)
        .history(&was(), Some(hub_edit()), Some(target_edit()));
    expect(
        &case,
        &[
            "conflict f.txt BothChanged KeepHub",
            "copy f.txt to target, old to trash",
        ],
    );
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::TargetWins)
        .history(&was(), Some(hub_edit()), Some(target_edit()));
    expect(
        &case,
        &[
            "conflict f.txt BothChanged KeepTarget",
            "copy f.txt to hub, old to trash",
        ],
    );
}

#[test]
fn spec_6_7_rule_newest_wins_compares_the_two_clocks() {
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::NewestWins)
        .history(&was(), Some(hub_edit()), Some(target_edit()));
    // The target's edit is the later one.
    expect(
        &case,
        &[
            "conflict f.txt BothChanged KeepTarget",
            "copy f.txt to hub, old to trash",
        ],
    );
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::NewestWins)
        .history(
            &was(),
            Some(file("f.txt", "hub edited it", 900)),
            Some(target_edit()),
        );
    expect(
        &case,
        &[
            "conflict f.txt BothChanged KeepHub",
            "copy f.txt to target, old to trash",
        ],
    );
}

#[test]
fn spec_6_7_rule_newest_wins_falls_back_to_keeping_both() {
    // Within two seconds of each other.
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::NewestWins)
        .history(
            &was(),
            Some(file("f.txt", "hub edited it", 100).with_hash(None)),
            Some(file("f.txt", "target edited it too", 101)),
        );
    assert!(
        case.shape()
            .contains(&"conflict f.txt BothChanged KeepBoth".to_owned()),
        "{:?}",
        case.shape()
    );
    // A side with no modified time.
    let case = Case::new(SyncMode::TwoWay)
        .rule(ConflictRule::NewestWins)
        .history(
            &was(),
            Some(hub_edit().with_modified(None)),
            Some(target_edit()),
        );
    assert!(
        case.shape()
            .contains(&"conflict f.txt BothChanged KeepBoth".to_owned()),
        "{:?}",
        case.shape()
    );
}

#[test]
fn spec_6_7_rule_target_wins_in_add_only_changes_nothing_anywhere() {
    // The rule picks the target's version; add-only never changes the hub
    // (P5) and the target already has its own. Both are left.
    let case = Case::new(SyncMode::AddOnly)
        .rule(ConflictRule::TargetWins)
        .history(&was(), Some(hub_edit()), Some(target_edit()));
    let plan = case.plan();
    assert_eq!(
        plan.summary.copy_to_hub + plan.summary.copy_to_target,
        0,
        "{plan:?}"
    );
    assert_eq!(
        plan.summary.removes_on_hub + plan.summary.removes_on_target,
        0
    );
}

#[test]
fn spec_6_14_a_conflict_copy_whose_name_is_left_out_stays_where_it_was_made() {
    let both =
        || Case::new(SyncMode::TwoWay).history(&was(), Some(hub_edit()), Some(target_edit()));
    let stays = [
        "conflict f.txt BothChanged KeepBoth",
        "rename f.txt to a conflict copy on target",
        "copy f.txt to target",
    ];
    // The filter speaks of `f.txt` alone, and so leaves out its copy.
    let mut case = both();
    case.filter = Filter::parse("*.txt\n!f.txt");
    expect(&case, &stays);
    // One that leaves out something else changes nothing.
    let mut case = both();
    case.filter = Filter::parse("*.log");
    let with_copy = [&stays[..], &["copy a conflict copy to hub"]].concat();
    expect(&case, &with_copy);
}

#[test]
fn spec_6_7_a_second_conflict_in_the_same_minute_gets_its_own_name() {
    // A conflict copy from an earlier run already has the name.
    let taken = file(
        "f (conflict, Phone, 2027-01-15 08.00).txt",
        "an earlier conflict",
        0,
    );
    let case = Case::new(SyncMode::TwoWay)
        .history(&was(), Some(hub_edit()), Some(target_edit()))
        .row(synced(&taken, &taken))
        .hub(taken.clone())
        .target(taken.clone());
    let plan = case.plan();
    let to = plan
        .items
        .iter()
        .find_map(|i| match &i.action {
            Action::Rename { to, .. } => Some(to.as_str().to_owned()),
            _ => None,
        })
        .unwrap();
    assert_ne!(to, taken.path.as_str());
    assert!(
        to.starts_with("f (conflict, Phone, 2027-01-15 08.00"),
        "{to}"
    );
    assert!(to.ends_with(".txt"));
}

// =============================================================================
// SPEC §6.8: trash is never scanned or synced
// =============================================================================

#[test]
fn spec_6_8_trash_and_temporary_files_are_never_planned() {
    let case = Case::new(SyncMode::TwoWay)
        .hub(folder(".sync-trash"))
        .hub(file(".sync-trash/2027-01-01/old.txt", "trashed", 0))
        .hub(file("dir/.report.pdf.~tmp-1f-2a", "partial", 0))
        .hub(file("sub/.sync-trash/2027-01-01/x", "nested", 0))
        .hub(file("real.txt", "real", 0));
    expect(&case, &["copy real.txt to target"]);
}

#[test]
fn spec_6_8_internal_names_cannot_be_included_again_by_a_filter() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file(".sync-trash/2027-01-01/old.txt", "trashed", 0))
        .hub(file("a/.b.txt.~old-job7", "aside", 0));
    case.filter = Filter::for_sync("!.sync-trash/\n!*.~old-*\n!*\n", None, false, false);
    expect(&case, &[]);
}

// =============================================================================
// SPEC §6.9: guards, bullet by bullet
// =============================================================================

fn many(n: usize) -> Vec<Entry> {
    (0..n)
        .map(|i| file(&format!("f{i:03}.txt"), &format!("content {i}"), 0))
        .collect()
}

/// `total` synced files, of which the hub has deleted `deleted`.
fn deletions(total: usize, deleted: usize) -> Case {
    let files = many(total);
    let mut case = Case::new(SyncMode::TwoWay);
    for (i, f) in files.iter().enumerate() {
        case.snapshot.push(synced(f, f));
        case.target.push(f.clone());
        if i >= deleted {
            case.hub.push(f.clone());
        }
    }
    case
}

#[test]
fn spec_6_9_bullet_1_more_than_a_quarter_and_more_than_ten_files() {
    // 11 of 40 is 27.5% and more than ten: stop.
    let plan = deletions(40, 11).plan();
    assert_eq!(
        plan.guards,
        [Guard::TooManyDeletes {
            side: Side::Target,
            removes: 11,
            files: 40,
            percent: 25
        }]
    );
    // 10 of 40 is exactly a quarter and exactly ten: neither is "more than".
    assert!(deletions(40, 10).plan().guards.is_empty());
    // 10 of 12 is 83%, but not more than ten files.
    assert!(deletions(12, 10).plan().guards.is_empty());
    // 11 of 100 is more than ten files, but only 11%.
    assert!(deletions(100, 11).plan().guards.is_empty());
    // 26 of 100: stop.
    assert_eq!(deletions(100, 26).plan().guards.len(), 1);
    assert!(deletions(100, 25).plan().guards.is_empty());
}

#[test]
fn spec_6_9_bullet_1_overwrites_count_as_much_as_deletions() {
    let files = many(40);
    let mut case = Case::new(SyncMode::TwoWay);
    for (i, f) in files.iter().enumerate() {
        case.snapshot.push(synced(f, f));
        case.target.push(f.clone());
        if i < 6 {
            // deleted in the hub
        } else if i < 12 {
            case.hub
                .push(file(f.path.as_str(), &format!("rewritten {i}!"), 400));
        } else {
            case.hub.push(f.clone());
        }
    }
    let plan = case.plan();
    assert!(
        matches!(
            plan.guards[..],
            [Guard::TooManyDeletes {
                side: Side::Target,
                removes: 12,
                ..
            }]
        ),
        "{:?}",
        plan.guards
    );
}

#[test]
fn spec_6_9_bullet_1_the_percentage_is_a_setting() {
    let case = deletions(100, 11);
    let plan = plan_pair(&PairInput {
        guard_percent: 10,
        ..input_of(&case)
    });
    assert_eq!(plan.guards.len(), 1);
}

fn input_of(case: &Case) -> PairInput<'_> {
    PairInput {
        mode: case.mode,
        rule: case.rule,
        first_run: case.first_run,
        needs_preview: false,
        review_first_run: case.review_first_run,
        hub: SideInput {
            entries: &case.hub,
            abilities: case.hub_abilities,
            label: "Hub",
            free: case.hub_free,
            identity_ok: case.hub_ok,
        },
        target: SideInput {
            entries: &case.target,
            abilities: case.target_abilities,
            label: "Phone",
            free: case.target_free,
            identity_ok: case.target_ok,
        },
        snapshot: &case.snapshot,
        filter: &case.filter,
        ignore_files: &case.ignore_files,
        gone_skips: &case.gone_skips,
        owed: &[],
        exclusions: &case.exclusions,
        limits: case.limits,
        guard_percent: 25,
        compared: &case.compared,
        now: T,
        utc_offset_minutes: 0,
    }
}

#[test]
fn spec_6_9_bullet_2_a_side_that_had_files_and_lists_empty() {
    // Three files only: far under the count limit, and still it stops.
    let plan = deletions(3, 3).plan();
    assert_eq!(plan.guards, [Guard::EmptySide { side: Side::Hub }]);
    let files = many(3);
    let mut case = Case::new(SyncMode::Mirror);
    for f in &files {
        case.snapshot.push(synced(f, f));
        case.hub.push(f.clone());
    }
    assert_eq!(
        case.plan().guards,
        [Guard::EmptySide { side: Side::Target }]
    );
    // Both sides empty with nothing in the snapshot: nothing to guard.
    assert!(Case::new(SyncMode::TwoWay).plan().guards.is_empty());
}

#[test]
fn spec_6_9_bullet_3_a_folder_that_is_not_the_one_remembered() {
    let files = many(3);
    let mut case = Case::new(SyncMode::TwoWay);
    for f in &files {
        case.snapshot.push(synced(f, f));
        case.hub.push(f.clone());
    }
    case.target_ok = false;
    // The engine sets the snapshot aside: a first run.
    case.first_run = true;
    let plan = case.plan();
    assert!(
        plan.guards
            .contains(&Guard::Identity { side: Side::Target })
    );
    assert_eq!(
        plan.summary.removes_on_hub + plan.summary.removes_on_target,
        0
    );
    assert_eq!(plan.summary.copy_to_target, 3);
}

#[test]
fn spec_6_9_a_first_run_that_only_copies_and_records_does_not_ask() {
    for mode in MODES {
        // Nothing at all.
        assert!(Case::new(mode).first().plan().guards.is_empty(), "{mode:?}");
        // One side holds files, the other none.
        let plan = Case::new(mode).first().hub(was()).plan();
        assert!(plan.guards.is_empty(), "{mode:?}");
        assert_eq!(plan.summary.copy_to_target, 1);
        // Both hold the same file, and the hub one more.
        let plan = Case::new(mode)
            .first()
            .hub(was())
            .target(was())
            .hub(file("more.txt", "new", 0))
            .plan();
        assert!(plan.guards.is_empty(), "{mode:?}");
        assert_eq!((plan.summary.records, plan.summary.copy_to_target), (1, 1));
    }
    // A two-way sync whose target alone holds files brings them to the
    // hub, and one where each side has files the other lacks copies both
    // ways, so long as they have a file in common.
    let plan = Case::new(SyncMode::TwoWay).first().target(was()).plan();
    assert!(plan.guards.is_empty());
    assert_eq!(plan.summary.copy_to_hub, 1);
    let plan = Case::new(SyncMode::TwoWay)
        .first()
        .hub(was())
        .target(was())
        .hub(file("h.txt", "hub only", 0))
        .target(file("t.txt", "target only", 0))
        .plan();
    assert!(plan.guards.is_empty());
    assert_eq!(
        (plan.summary.copy_to_hub, plan.summary.copy_to_target),
        (1, 1)
    );
}

#[test]
fn spec_6_9_a_first_run_asks_when_the_sync_is_set_to_review_it() {
    for mode in MODES {
        let mut case = Case::new(mode).first().hub(was());
        case.review_first_run = true;
        assert_eq!(case.plan().guards, [Guard::FirstRun], "{mode:?}");
        // Even with nothing to do.
        let mut case = Case::new(mode).first();
        case.review_first_run = true;
        assert_eq!(case.plan().guards, [Guard::FirstRun], "{mode:?}");
        // The setting is about first runs only.
        let mut case = Case::new(mode).hub(was());
        case.review_first_run = true;
        assert!(case.plan().guards.is_empty(), "{mode:?}");
    }
    // What makes a first run risky is still named beside it.
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(hub_edit())
        .target(target_edit());
    case.review_first_run = true;
    assert_eq!(
        case.plan().guards,
        [Guard::FirstRun, Guard::FirstRunConflicts { conflicts: 1 }]
    );
}

#[test]
fn spec_6_9_a_first_run_that_would_raise_a_conflict_asks() {
    // The same path, different content: in every mode and under every
    // rule, the rules that settle a conflict by overwriting included.
    for mode in MODES {
        for rule in [
            ConflictRule::KeepBoth,
            ConflictRule::HubWins,
            ConflictRule::TargetWins,
            ConflictRule::NewestWins,
        ] {
            let plan = Case::new(mode)
                .rule(rule)
                .first()
                .hub(hub_edit())
                .target(target_edit())
                .hub(file("same.txt", "same", 0))
                .target(file("same.txt", "same", 0))
                .plan();
            assert_eq!(
                plan.guards,
                [Guard::FirstRunConflicts { conflicts: 1 }],
                "{mode:?} {rule:?}"
            );
        }
    }
    // A mirror target that holds a file the hub lacks (SPEC §6.10).
    let plan = Case::new(SyncMode::Mirror)
        .first()
        .hub(was())
        .target(file("stranger.txt", "not the hub's", 0))
        .plan();
    assert_eq!(plan.guards, [Guard::FirstRunConflicts { conflicts: 1 }]);
    // A file on one side where the other has a folder that holds a file.
    for mode in MODES {
        let plan = Case::new(mode)
            .first()
            .hub(file("x", "a file", 0))
            .target(folder("x"))
            .target(file("x/inside.txt", "in a folder", 0))
            .plan();
        assert!(
            matches!(plan.guards[..], [Guard::FirstRunConflicts { conflicts: 1 }]),
            "{mode:?} {:?}",
            plan.guards
        );
    }
    // An empty folder that makes way for a file is no conflict and
    // deletes no file (SPEC §6.20, 10).
    let plan = Case::new(SyncMode::TwoWay)
        .first()
        .hub(file("x", "a file", 0))
        .target(folder("x"))
        .plan();
    assert!(plan.guards.is_empty(), "{:?}", plan.guards);
    // The count is the plan's.
    let mut case = Case::new(SyncMode::TwoWay).first();
    for i in 0..7 {
        case.hub.push(file(&format!("f{i}.txt"), "hub's", 0));
        case.target
            .push(file(&format!("f{i}.txt"), "the target's", 50));
    }
    assert_eq!(
        case.plan().guards,
        [Guard::FirstRunConflicts { conflicts: 7 }]
    );
}

#[test]
fn spec_6_9_a_first_run_that_would_merge_two_folders_with_nothing_in_common_asks() {
    let unrelated = |mode| {
        Case::new(mode)
            .first()
            .hub(file("h1.txt", "hub only", 0))
            .hub(file("h2.txt", "hub only too", 0))
            .target(file("t.txt", "target only", 0))
    };
    assert_eq!(
        unrelated(SyncMode::TwoWay).plan().guards,
        [Guard::UnrelatedFolders {
            to_hub: 1,
            to_target: 2
        }]
    );
    // One file in common is enough to say the folders belong together.
    let plan = unrelated(SyncMode::TwoWay).hub(was()).target(was()).plan();
    assert!(plan.guards.is_empty());
    // Folders of the same name are not files in common.
    let plan = unrelated(SyncMode::TwoWay)
        .hub(folder("Docs"))
        .target(folder("Docs"))
        .plan();
    assert_eq!(plan.guards.len(), 1);
    // Add-only copies one way and changes nothing that is there: it does
    // not ask. A mirror asks about the file it does not know.
    assert!(unrelated(SyncMode::AddOnly).plan().guards.is_empty());
    assert_eq!(
        unrelated(SyncMode::Mirror).plan().guards,
        [Guard::FirstRunConflicts { conflicts: 1 }]
    );
    // What a filter leaves out is not there to be merged.
    let mut case = unrelated(SyncMode::TwoWay);
    case.filter = Filter::for_sync("t.txt\n", None, false, false);
    assert!(case.plan().guards.is_empty());
    // An ordinary run never asks this, however little the sides share.
    let mut case = unrelated(SyncMode::TwoWay);
    case.first_run = false;
    assert!(case.plan().guards.is_empty());
}

#[test]
fn spec_6_9_a_first_run_is_held_by_every_other_guard_too() {
    // Free space (SPEC §6.17).
    let mut case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(file("a.bin", &"a".repeat(600), 0));
    case.target_free = Some(100);
    assert_eq!(
        case.plan().guards,
        [Guard::NoSpace {
            side: Side::Target,
            needed: 600,
            available: 100
        }]
    );
    // A folder that is not the one remembered (SPEC §6.19): the run is a first
    // run because the snapshot was set aside, and asks as it always did.
    let mut case = Case::new(SyncMode::TwoWay).first().hub(was()).target(was());
    case.snapshot.push(synced(&was(), &was()));
    case.hub_ok = false;
    assert_eq!(case.plan().guards, [Guard::Identity { side: Side::Hub }]);
    // A sync flagged to show its plan: reset, or changed (SPEC §6.18).
    let case = Case::new(SyncMode::TwoWay).first().hub(was());
    let plan = plan_pair(&PairInput {
        needs_preview: true,
        ..input_of(&case)
    });
    assert_eq!(plan.guards, [Guard::NeedsPreview]);
}

#[test]
fn spec_6_9_bullet_5_and_6_17_a_plan_that_does_not_fit() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file("a.bin", &"a".repeat(600), 0))
        .hub(file("b.bin", &"b".repeat(600), 0));
    case.target_free = Some(1000);
    assert_eq!(
        case.plan().guards,
        [Guard::NoSpace {
            side: Side::Target,
            needed: 1200,
            available: 1000
        }]
    );
    case.target_free = Some(1200);
    assert!(case.plan().guards.is_empty());
    // A store that reports nothing is not held to anything.
    case.target_free = None;
    assert!(case.plan().guards.is_empty());
}

// =============================================================================
// SPEC §6.10: the first run, bullet by bullet
// =============================================================================

#[test]
fn spec_6_10_bullet_1_same_size_and_hash_is_already_in_sync() {
    for mode in MODES {
        let case = Case::new(mode)
            .first()
            .hub(file("f.txt", "identical", 0))
            .target(file("f.txt", "identical", 7_000));
        expect(&case, &["record f.txt"]);
    }
}

#[test]
fn spec_6_10_bullet_1_same_size_and_time_within_two_seconds_is_already_in_sync() {
    let h = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T)));
    let t = Entry::file(p("f.txt"), 10).with_modified(Some(Timestamp::from_millis(T + 1500)));
    let case = Case::new(SyncMode::TwoWay).first().hub(h).target(t);
    expect(&case, &["record f.txt"]);
}

#[test]
fn spec_6_10_bullet_2_a_path_on_both_sides_that_differs_is_a_conflict() {
    let case = Case::new(SyncMode::TwoWay)
        .first()
        .hub(hub_edit())
        .target(target_edit());
    expect(
        &case,
        &[
            "conflict f.txt BothChanged KeepBoth",
            "rename f.txt to a conflict copy on target",
            "copy f.txt to target",
            "copy a conflict copy to hub",
        ],
    );
}

#[test]
fn spec_6_10_bullet_3_a_path_on_one_side_is_copied_but_never_from_target_in_one_way_modes() {
    by_mode(
        |mode| {
            Case::new(mode)
                .first()
                .hub(file("h.txt", "hub only", 0))
                .target(file("t.txt", "target only", 0))
        },
        [
            &["copy h.txt to target", "copy t.txt to hub"],
            &[
                "copy h.txt to target",
                "conflict t.txt UnknownInMirror open",
            ],
            &["copy h.txt to target"],
        ],
    );
}

#[test]
fn spec_6_10_nothing_is_ever_deleted_whatever_the_old_snapshot_says() {
    // An old snapshot claims twenty files were synced. On a first run it
    // is not believed (P8).
    for mode in MODES {
        for rule in [
            ConflictRule::KeepBoth,
            ConflictRule::HubWins,
            ConflictRule::TargetWins,
            ConflictRule::NewestWins,
        ] {
            let files = many(20);
            let mut case = Case::new(mode).rule(rule).first();
            for (i, f) in files.iter().enumerate() {
                case.snapshot.push(synced(f, f));
                if i % 2 == 0 {
                    case.hub.push(f.clone());
                } else {
                    case.target.push(f.clone());
                }
            }
            let plan = case.plan();
            assert!(
                !plan
                    .items
                    .iter()
                    .any(|i| matches!(i.action, Action::Trash { .. } | Action::RemoveDir { .. })),
                "{mode:?} {rule:?}"
            );
            assert_eq!(plan.summary.removes_on_hub, 0);
            assert_eq!(plan.summary.removes_on_target, 0);
            // The stale rows are set aside.
            assert!(
                plan.bookkeeping
                    .iter()
                    .any(|c| matches!(c, SnapshotChange::ForgetTree(root) if root.is_empty())),
                "{:?}",
                plan.bookkeeping
            );
        }
    }
}

// =============================================================================
// SPEC §6.14: filters and limits
// =============================================================================

#[test]
fn spec_6_14_a_filtered_path_is_ignored_on_both_sides() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file("a.log", "hub log", 0))
        .target(file("b.log", "target log", 0))
        .hub(file("keep.txt", "keep", 0));
    case.filter = Filter::for_sync("*.log\n", None, false, false);
    expect(&case, &["copy keep.txt to target"]);
}

#[test]
fn spec_6_14_a_path_that_becomes_excluded_is_dropped_and_left_alone() {
    let f = file("debug.log", "was synced", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&f, &f))
        .hub(f.clone());
    // The target's copy is gone, which would be a deletion to carry to the
    // hub, were the path still part of the sync.
    case.filter = Filter::for_sync("*.log\n", None, false, false);
    let plan = case.plan();
    assert!(plan.items.is_empty(), "{plan:?}");
    assert_eq!(
        plan.bookkeeping,
        [SnapshotChange::Forget("debug.log".to_owned())]
    );
}

#[test]
fn spec_6_14_a_path_that_becomes_included_is_treated_as_on_a_first_run() {
    // No row (it was dropped when excluded). Present on both sides and
    // identical: matched. Present on one: copied. Nothing deleted.
    let case = Case::new(SyncMode::TwoWay)
        .hub(file("a.log", "same", 0))
        .target(file("a.log", "same", 0))
        .target(file("b.log", "target only", 0));
    expect(&case, &["record a.log", "copy b.log to hub"]);
}

#[test]
fn spec_6_14_git_is_excluded_unless_the_sync_opts_in() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file(".git/HEAD", "ref: refs/heads/main", 0))
        .hub(file("src/main.rs", "fn main() {}", 0));
    expect(
        &case,
        &["copy src/main.rs to target", "mkdir src on target"],
    );
    case.filter = Filter::for_sync("", None, true, false);
    assert_eq!(case.plan().summary.copy_to_target, 2);
}

#[test]
fn spec_6_14_hidden_files_are_included_by_default() {
    let case = Case::new(SyncMode::TwoWay)
        .hub(file(".env.example", "KEY=", 0).with_hidden(true))
        .hub(file(".config/tool.toml", "x = 1", 0));
    assert_eq!(case.plan().summary.copy_to_target, 2);
}

#[test]
fn spec_6_14_limits_leave_large_and_old_files_alone() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file("big.bin", &"x".repeat(2000), 0))
        .hub(file("small.bin", "x", 0))
        .hub(file("ancient.txt", "old", -86_400 * 400));
    case.limits = Limits {
        max_size: Some(1000),
        oldest_modified: Some(T - 86_400_000 * 365),
    };
    expect(&case, &["copy small.bin to target"]);
}

#[test]
fn spec_6_14_a_file_that_grows_past_the_limit_is_left_not_deleted() {
    let f = file("grows.bin", "small", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&f, &f))
        .hub(file("grows.bin", &"x".repeat(2000), 300))
        .target(f.clone());
    case.limits.max_size = Some(1000);
    let plan = case.plan();
    assert_eq!(plan.summary.removes_on_target, 0, "{plan:?}");
    assert_eq!(plan.summary.copy_to_target, 0, "{plan:?}");
    assert_eq!(plan.summary.copy_to_hub, 0, "{plan:?}");
}

// =============================================================================
// SPEC §6.15: the table of exclusions, the rows the planner answers
// =============================================================================

fn excluded(path: &str, is_folder: bool) -> Excluded {
    Excluded {
        key: path.to_owned(),
        folder: is_folder,
    }
}

#[test]
fn spec_6_15_row_what_does_a_run_do_with_an_excluded_path() {
    // Ignores it on both sides. It is not in the snapshot. A file that
    // appears there is neither copied nor deleted, and a deletion on the
    // hub does not reach the target.
    let seen = file("movies/old.mkv", "synced before", 0);
    let mut case = Case::new(SyncMode::TwoWay)
        .row(synced(&seen, &seen))
        // Deleted on the hub; still on the target.
        .target(folder("movies"))
        .target(seen.clone())
        // Appeared on each side.
        .hub(folder("movies"))
        .hub(file("movies/new.mkv", "new in hub", 0))
        .target(file("movies/mine.mkv", "new in target", 0))
        .hub(file("notes.txt", "notes", 0));
    case.exclusions = vec![excluded("movies", true)];
    let plan = case.plan();
    assert_eq!(shape(&plan), ["copy notes.txt to target"]);
    assert_eq!(
        plan.bookkeeping,
        [SnapshotChange::Forget("movies/old.mkv".to_owned())],
        "it is not in the snapshot"
    );
}

#[test]
fn spec_6_15_row_an_exclusion_of_one_file_covers_only_that_file() {
    let mut case = Case::new(SyncMode::TwoWay)
        .hub(file("a/skip.bin", "skip", 0))
        .hub(file("a/skip.bin.txt", "a neighbour", 0))
        .hub(file("a/take.bin", "take", 0));
    case.exclusions = vec![excluded("a/skip.bin", false)];
    expect(
        &case,
        &[
            "copy a/skip.bin.txt to target",
            "copy a/take.bin to target",
            "mkdir a on target",
        ],
    );
}

#[test]
fn spec_6_15_row_included_again_is_a_first_run_for_that_path() {
    // Excluded with copies kept; both sides moved on; now included again.
    let case = Case::new(SyncMode::Mirror)
        .hub(file("movies/a.mkv", "same on both", 0))
        .target(file("movies/a.mkv", "same on both", 0))
        .hub(file("movies/b.mkv", "only in hub", 0))
        .target(file("movies/c.mkv", "only in target", 0));
    let plan = case.plan();
    assert_eq!(
        shape(&plan),
        [
            "conflict movies/c.mkv UnknownInMirror open",
            "copy movies/b.mkv to target",
            "record movies/a.mkv",
        ]
    );
    assert_eq!(plan.summary.removes_on_target, 0, "nothing is deleted");
}

// =============================================================================
// SPEC §7, P3: a plan applied leaves nothing to plan
// =============================================================================

#[test]
fn spec_7_p3_what_counts_as_an_action() {
    // A link is reported on every run, and an open conflict is met again
    // on every run; neither changes a store or the snapshot.
    let case = Case::new(SyncMode::Mirror)
        .hub(Entry::new(p("link"), EntryKind::Link))
        .target(was());
    let plan = case.plan();
    assert_eq!(plan.items.len(), 2);
    assert!(plan.is_noop());
    assert_eq!(plan.summary.changes, 0);
}
