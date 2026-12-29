//! What crosses the boundary about repositories (SPEC §11.1 to §11.3).
//!
//! Plain values. How each is made is in the modules beside this one.

use std::fmt;

use serde::Serialize;

use crate::compare::{CompareStatus, DiffLine};

/// How a repository signs in to its remote. Tokens go to the app's secret
/// store and are never returned.
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RepoSignIn {
    /// Without signing in: a repository anyone may read.
    None,
    /// With a GitHub account of [`Core::accounts`](crate::Core::accounts).
    /// Its token is sent to `github.com` and to nothing else.
    Account {
        /// The account.
        account_id: i64,
    },
    /// With a user name and a token or password, for any host.
    Token {
        /// The user name. Many hosts take any name beside a token.
        user_name: String,
        /// The token.
        token: String,
    },
}

impl fmt::Debug for RepoSignIn {
    /// Never prints the token.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Account { account_id } => write!(f, "Account({account_id})"),
            Self::Token { user_name, .. } => write!(f, "Token({user_name}, ***)"),
        }
    }
}

/// When a repository syncs by itself (SPEC §11.3). Off by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoAutoSync {
    /// Only when the Sync button is pressed.
    Off,
    /// Once files saved in Ferry have been quiet for this long.
    OnChange {
        /// Seconds; 5 to 3600. Thirty is a good choice: each sync that
        /// finds a change is a commit.
        delay_secs: u32,
    },
    /// Every so many minutes; fifteen at the least.
    Every {
        /// The interval.
        minutes: u32,
    },
    /// Once a day, at a local time.
    Daily {
        /// The hour, 0 to 23.
        hour: u8,
        /// The minute.
        minute: u8,
    },
}

/// A repository Ferry knows: a location with git's side of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoRecord {
    /// Its ID.
    pub id: i64,
    /// The working copy, as a location: Browse, the editor and a sync use
    /// it like any other.
    pub location_id: i64,
    /// Its name.
    pub name: String,
    /// The working copy's folder on the device.
    pub path: String,
    /// The remote's address, never with a user name or token in it.
    /// `None` for a repository with no remote: Sync refuses it with
    /// `git.remote.missing`.
    pub remote_url: Option<String>,
    /// `owner/name` when the remote is on GitHub: pull requests are
    /// offered then, and only then.
    pub github_name: Option<String>,
    /// The page to open in a browser, on GitHub.
    pub web_url: Option<String>,
    /// The branch checked out, or the short ID of a commit when none is.
    pub branch: String,
    /// The GitHub account it signs in with.
    pub account_id: Option<i64>,
    /// The user name it signs in with, when it has a token of its own.
    pub user_name: Option<String>,
    /// Whether a token of its own is stored.
    pub has_token: bool,
    /// The certificate it trusts, as 64 hex digits, for a server with one
    /// of its own (SPEC §8.7).
    pub pinned_certificate: Option<String>,
    /// When it syncs by itself.
    pub auto_sync: RepoAutoSync,
    /// The author's name for this repository. `None`: as in Settings.
    pub author_name: Option<String>,
    /// The author's address for this repository. `None`: as in Settings.
    pub author_email: Option<String>,
    /// The commit message template. `None`: as in Settings.
    pub commit_message: Option<String>,
    /// Why it needs a person, as a code: `git.conflict`,
    /// `git.remote.rewritten`, `git.state.rebase`, `store.auth`, … Set by
    /// a sync that ended so, cleared by the next one that does not.
    pub attention: Option<String>,
    /// When it last synced, in Unix milliseconds.
    pub last_sync_ms: Option<i64>,
    /// How that went: `done`, `up_to_date`, or the code of what stopped it.
    pub last_result: Option<String>,
    /// When it was added.
    pub created_ms: i64,
}

/// What a repository can be asked to change about itself.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RepoSettings {
    /// Its name.
    pub name: String,
    /// When it syncs by itself.
    pub auto_sync: RepoAutoSync,
    /// The author's name here. `None`: as in Settings.
    pub author_name: Option<String>,
    /// The author's address here. `None`: as in Settings.
    pub author_email: Option<String>,
    /// The commit message template here. `None`: as in Settings.
    /// `{device}`, `{count}`, `{date}` and `{branch}` are filled in.
    pub commit_message: Option<String>,
}

/// Who commits are made as.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoIdentity {
    /// The author's name. `None`: none is known, and a commit is refused
    /// with `git.identity.missing` until one is.
    pub name: Option<String>,
    /// The author's address. `None` as for the name.
    pub email: Option<String>,
    /// Where the name came from.
    pub name_from: RepoIdentitySource,
    /// Where the address came from.
    pub email_from: RepoIdentitySource,
}

/// Where a part of an identity came from, in the order they are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoIdentitySource {
    /// This repository's own setting.
    Repository,
    /// Settings.
    Settings,
    /// The GitHub account: its name, and its no-reply address.
    GitHub,
    /// Nowhere.
    Missing,
}

/// A folder of a location seen as part of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoPlace {
    /// The repository.
    pub repo_id: i64,
    /// The folder inside it; empty for its top.
    pub path: String,
}

/// A working copy found in a location that Ferry does not know yet, or
/// does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundRepo {
    /// The location it was looked for in.
    pub location_id: i64,
    /// Its folder in that location.
    pub path: String,
    /// The repository, when it was added before.
    pub repo_id: Option<i64>,
    /// The branch checked out.
    pub branch: Option<String>,
    /// The remote's address, without any user name or token.
    pub remote_url: Option<String>,
    /// Why it cannot be added, as a code: `git.remote.ssh`,
    /// `git.open.unsupported`. `None`: it can.
    pub blocked: Option<String>,
}

/// A repository to clone.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RepoCloneRequest {
    /// The address, `https://…`.
    pub url: String,
    /// How to sign in.
    pub sign_in: RepoSignIn,
    /// The folder's name. `None`: from the address.
    #[uniffi(default = None)]
    pub name: Option<String>,
    /// The device location to clone into. `None`: `Repositories` in
    /// Ferry's visible storage.
    #[uniffi(default = None)]
    pub location_id: Option<i64>,
    /// The folder in that location the new folder is made in.
    #[uniffi(default = "")]
    pub parent_path: String,
    /// The branch. `None`: the remote's own default.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    /// Only this many of the latest commits, for a large repository.
    /// `None`: all. [`Core::repo_deepen`](crate::Core::repo_deepen) gets
    /// more later.
    #[uniffi(default = None)]
    pub depth: Option<u32>,
    /// The certificate to trust, as 64 hex digits, after the user accepted
    /// it: the answer to `store.tls.untrusted` (SPEC §8.7).
    #[uniffi(default = None)]
    pub pinned_certificate: Option<String>,
}

/// What a run on a repository is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoPhase {
    /// Waiting for something else that is using the repository.
    Waiting,
    /// Talking to the server.
    Connecting,
    /// Receiving commits and files.
    Receiving,
    /// Checking what was received.
    Resolving,
    /// Committing changed files.
    Committing,
    /// Putting local commits on top of the remote's.
    Rebasing,
    /// Writing files into the working copy.
    WritingFiles,
    /// Sending commits.
    Sending,
}

/// How far a run on a repository has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoProgress {
    /// What it is doing.
    pub phase: RepoPhase,
    /// Of [`total`](Self::total), how many are done: objects while
    /// receiving, resolving and sending, files while writing.
    pub done: u64,
    /// How many there are. 0: not known.
    pub total: u64,
    /// Bytes received or sent in this phase.
    pub bytes: u64,
}

/// Which kind of run a [`RepoRunReport`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoRunKind {
    /// The Sync button.
    Sync,
    /// Fetch alone.
    Fetch,
    /// Fetch, then bring the branch up to date.
    Pull,
    /// Send commits.
    Push,
    /// Get older history of a shallow clone.
    Deepen,
    /// The exit from a conflict.
    PushToNewBranch,
}

/// How a run on a repository ended. A run that could not be carried out
/// (no network, sign-in refused, an odd state) is an error, not one of
/// these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoRunResult {
    /// Something was done; the counts say what.
    Done,
    /// There was nothing to do.
    UpToDate,
    /// Both sides have new commits that do not fit together. Nothing was
    /// pushed; the local commits and every file are as they were before
    /// the attempt. `conflict_reason` and `conflict_files` say why.
    Conflict,
}

/// What a run on a repository came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoRunReport {
    /// The repository.
    pub repo_id: i64,
    /// Which run.
    pub kind: RepoRunKind,
    /// How it ended.
    pub result: RepoRunResult,
    /// The branch it was about.
    pub branch: String,
    /// The commit it made of changed files, if it made one.
    pub committed: Option<String>,
    /// How many files that commit changed.
    pub committed_files: u32,
    /// Commits that came from the remote.
    pub pulled: u32,
    /// Commits that went to it.
    pub pushed: u32,
    /// Whether local commits were put on top of the remote's.
    pub rebased: bool,
    /// Bytes received.
    pub received_bytes: u64,
    /// For [`RepoRunResult::Conflict`], why, as a code: `git.conflict`
    /// (the files below were changed on both sides), `git.conflict.merges`
    /// (a local commit joins two lines of work and cannot be moved),
    /// `git.remote.rewritten` (the history on the server was replaced).
    pub conflict_reason: Option<String>,
    /// The files that were changed on both sides.
    pub conflict_files: Vec<String>,
    /// Whether the exit can also open a pull request: the remote is on
    /// GitHub.
    pub can_open_pull_request: bool,
    /// Where to look at the new branch in a browser, on GitHub, after
    /// [`RepoRunKind::PushToNewBranch`].
    pub web_url: Option<String>,
}

/// What a working copy is in the middle of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoSituation {
    /// Nothing: on a branch, as usual.
    Normal,
    /// A new repository with no commit yet.
    NoCommits,
    /// On a commit and not on a branch.
    Detached,
    /// A merge another tool left unfinished.
    Merge,
    /// A rebase another tool left unfinished.
    Rebase,
    /// Something else another tool left unfinished: a cherry-pick, a
    /// revert, a bisect.
    Other,
}

/// Where a repository stands, read from the device alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoStatus {
    /// The repository.
    pub repo_id: i64,
    /// What it is in the middle of.
    pub situation: RepoSituation,
    /// The branch. `None` when detached.
    pub branch: Option<String>,
    /// The commit checked out.
    pub head: Option<String>,
    /// The remote's branch it follows, such as `origin/main`. `None`: the
    /// branch has not been pushed yet.
    pub upstream: Option<String>,
    /// Local commits the remote did not have when it was last asked.
    pub ahead: u32,
    /// The remote's commits not in the branch yet, as last fetched.
    pub behind: u32,
    /// Files that differ from the last commit, each counted once.
    pub changed: u32,
    /// Of those, the ones with something staged.
    pub staged: u32,
    /// Of those, the new ones git does not know yet.
    pub new_files: u32,
    /// Of those, the ones in conflict.
    pub conflicted: u32,
    /// Whether it is a shallow clone: older history was left out.
    pub shallow: bool,
    /// Why Sync would refuse, as a code. `None`: it can be pressed.
    pub blocked: Option<String>,
    /// Whether a run is under way.
    pub running: bool,
    /// Files another app saved while Ferry was changing the folder, given
    /// back and not read about yet: say so (SPEC §11.2) until
    /// [`repo_given_back_seen`](crate::Core::repo_given_back_seen).
    #[uniffi(default = [])]
    pub given_back: Vec<RepoGivenBack>,
}

/// A file another app saved while Ferry was changing the folder. Nothing of
/// it was lost. The time tells two of the same path apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoGivenBack {
    /// Its path in the repository. Empty: an earlier Ferry left it and did
    /// not keep its name.
    pub path: String,
    /// Where that version is now: the same path, or beside it because a newer
    /// file was there already.
    pub now_at: String,
    /// When, in milliseconds since 1970.
    pub at_ms: i64,
}

/// How a file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoChangeKind {
    /// It is new.
    Added,
    /// Its content or mode changed.
    Modified,
    /// It is gone.
    Deleted,
    /// It moved from `old_path`.
    Renamed,
    /// It became another kind of thing, such as a link.
    TypeChanged,
    /// Both sides changed it, and another tool left it so.
    Conflicted,
}

/// One file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoChange {
    /// Its path in the repository.
    pub path: String,
    /// Where it was, for a staged rename.
    pub old_path: Option<String>,
    /// What is staged about it: between the last commit and the index.
    pub staged: Option<RepoChangeKind>,
    /// What is not staged: between the index and the file.
    pub unstaged: Option<RepoChangeKind>,
    /// It is new and git does not know it yet.
    pub untracked: bool,
}

/// A page of changed files, by path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoChangePage {
    /// The files.
    pub changes: Vec<RepoChange>,
    /// How many there are in all.
    pub total: u32,
}

/// The git mark of a file or folder in Browse. Drawn in the slot of the
/// sync mark (SPEC §17.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoMark {
    /// Changed since the last commit; for a folder, something in it is.
    Changed,
    /// New; for a folder, everything in it is.
    New,
    /// In conflict; for a folder, something in it is.
    Conflicted,
}

/// One marked item of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoItemMark {
    /// Its name in the folder.
    pub name: String,
    /// The mark.
    pub mark: RepoMark,
}

/// What Browse shows about a folder of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoFolderMarks {
    /// The repository.
    pub repo_id: i64,
    /// The folder inside it.
    pub path: String,
    /// The branch, for the title bar.
    pub branch: String,
    /// The items that carry a mark. An item that is not here has none.
    pub marks: Vec<RepoItemMark>,
}

/// What discarding files would lose: say it before asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoDiscardPreview {
    /// Files that go back to the last commit, losing their edits.
    pub changed: Vec<String>,
    /// New files that are removed.
    pub new_files: Vec<String>,
    /// Deleted files that come back. Nothing is lost by these.
    pub restored: Vec<String>,
    /// How many days the discarded versions are kept.
    pub kept_days: u32,
}

/// Versions of files that were discarded, kept so they can come back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoDiscarded {
    /// Its ID.
    pub id: String,
    /// When, in Unix milliseconds.
    pub discarded_ms: i64,
    /// The files kept in it.
    pub files: Vec<String>,
}

/// A commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoCommit {
    /// Its ID, 40 hex digits (64 in a SHA-256 repository).
    pub id: String,
    /// The first line of its message.
    pub summary: String,
    /// The rest of its message.
    pub body: String,
    /// Who wrote it.
    pub author_name: String,
    /// Their address.
    pub author_email: String,
    /// When it was written, in Unix milliseconds.
    pub authored_ms: i64,
    /// Who committed it, when that is someone else.
    pub committer_name: String,
    /// When it was committed, in Unix milliseconds.
    pub committed_ms: i64,
    /// The commits it follows: two or more for a merge.
    pub parents: Vec<String>,
    /// Whether the remote had it when it was last asked.
    pub pushed: bool,
}

/// What part of the history to read.
#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct RepoHistoryRequest {
    /// Where to start: a branch or a commit. `None`: what is checked out.
    #[uniffi(default = None)]
    pub start: Option<String>,
    /// Only commits that changed this file or folder.
    #[uniffi(default = None)]
    pub path: Option<String>,
    /// `next` of the page before.
    #[uniffi(default = None)]
    pub after: Option<String>,
    /// How many at most; 1 to 200.
    #[uniffi(default = 50)]
    pub limit: u32,
}

/// A page of history, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoHistoryPage {
    /// The commits. With `path` a page can hold fewer than asked for, or
    /// none, and still have a `next`.
    pub commits: Vec<RepoCommit>,
    /// For the next page. `None`: this is the end.
    pub next: Option<String>,
    /// The end is where a shallow clone was cut off, not the beginning of
    /// the repository.
    pub cut_off: bool,
}

/// Which two versions a difference is between.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RepoDiffScope {
    /// The last commit and the files as they are.
    WorkingCopy,
    /// The last commit and what is staged.
    Staged,
    /// What is staged and the files as they are.
    Unstaged,
    /// A commit and the one before it.
    Commit {
        /// The commit.
        id: String,
    },
}

/// One file of a difference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoDiffFile {
    /// Its path.
    pub path: String,
    /// Where it was before, for a rename.
    pub old_path: Option<String>,
    /// How it changed.
    pub kind: RepoChangeKind,
    /// Lines added. `None`: not counted (not text, or too large).
    pub added: Option<u32>,
    /// Lines removed.
    pub removed: Option<u32>,
}

/// The files of a difference, by path. Not paged: capped at 3,000 files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoDiffFiles {
    /// The files.
    pub files: Vec<RepoDiffFile>,
    /// How many there are in all; more than `files` when it was cut.
    pub total: u32,
}

/// A run of changed lines with the unchanged lines around it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoDiffHunk {
    /// The first line on the old side, from 1; 0 when it holds none.
    pub left_start: u32,
    /// How many old lines it holds.
    pub left_count: u32,
    /// The first line on the new side.
    pub right_start: u32,
    /// How many new lines it holds.
    pub right_count: u32,
    /// The function or heading it is in, when git knows.
    pub heading: Option<String>,
    /// The lines, in order.
    pub lines: Vec<DiffLine>,
}

/// The difference in one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoFileDiff {
    /// The file.
    pub path: String,
    /// `Different` with hunks, or why there are none: `Same`, `TooLarge`
    /// (over 1 MB), `NotText`.
    pub status: CompareStatus,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// The hunks were cut at 20,000 lines.
    pub truncated: bool,
    /// The changes, in order.
    pub hunks: Vec<RepoDiffHunk>,
}

/// A branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoBranch {
    /// Its name; a remote one without the remote's name in front.
    pub name: String,
    /// It exists on the remote only, as last fetched. Switching to it
    /// makes a local one that follows it.
    pub is_remote: bool,
    /// It is checked out.
    pub is_current: bool,
    /// The remote's branch it follows.
    pub upstream: Option<String>,
    /// Local commits the remote does not have.
    pub ahead: u32,
    /// The remote's commits it does not have.
    pub behind: u32,
    /// Its last commit.
    pub commit: String,
    /// That commit's first line.
    pub summary: String,
    /// When that was committed, in Unix milliseconds.
    pub committed_ms: i64,
}

/// A page of branches: the current one, then local ones, then those only
/// the remote has, each by last commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RepoBranchPage {
    /// The branches.
    pub branches: Vec<RepoBranch>,
    /// How many there are in all.
    pub total: u32,
}

/// What to do with a branch and its remote when both have new commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum RepoPullMode {
    /// Only move forward; refuse with `git.pull.diverged` when both sides
    /// have new commits.
    FastForward,
    /// Put the local commits on top of the remote's.
    Rebase,
}
