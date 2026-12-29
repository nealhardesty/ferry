//! What crosses the boundary about GitHub (SPEC §11.4).

use serde::Serialize;

use super::types::RepoDiffHunk;
use crate::git::types::RepoChangeKind;

/// One permission Ferry asks GitHub for, with the reason to show beside
/// it before the user is sent to GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct GitHubScope {
    /// GitHub's name for it.
    pub name: String,
    /// What it lets Ferry do and why Ferry needs it, in plain English.
    pub reason: String,
}

/// The ways to sign in to GitHub, and what each asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct GitHubSignInInfo {
    /// Whether signing in with a code is offered. False in a build made
    /// without a client ID: hide that way in; a token still works.
    pub code_available: bool,
    /// What signing in with a code asks GitHub for.
    pub scopes: Vec<GitHubScope>,
    /// What a pasted fine-grained token must allow.
    pub token_permissions: Vec<GitHubScope>,
    /// GitHub's page for making such a token.
    pub token_url: String,
    /// GitHub's page where the user can take the permission back.
    pub revoke_url: String,
}

/// One repository on GitHub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct GitHubRepository {
    /// `owner/name`.
    pub full_name: String,
    /// Its description.
    pub description: Option<String>,
    /// The address to clone.
    pub clone_url: String,
    /// Its page.
    pub web_url: String,
    /// Only people it is shared with can see it.
    pub is_private: bool,
    /// It is a copy of another repository.
    pub is_fork: bool,
    /// It is read-only.
    pub is_archived: bool,
    /// Whether the account may push to it.
    pub can_push: bool,
    /// The default branch.
    pub default_branch: String,
    /// Its size in bytes, roughly.
    pub size_bytes: u64,
    /// When it was last pushed to, in Unix milliseconds.
    pub pushed_ms: Option<i64>,
}

/// A page of repositories, last pushed first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct GitHubRepositoryPage {
    /// The repositories.
    pub repositories: Vec<GitHubRepository>,
    /// The number to ask for next. `None`: this is the end.
    pub next_page: Option<u32>,
}

/// Which pull requests to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestFilter {
    /// Open ones.
    Open,
    /// Closed and merged ones.
    Closed,
    /// All.
    All,
}

/// Where a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestState {
    /// Open.
    Open,
    /// Open, and marked as not ready.
    Draft,
    /// Merged.
    Merged,
    /// Closed without merging.
    Closed,
}

/// A pull request, as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequest {
    /// Its number.
    pub number: i64,
    /// Its title.
    pub title: String,
    /// Who opened it: a login.
    pub author: String,
    /// Where it stands.
    pub state: PullRequestState,
    /// The branch with the work. `owner:branch` when it is in a fork.
    pub head: String,
    /// The branch it is to go into.
    pub base: String,
    /// When it was opened, in Unix milliseconds.
    pub created_ms: i64,
    /// When it last changed.
    pub updated_ms: i64,
    /// Its page: where reviewing and merging happen.
    pub web_url: String,
}

/// A page of pull requests, last changed first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestPage {
    /// The pull requests.
    pub pull_requests: Vec<PullRequest>,
    /// The number to ask for next. `None`: this is the end.
    pub next_page: Option<u32>,
}

/// How a check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestCheckState {
    /// It has not finished.
    Running,
    /// It passed.
    Passed,
    /// It failed.
    Failed,
    /// It was skipped, canceled or has no opinion.
    Skipped,
}

/// One check on a pull request's last commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestCheck {
    /// Its name.
    pub name: String,
    /// How it stands.
    pub state: PullRequestCheckState,
    /// What it says in one line.
    pub summary: Option<String>,
    /// Its page.
    pub web_url: Option<String>,
}

/// A pull request read in full. Comments and files have calls of their
/// own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestDetail {
    /// What the list shows.
    pub pull_request: PullRequest,
    /// The description, in Markdown.
    pub body: String,
    /// How many commits.
    pub commits: u32,
    /// How many files it changes.
    pub changed_files: u32,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// Whether GitHub can merge it as it is. `None`: not worked out yet.
    pub mergeable: Option<bool>,
    /// The checks on its last commit.
    pub checks: Vec<PullRequestCheck>,
    /// The checks could not be read: a fine-grained token without the
    /// permission. The rest is complete.
    pub checks_unavailable: bool,
}

/// One comment on a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestComment {
    /// Its ID. Unique together with whether it has a `path`.
    pub id: i64,
    /// Who wrote it: a login.
    pub author: String,
    /// What it says, in Markdown.
    pub body: String,
    /// When, in Unix milliseconds.
    pub created_ms: i64,
    /// The file it is about, for a comment on the changes.
    pub path: Option<String>,
    /// The line in that file.
    pub line: Option<u32>,
    /// Its page.
    pub web_url: String,
}

/// The comments of a pull request, oldest first: those on the
/// conversation and those on the changes, in one list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestComments {
    /// The comments; the first 300 of each kind.
    pub comments: Vec<PullRequestComment>,
    /// There are more: open the page to read them.
    pub truncated: bool,
}

/// One file a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestFile {
    /// Its path.
    pub path: String,
    /// Where it was, for a rename.
    pub old_path: Option<String>,
    /// How it changed.
    pub kind: RepoChangeKind,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// The changes. Empty when `without_text`.
    pub hunks: Vec<RepoDiffHunk>,
    /// GitHub gave no text for it: not text, too large, or only renamed.
    pub without_text: bool,
}

/// A page of a pull request's files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestFilePage {
    /// The files.
    pub files: Vec<PullRequestFile>,
    /// The number to ask for next. `None`: this is the end.
    pub next_page: Option<u32>,
}

/// A pull request to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct PullRequestDraft {
    /// Its title.
    pub title: String,
    /// Its description, in Markdown.
    pub body: String,
    /// The branch with the work. It must have been pushed.
    pub head: String,
    /// The branch it is to go into.
    pub base: String,
    /// Mark it as not ready.
    pub draft: bool,
}
