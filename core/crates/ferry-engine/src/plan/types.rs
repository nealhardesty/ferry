//! What goes into the planner and what comes out.

use std::collections::HashMap;

use ferry_db::{
    ConflictKind, ConflictResolution, ConflictRule, ItemAction, Side, SideState, SnapshotChange,
    SnapshotEntry, SyncMode,
};
use ferry_store::{Abilities, ContentHash, Entry, HashAlgorithm, RelPath};
use serde::{Deserialize, Serialize};

use crate::filter::{Filter, is_ignore_name};
use crate::names::split_parent;

/// One side of a pair, as the planner sees it.
#[derive(Clone, Copy, Debug)]
pub struct SideInput<'a> {
    /// Everything below the side's root, as a complete `walk` returned it.
    /// The planner must never be handed a partial listing.
    pub entries: &'a [Entry],
    /// What the side's store can do (ARCHITECTURE §6.3).
    pub abilities: Abilities,
    /// The side's name for conflict copies (SPEC §6.7): Ferry's device
    /// name for a device folder, the connection's name for a remote one.
    pub label: &'a str,
    /// Free space the side reports, for the space check (SPEC §6.17).
    pub free: Option<u64>,
    /// Whether the side's identity marker is the one the snapshot was
    /// taken against (SPEC §6.19). `true` when there is nothing to check.
    pub identity_ok: bool,
}

/// An item left out of a pair by hand (SPEC §6.15), in the pair's key form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    /// The item's key.
    pub key: String,
    /// Whether it is a folder, which covers everything below it.
    pub folder: bool,
}

impl Excluded {
    /// Whether this exclusion covers `key`.
    #[must_use]
    pub fn covers(&self, key: &str) -> bool {
        match key.strip_prefix(self.key.as_str()) {
            Some("") => true,
            Some(rest) => self.folder && (self.key.is_empty() || rest.starts_with('/')),
            None => false,
        }
    }
}

/// A `.syncignore` file as a listing showed it (SPEC §6.14).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoreFile {
    /// The side it is on.
    pub side: Side,
    /// The file as listed.
    pub entry: Entry,
    /// What it says. `None`: it cannot be read, and its folder is left
    /// alone for this run.
    pub text: Option<String>,
}

/// A folder a sync skips because of a `.syncignore` (SPEC §6.15).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SkippedFolder {
    /// The side whose file says so.
    pub side: Side,
    /// The folder, as that side spells it. `""` is the side's top.
    pub path: String,
    /// The folder is gone from that side, its file with it, and the other
    /// side still has it: it stays skipped (SPEC §6.14).
    pub gone: bool,
}

/// The optional limits of a sync (SPEC §6.14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Files larger than this are left out. The caller has already chosen
    /// between the ordinary limit and the one for mobile data.
    pub max_size: Option<u64>,
    /// Files modified before this are left out.
    pub oldest_modified: Option<i64>,
}

/// Everything the planner is a function of (ARCHITECTURE §1). No store, no
/// database, no clock: the time of the run is data.
#[derive(Clone, Copy, Debug)]
pub struct PairInput<'a> {
    /// The sync's mode (SPEC §5.1).
    pub mode: SyncMode,
    /// The sync's conflict rule (SPEC §6.7).
    pub rule: ConflictRule,
    /// Whether the pair has no trustworthy snapshot (SPEC §6.10). The
    /// planner then ignores `snapshot` and never deletes.
    pub first_run: bool,
    /// Whether the sync is flagged to show its plan before applying
    /// (SPEC §6.18).
    pub needs_preview: bool,
    /// Whether the sync asks before every first run, safe or not: its
    /// "review the first run before it applies" setting (SPEC §6.10).
    pub review_first_run: bool,
    /// The hub.
    pub hub: SideInput<'a>,
    /// The target.
    pub target: SideInput<'a>,
    /// The pair's snapshot.
    pub snapshot: &'a [SnapshotEntry],
    /// The patterns that apply (SPEC §6.14), already compiled: the
    /// built-in ones and the sync's own.
    pub filter: &'a Filter,
    /// The `.syncignore` files the listings show, on both sides. One in a
    /// folder that is out in any case may be missing.
    pub ignore_files: &'a [IgnoreFile],
    /// Folders skipped at the last run that are gone from the side whose
    /// file skipped them, while the other side has them (SPEC §6.14).
    pub gone_skips: &'a [SkippedFolder],
    /// What is left out by hand (SPEC §6.15).
    pub exclusions: &'a [Excluded],
    /// Size and age limits.
    pub limits: Limits,
    /// The guard's percentage (SPEC §6.9).
    pub guard_percent: u8,
    /// Content comparisons already made, by key: `true` when the two
    /// sides hold the same bytes. The planner asks for the ones it lacks
    /// in [`Plan::wants_compare`] (SPEC §6.1).
    pub compared: &'a HashMap<String, bool>,
    /// The time of the run, in Unix milliseconds. Names conflict copies.
    pub now: i64,
    /// Minutes east of UTC, for the time in a conflict copy's name.
    pub utc_offset_minutes: i32,
}

/// Why a plan item exists. Every item explains itself: the preview screen
/// shows this (SPEC §6.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Reason {
    /// New on the hub; the target has never had it.
    NewOnHub,
    /// Changed on the hub since the last sync.
    ChangedOnHub,
    /// New on the target; the hub has never had it.
    NewOnTarget,
    /// Changed on the target since the last sync.
    ChangedOnTarget,
    /// Deleted on the hub, unchanged on the target.
    DeletedOnHub,
    /// Deleted on the target, unchanged on the hub.
    DeletedOnTarget,
    /// Deleted on the target; this mode puts it back.
    MissingOnTarget,
    /// Changed on the target; a mirror restores the hub's version.
    MirrorRestores,
    /// Changed on one side and deleted on the other: the change wins.
    ChangeBeatsDelete,
    /// Both sides changed, to the same content.
    SameContent,
    /// Both sides already held the same file before Ferry saw it.
    AlreadyInSync,
    /// Gone from both sides.
    GoneFromBoth,
    /// Deleted on the hub; an add-only sync leaves the target's copy and
    /// stops tracking it.
    LetGo,
    /// Both changed in a mirror: the hub's version wins.
    HubWinsInMirror,
    /// Both sides changed to different content.
    BothChanged,
    /// A conflict copy: the target's version, renamed beside the hub's.
    ConflictCopy,
    /// The hub's version of a conflicted file, going to the target.
    ConflictHubVersion,
    /// The standing rule chose the hub's version.
    RuleHubWins,
    /// The standing rule chose the target's version.
    RuleTargetWins,
    /// The standing rule chose the newer version.
    RuleNewestWins,
    /// A mirror target holds a file Ferry never put there.
    UnknownInMirror,
    /// A zero-byte file would replace a non-empty one.
    EmptyReplacement,
    /// A file became a folder, or a folder a file, and the other side
    /// changed too.
    TypeChanged,
    /// A file was replaced by a folder of the same name.
    ReplacedByFolder,
    /// A folder was replaced by a file of the same name.
    ReplacedByFile,
    /// Renamed or moved on the hub.
    RenamedOnHub,
    /// Renamed or moved on the target.
    RenamedOnTarget,
    /// A new folder.
    NewFolder,
    /// A folder deleted on the other side, now empty here.
    FolderDeleted,
    /// A link: not followed and not copied.
    Link,
    /// The destination cannot hold this name.
    NameNotAllowed,
    /// The destination cannot be written.
    ReadOnly,
    /// An exclusion's copies are being removed (SPEC §6.15).
    ExclusionRemoved,
}

impl Reason {
    /// A stable code, stored as the run item's detail.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NewOnHub => "new_on_hub",
            Self::ChangedOnHub => "changed_on_hub",
            Self::NewOnTarget => "new_on_target",
            Self::ChangedOnTarget => "changed_on_target",
            Self::DeletedOnHub => "deleted_on_hub",
            Self::DeletedOnTarget => "deleted_on_target",
            Self::MissingOnTarget => "missing_on_target",
            Self::MirrorRestores => "mirror_restores",
            Self::ChangeBeatsDelete => "change_beats_delete",
            Self::SameContent => "same_content",
            Self::AlreadyInSync => "already_in_sync",
            Self::GoneFromBoth => "gone_from_both",
            Self::LetGo => "let_go",
            Self::HubWinsInMirror => "hub_wins_in_mirror",
            Self::BothChanged => "both_changed",
            Self::ConflictCopy => "conflict_copy",
            Self::ConflictHubVersion => "conflict_hub_version",
            Self::RuleHubWins => "rule_hub_wins",
            Self::RuleTargetWins => "rule_target_wins",
            Self::RuleNewestWins => "rule_newest_wins",
            Self::UnknownInMirror => "unknown_in_mirror",
            Self::EmptyReplacement => "empty_replacement",
            Self::TypeChanged => "type_changed",
            Self::ReplacedByFolder => "replaced_by_folder",
            Self::ReplacedByFile => "replaced_by_file",
            Self::RenamedOnHub => "renamed_on_hub",
            Self::RenamedOnTarget => "renamed_on_target",
            Self::NewFolder => "new_folder",
            Self::FolderDeleted => "folder_deleted",
            Self::Link => "link",
            Self::NameNotAllowed => "name_not_allowed",
            Self::ReadOnly => "read_only",
            Self::ExclusionRemoved => "exclusion_removed",
        }
    }

    /// The reason in plain words, for logs and the command line. The apps
    /// choose their own wording from the code (SPEC §22.4).
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::NewOnHub => "new on the hub",
            Self::ChangedOnHub => "changed on the hub",
            Self::NewOnTarget => "new on the target",
            Self::ChangedOnTarget => "changed on the target",
            Self::DeletedOnHub => "deleted on the hub",
            Self::DeletedOnTarget => "deleted on the target",
            Self::MissingOnTarget => "missing on the target; this mode puts it back",
            Self::MirrorRestores => "changed on the target; the mirror restores the hub's version",
            Self::ChangeBeatsDelete => {
                "changed on one side and deleted on the other; the change is kept"
            }
            Self::SameContent => "both sides changed to the same content",
            Self::AlreadyInSync => "already the same on both sides",
            Self::GoneFromBoth => "gone from both sides",
            Self::LetGo => "deleted on the hub; an add-only sync keeps the target's copy",
            Self::HubWinsInMirror => "both sides changed; in a mirror the hub's version wins",
            Self::BothChanged => "both sides changed to different content",
            Self::ConflictCopy => {
                "the target's version is kept beside the hub's as a conflict copy"
            }
            Self::ConflictHubVersion => "the hub's version of a conflicted file",
            Self::RuleHubWins => "both sides changed; the sync's rule keeps the hub's version",
            Self::RuleTargetWins => {
                "both sides changed; the sync's rule keeps the target's version"
            }
            Self::RuleNewestWins => "both sides changed; the sync's rule keeps the newer version",
            Self::UnknownInMirror => "the mirror target holds a file Ferry never put there",
            Self::EmptyReplacement => "an empty file would replace a non-empty one",
            Self::TypeChanged => "a file on one side is a folder on the other",
            Self::ReplacedByFolder => "replaced by a folder of the same name",
            Self::ReplacedByFile => "replaced by a file of the same name",
            Self::RenamedOnHub => "renamed or moved on the hub",
            Self::RenamedOnTarget => "renamed or moved on the target",
            Self::NewFolder => "a new folder",
            Self::FolderDeleted => "the folder was deleted on the other side",
            Self::Link => "a link; links are not followed and not copied",
            Self::NameNotAllowed => "the destination cannot hold this name",
            Self::ReadOnly => "the destination cannot be written",
            Self::ExclusionRemoved => "left out of the sync; its copy is removed to free space",
        }
    }
}

/// A rename the other side already made, being followed (SPEC §6.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// The key the file had.
    pub from_key: String,
    /// The file where it now is on the side that renamed it.
    pub other: Entry,
}

/// What a plan item does.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Action {
    /// Copy `source` from the other side to `dest` on `to`. `replaces` is
    /// the file now at the destination, which goes to trash; `None` means
    /// the destination must be absent.
    Copy {
        /// The side written to.
        to: Side,
        /// The file to copy, on the other side.
        source: Entry,
        /// Where it goes.
        dest: RelPath,
        /// What is there now.
        replaces: Option<Entry>,
    },
    /// Move `entry` on `side` to that side's trash.
    Trash {
        /// The side.
        side: Side,
        /// The file.
        entry: Entry,
    },
    /// Rename `from` to `to` on `side`.
    Rename {
        /// The side.
        side: Side,
        /// The item as it is now.
        from: Entry,
        /// Its new path. Must be free.
        to: RelPath,
        /// Set when this follows a rename on the other side; `None` for a
        /// conflict copy, which changes no snapshot row.
        moved: Option<Moved>,
    },
    /// Create a folder on `side`.
    CreateDir {
        /// The side.
        side: Side,
        /// The folder.
        path: RelPath,
    },
    /// Remove a folder on `side`, if it is empty when the time comes.
    RemoveDir {
        /// The side.
        side: Side,
        /// The folder.
        path: RelPath,
    },
    /// Write the snapshot row; touch no file. `same` says the two sides
    /// hold the same content.
    Record {
        /// The hub's file.
        hub: Entry,
        /// The target's file.
        target: Entry,
        /// Whether the contents are equal.
        same: bool,
    },
    /// Drop the snapshot row; touch no file.
    Forget,
    /// Report a conflict (SPEC §6.7). The files are changed, if at all, by
    /// the items beside this one.
    Conflict {
        /// Which kind.
        kind: ConflictKind,
        /// The hub's item, if it has one.
        hub: Option<Entry>,
        /// The target's item, if it has one.
        target: Option<Entry>,
        /// How the sync's rule settled it. `None` leaves it open in the
        /// inbox.
        resolution: Option<ConflictResolution>,
        /// The key of the conflict copy, when both were kept.
        kept_copy: Option<String>,
    },
    /// Nothing can be done with the path; listed so the run reports it.
    Skip {
        /// The side the path could not go to, or was found on.
        side: Option<Side>,
        /// A stable reason code.
        code: String,
    },
}

/// One action of a plan, with its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanItem {
    /// The path as the snapshot keys it. For a followed rename, the new
    /// key.
    pub key: String,
    /// What to do.
    pub action: Action,
    /// Why.
    pub reason: Reason,
}

impl PlanItem {
    /// The bytes the item will transfer.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        match &self.action {
            Action::Copy { source, .. } => source.size.unwrap_or(0),
            _ => 0,
        }
    }

    /// The side the item writes to, if it writes.
    #[must_use]
    pub fn side(&self) -> Option<Side> {
        match &self.action {
            Action::Copy { to, .. } => Some(*to),
            Action::Trash { side, .. }
            | Action::Rename { side, .. }
            | Action::CreateDir { side, .. }
            | Action::RemoveDir { side, .. } => Some(*side),
            Action::Skip { side, .. } => *side,
            _ => None,
        }
    }

    /// The journal's word for the action (ARCHITECTURE §8).
    #[must_use]
    pub fn journal_action(&self) -> ItemAction {
        match &self.action {
            Action::Copy { .. } => ItemAction::Copy,
            Action::Trash { .. } => ItemAction::Trash,
            Action::Rename { .. } => ItemAction::Rename,
            Action::CreateDir { .. } => ItemAction::CreateDir,
            Action::RemoveDir { .. } => ItemAction::RemoveDir,
            Action::Record { .. } => ItemAction::Record,
            Action::Forget => ItemAction::Forget,
            Action::Conflict { .. } => ItemAction::Conflict,
            Action::Skip { .. } => ItemAction::Skip,
        }
    }

    /// Whether the item changes a store or the snapshot. A skipped path
    /// and a conflict's report are not changes: a plan with only those is
    /// a plan that does nothing (P3, SPEC §7).
    #[must_use]
    pub fn is_change(&self) -> bool {
        !matches!(self.action, Action::Skip { .. } | Action::Conflict { .. })
    }

    /// Whether the item removes or overwrites a file on `side`, which is
    /// what the guard counts (SPEC §6.9).
    #[must_use]
    pub fn removes_on(&self, side: Side) -> bool {
        match &self.action {
            Action::Trash { side: s, .. } => *s == side,
            Action::Copy { to, replaces, .. } => *to == side && replaces.is_some(),
            _ => false,
        }
    }

    /// The order items are applied in. Renames free and claim names first;
    /// files go to trash before the folders that held them are removed;
    /// folders exist before files are copied into them; bookkeeping is
    /// last.
    pub(crate) fn stage(&self) -> u8 {
        match &self.action {
            Action::Rename { .. } => 0,
            Action::Trash { .. } => 1,
            Action::RemoveDir { .. } => 2,
            Action::CreateDir { .. } => 3,
            Action::Copy { .. } => 4,
            Action::Record { .. } | Action::Forget => 5,
            Action::Conflict { .. } | Action::Skip { .. } => 6,
        }
    }

    /// The folder whose `.syncignore` this puts in the trash. That waits for
    /// everything else in the folder (SPEC §6.14): what only that file
    /// brings into the sync would be left where it is, half done, by a run
    /// that was cut off in between.
    pub(crate) fn ends_rules_of(&self) -> Option<&str> {
        match &self.action {
            // By any spelling: to wait for nothing costs nothing.
            Action::Trash { entry, .. } if is_ignore_name(entry.name(), false) => {
                Some(split_parent(&self.key).0)
            }
            _ => None,
        }
    }
}

/// A reason a run stops before applying anything, and asks (SPEC §6.9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "guard", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Guard {
    /// It is the first run of the pair, and the sync is set to review
    /// every first run (SPEC §6.10). A first run of a sync that is not
    /// stops only for what makes it risky: [`Guard::FirstRunConflicts`],
    /// [`Guard::UnrelatedFolders`] and the guards any run has.
    FirstRun,
    /// A first run would raise conflicts: the two folders hold different
    /// things under the same name, which is the mark of a wrong folder
    /// (SPEC §6.10).
    FirstRunConflicts {
        /// Conflicts the plan raises.
        conflicts: u64,
    },
    /// A first run would copy files both ways between two folders that
    /// have no file in common: two unrelated folders are about to be
    /// merged into each other (SPEC §6.10).
    UnrelatedFolders {
        /// Files the plan copies to the hub.
        to_hub: u64,
        /// Files the plan copies to the target.
        to_target: u64,
    },
    /// The sync changed and is flagged to show its plan (SPEC §6.18).
    NeedsPreview,
    /// The plan would delete or overwrite more than the sync's percentage
    /// of a side's files, and more than ten files.
    TooManyDeletes {
        /// The side.
        side: Side,
        /// Files the plan removes or overwrites there.
        removes: u64,
        /// Files the side has.
        files: u64,
        /// The sync's percentage.
        percent: u8,
    },
    /// A side that had files in the snapshot now lists as empty.
    EmptySide {
        /// The side.
        side: Side,
    },
    /// An identity marker is missing or wrong (SPEC §6.19).
    Identity {
        /// The side.
        side: Side,
    },
    /// The plan would not fit (SPEC §6.17).
    NoSpace {
        /// The side.
        side: Side,
        /// Bytes the side would receive.
        needed: u64,
        /// Bytes it reports free.
        available: u64,
    },
}

impl Guard {
    /// The most files a guard lets through without asking, whatever the
    /// percentage (SPEC §6.9).
    pub const FILE_LIMIT: u64 = 10;

    /// A stable code for the guard.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::FirstRun => "first_run",
            Self::FirstRunConflicts { .. } => "first_run_conflicts",
            Self::UnrelatedFolders { .. } => "unrelated_folders",
            Self::NeedsPreview => "needs_preview",
            Self::TooManyDeletes { .. } => "too_many_deletes",
            Self::EmptySide { .. } => "empty_side",
            Self::Identity { .. } => "identity",
            Self::NoSpace { .. } => "no_space",
        }
    }
}

/// A file a sync cannot handle (SPEC §6.5). It appears once in the sync's
/// Issues list, not in every run's report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanIssue {
    /// The path, as found.
    pub path: String,
    /// A stable reason code.
    pub code: String,
    /// The side it was found on, or could not go to.
    pub side: Option<Side>,
}

/// A content comparison the planner needs and does not have (SPEC §6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compare {
    /// The key.
    pub key: String,
    /// The hub's file.
    pub hub: Entry,
    /// The target's file.
    pub target: Entry,
}

/// The numbers of a plan, for the preview and the history line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanSummary {
    /// Files to copy to the target.
    pub copy_to_target: u64,
    /// Files to copy to the hub.
    pub copy_to_hub: u64,
    /// Bytes going to the target.
    pub bytes_to_target: u64,
    /// Bytes going to the hub.
    pub bytes_to_hub: u64,
    /// Files going to the target's trash, counting overwrites.
    pub removes_on_target: u64,
    /// Files going to the hub's trash, counting overwrites.
    pub removes_on_hub: u64,
    /// Renames to follow.
    pub renames: u64,
    /// Folders to create.
    pub create_dirs: u64,
    /// Folders to remove.
    pub remove_dirs: u64,
    /// Paths to record as already in sync.
    pub records: u64,
    /// Paths to stop tracking.
    pub forgets: u64,
    /// Conflicts.
    pub conflicts: u64,
    /// Conflicts left open for the user.
    pub open_conflicts: u64,
    /// Paths skipped.
    pub skips: u64,
    /// Files in scope on the hub.
    pub hub_files: u64,
    /// Files in scope on the target.
    pub target_files: u64,
    /// Items that change a store or the snapshot.
    pub changes: u64,
}

/// What a run of one pair would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The actions, in the order they are applied.
    pub items: Vec<PlanItem>,
    /// Snapshot changes that describe no action: folders present on both
    /// sides, rows for paths that became filtered or excluded. Applied
    /// when the plan is.
    pub bookkeeping: Vec<SnapshotChange>,
    /// Files the sync cannot handle.
    pub issues: Vec<PlanIssue>,
    /// The folders that are skipped by a `.syncignore`, on either side.
    /// One inside another skipped folder is not named.
    pub skipped: Vec<SkippedFolder>,
    /// The guards that tripped. Not empty means: ask first.
    pub guards: Vec<Guard>,
    /// Comparisons that would let the planner decide better. When this is
    /// not empty the caller makes them and plans again.
    pub wants_compare: Vec<Compare>,
    /// The plan resolves a conflict by renaming, and what follows can
    /// only be planned from the listing after it. The run plans the pair
    /// once more when this plan is applied.
    pub needs_follow_up: bool,
    /// Whether this was planned as a first run.
    pub first_run: bool,
    /// The numbers.
    pub summary: PlanSummary,
}

impl Plan {
    /// Whether applying the plan would change nothing (P3).
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.summary.changes == 0 && self.bookkeeping.is_empty()
    }
}

/// A file's details as the snapshot stores them.
#[must_use]
pub fn side_state(entry: &Entry) -> SideState {
    SideState {
        size: entry.size,
        modified: entry.modified.map(ferry_store::Timestamp::as_millis),
        version: entry.version.as_ref().map(|v| v.as_str().to_owned()),
        store_id: entry.store_id.as_ref().map(|id| id.as_str().to_owned()),
    }
}

/// The database's name for a hash algorithm.
#[must_use]
pub const fn hash_kind(algorithm: HashAlgorithm) -> &'static str {
    match algorithm {
        HashAlgorithm::Md5 => "md5",
        HashAlgorithm::Sha1 => "sha1",
        HashAlgorithm::Sha256 => "sha256",
        HashAlgorithm::Crc32c => "crc32c",
        _ => "other",
    }
}

/// A store's hash as the snapshot stores it.
#[must_use]
pub fn db_hash(hash: &ContentHash) -> ferry_db::ContentHash {
    ferry_db::ContentHash {
        kind: hash_kind(hash.algorithm).to_owned(),
        digest: hash.digest.to_vec(),
    }
}
