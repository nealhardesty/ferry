//! Repositories (SPEC §11): the calls the apps make about git and GitHub.

mod client_id;
mod github_types;
mod types;

use std::sync::Arc;

pub use github_types::*;
pub use types::*;

use crate::accounts::AccountRecord;
use crate::core::Core;
use crate::error::{ErrorKind, FerryError};
use crate::job::job_handle;

job_handle!(
    /// A clone under way: [`Core::clone_repo`].
    RepoCloneRun => RepoRecord
);

job_handle!(
    /// A sync, fetch, pull, push or deepening under way.
    RepoRun => RepoRunReport
);

/// A sign-in with a code under way (SPEC §11.4).
#[derive(Debug, uniffi::Object)]
pub struct GitHubSignIn {
    code: String,
    url: String,
    expires_ms: i64,
}

#[uniffi::export]
impl GitHubSignIn {
    /// The code to type on GitHub's page, such as `WDJB-MJHT`.
    #[must_use]
    pub fn user_code(&self) -> String {
        self.code.clone()
    }

    /// The page to open.
    #[must_use]
    pub fn url(&self) -> String {
        self.url.clone()
    }

    /// When the code stops working, in Unix milliseconds.
    #[must_use]
    pub fn expires_ms(&self) -> i64 {
        self.expires_ms
    }

    /// Gives up. Nothing is kept.
    pub fn cancel(&self) {}

    /// Waits until the user has approved the code, and returns the
    /// account, which is then recorded.
    ///
    /// # Errors
    ///
    /// `Auth`, code `github.sign-in.denied` or `github.sign-in.expired`;
    /// `Cancelled`.
    pub async fn wait(&self) -> Result<AccountRecord, FerryError> {
        Err(not_yet())
    }
}

fn not_yet() -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "git.not-yet")
}

fn info() -> GitHubSignInInfo {
    client_id::sign_in_info(client_id::built_in())
}

/// Repositories.
#[uniffi::export]
impl Core {
    /// Every repository, by name. A short list: not paged.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repos(&self) -> Result<Vec<RepoRecord>, FerryError> {
        let _ = ();
        Err(not_yet())
    }

    /// One repository.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo(&self, id: i64) -> Result<RepoRecord, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// The repository that holds a folder, whichever location it is reached
    /// through, and the folder's path inside it. `None`: it is in none.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_at(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Option<RepoPlace>, FerryError> {
        let _ = (location_id, path);
        Err(not_yet())
    }

    /// Looks for working copies in a folder of a device location, four
    /// folders deep at most, for the user to choose from.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn find_repos(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Vec<FoundRepo>, FerryError> {
        let _ = (location_id, path);
        Err(not_yet())
    }

    /// Opens a working copy that is already there. Its files are not touched.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn add_repo(
        &self,
        location_id: i64,
        path: String,
        sign_in: RepoSignIn,
    ) -> Result<RepoRecord, FerryError> {
        let _ = (location_id, path, sign_in);
        Err(not_yet())
    }

    /// Begins a clone. Canceled or failed, it leaves nothing behind.
    /// Progress is [`Event::RepoProgress`](crate::Event::RepoProgress) with
    /// the run's `id()`.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn clone_repo(&self, request: RepoCloneRequest) -> Result<Arc<RepoCloneRun>, FerryError> {
        let _ = (request,);
        Err(not_yet())
    }

    /// Takes a repository out of Ferry. **No file is touched.** Its own token
    /// is deleted.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn remove_repo(&self, id: i64) -> Result<(), FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Changes a repository's name, auto-sync, identity and message template.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn update_repo(
        &self,
        id: i64,
        settings: RepoSettings,
    ) -> Result<RepoRecord, FerryError> {
        let _ = (id, settings);
        Err(not_yet())
    }

    /// Changes how a repository signs in.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn set_repo_sign_in(
        &self,
        id: i64,
        sign_in: RepoSignIn,
    ) -> Result<RepoRecord, FerryError> {
        let _ = (id, sign_in);
        Err(not_yet())
    }

    /// Trusts exactly this server certificate (64 hex digits), or with `None`
    /// the usual authorities again (SPEC §8.7).
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn set_repo_certificate(
        &self,
        id: i64,
        fingerprint: Option<String>,
    ) -> Result<RepoRecord, FerryError> {
        let _ = (id, fingerprint);
        Err(not_yet())
    }

    /// Changes the remote's address, or gives a repository its first one.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn set_repo_remote(&self, id: i64, url: String) -> Result<RepoRecord, FerryError> {
        let _ = (id, url);
        Err(not_yet())
    }

    /// Who commits in this repository are made as, and where that comes from.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_identity(&self, id: i64) -> Result<RepoIdentity, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Where a repository stands. Reads the device, never the network.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_status(&self, id: i64) -> Result<RepoStatus, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// The files that differ from the last commit, by path.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_changes(
        &self,
        id: i64,
        offset: u32,
        limit: u32,
    ) -> Result<RepoChangePage, FerryError> {
        let _ = (id, offset, limit);
        Err(not_yet())
    }

    /// What Browse shows for a folder: the branch and the items' git marks.
    /// `None`: the folder is in no repository.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_marks(
        &self,
        location_id: i64,
        path: String,
    ) -> Result<Option<RepoFolderMarks>, FerryError> {
        let _ = (location_id, path);
        Err(not_yet())
    }

    /// Stages files, or everything below folders. An empty list: all.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_stage(&self, id: i64, paths: Vec<String>) -> Result<(), FerryError> {
        let _ = (id, paths);
        Err(not_yet())
    }

    /// Unstages files, or everything below folders. An empty list: all. The
    /// files themselves are not touched.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_unstage(&self, id: i64, paths: Vec<String>) -> Result<(), FerryError> {
        let _ = (id, paths);
        Err(not_yet())
    }

    /// What [`repo_discard`](Self::repo_discard) would lose. Say it, then ask.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_discard_preview(
        &self,
        id: i64,
        paths: Vec<String>,
    ) -> Result<RepoDiscardPreview, FerryError> {
        let _ = (id, paths);
        Err(not_yet())
    }

    /// Puts files back as the last commit has them, and removes new ones.
    /// What is discarded is kept in the repository first, for the number of
    /// days Settings gives a trash, and
    /// [`repo_restore_discarded`](Self::repo_restore_discarded) brings it
    /// back. `None`: nothing needed keeping. An empty list is refused with
    /// `git.discard.nothing`.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_discard(
        &self,
        id: i64,
        paths: Vec<String>,
    ) -> Result<Option<RepoDiscarded>, FerryError> {
        let _ = (id, paths);
        Err(not_yet())
    }

    /// What was discarded and is still kept, newest first.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_discarded(&self, id: i64) -> Result<Vec<RepoDiscarded>, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Puts discarded versions back, and returns the files written. Where a
    /// file has changed since, its present version is kept as discarded
    /// first, so nothing is lost either way.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_restore_discarded(
        &self,
        id: i64,
        discarded: String,
    ) -> Result<Vec<String>, FerryError> {
        let _ = (id, discarded);
        Err(not_yet())
    }

    /// Commits what is staged. Refused with `git.commit.nothing` when
    /// nothing is, and with `git.identity.missing` when no author is known.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_commit(&self, id: i64, message: String) -> Result<RepoCommit, FerryError> {
        let _ = (id, message);
        Err(not_yet())
    }

    /// A page of history, newest first.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_history(
        &self,
        id: i64,
        request: RepoHistoryRequest,
    ) -> Result<RepoHistoryPage, FerryError> {
        let _ = (id, request);
        Err(not_yet())
    }

    /// The files that differ between two versions, with counts of lines.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_diff_files(
        &self,
        id: i64,
        scope: RepoDiffScope,
    ) -> Result<RepoDiffFiles, FerryError> {
        let _ = (id, scope);
        Err(not_yet())
    }

    /// The difference in one file, with `context` unchanged lines around
    /// each change.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_file_diff(
        &self,
        id: i64,
        scope: RepoDiffScope,
        path: String,
        context: u32,
    ) -> Result<RepoFileDiff, FerryError> {
        let _ = (id, scope, path, context);
        Err(not_yet())
    }

    /// The branches: the current one, local ones, then those only the remote
    /// has, as last fetched.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_branches(
        &self,
        id: i64,
        offset: u32,
        limit: u32,
    ) -> Result<RepoBranchPage, FerryError> {
        let _ = (id, offset, limit);
        Err(not_yet())
    }

    /// Makes a branch where `from` is (a branch or a commit; `None`: where
    /// the current one is), and switches to it when asked.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_create_branch(
        &self,
        id: i64,
        name: String,
        from: Option<String>,
        switch_to: bool,
    ) -> Result<(), FerryError> {
        let _ = (id, name, from, switch_to);
        Err(not_yet())
    }

    /// Switches to a branch, taking uncommitted changes along. Refused with
    /// `git.switch.changes`, and nothing touched, when a changed or unknown
    /// file is in the way; the error names the first.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_switch_branch(&self, id: i64, name: String) -> Result<(), FerryError> {
        let _ = (id, name);
        Err(not_yet())
    }

    /// The Sync button (SPEC §11.2): fetch, commit what changed, bring the
    /// two sides together, push. Never a force push. `message` replaces the
    /// template for this once.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_sync(&self, id: i64, message: Option<String>) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id, message);
        Err(not_yet())
    }

    /// Asks the remote what is new. Changes no branch and no file.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_fetch(&self, id: i64) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Fetches and brings the branch up to date. Refused with
    /// `git.pull.changes` while a changed file is in the way.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_pull(&self, id: i64, mode: RepoPullMode) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id, mode);
        Err(not_yet())
    }

    /// Sends the branch's commits; the first time, the branch is made on
    /// the remote and followed from then on. Refused with `git.push.behind`
    /// when the remote has commits the branch does not.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_push(&self, id: i64) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Gets this many older commits of a shallow clone; `None`: all.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_deepen(&self, id: i64, commits: Option<u32>) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id, commits);
        Err(not_yet())
    }

    /// The exit from a conflict (SPEC §11.2): the work goes to a new branch,
    /// which is pushed and checked out, and the branch it was on follows the
    /// remote again. `None`: a name is made from the device and the date.
    /// Then offer [`repo_open_pull_request`](Self::repo_open_pull_request)
    /// when the report says it can.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_push_to_new_branch(
        &self,
        id: i64,
        name: Option<String>,
    ) -> Result<Arc<RepoRun>, FerryError> {
        let _ = (id, name);
        Err(not_yet())
    }
}

/// GitHub.
#[uniffi::export]
impl Core {
    /// The ways to sign in, and what each asks for and why.
    #[must_use]
    pub fn github_sign_in_info(&self) -> GitHubSignInInfo {
        info()
    }

    /// Asks GitHub for a code. Show it with its address, then `wait`.
    /// `Unsupported`, code `github.client.missing`, in a build without a
    /// client ID.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn github_begin_sign_in(&self) -> Result<Arc<GitHubSignIn>, FerryError> {
        let _ = ();
        Err(not_yet())
    }

    /// Signs in with a pasted token, after asking GitHub whose it is. The
    /// same person signing in again replaces the token they had.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn github_sign_in_with_token(
        &self,
        token: String,
    ) -> Result<AccountRecord, FerryError> {
        let _ = (token,);
        Err(not_yet())
    }

    /// The account's repositories, last pushed first; with `query`, those
    /// whose name holds it. Pages count from 1.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn github_repositories(
        &self,
        account_id: i64,
        query: Option<String>,
        page: u32,
    ) -> Result<GitHubRepositoryPage, FerryError> {
        let _ = (account_id, query, page);
        Err(not_yet())
    }

    /// A repository's pull requests, last changed first. Pages count from 1.
    /// `Unsupported`, code `github.not-github`, for a remote elsewhere.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_requests(
        &self,
        id: i64,
        filter: PullRequestFilter,
        page: u32,
    ) -> Result<PullRequestPage, FerryError> {
        let _ = (id, filter, page);
        Err(not_yet())
    }

    /// One pull request with its description and checks.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_request(
        &self,
        id: i64,
        number: i64,
    ) -> Result<PullRequestDetail, FerryError> {
        let _ = (id, number);
        Err(not_yet())
    }

    /// Its comments, oldest first.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_request_comments(
        &self,
        id: i64,
        number: i64,
    ) -> Result<PullRequestComments, FerryError> {
        let _ = (id, number);
        Err(not_yet())
    }

    /// The files it changes. Pages count from 1.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_request_files(
        &self,
        id: i64,
        number: i64,
        page: u32,
    ) -> Result<PullRequestFilePage, FerryError> {
        let _ = (id, number, page);
        Err(not_yet())
    }

    /// A filled-in form for a pull request from the current branch: the last
    /// commit's message, into the remote's default branch.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_request_draft(&self, id: i64) -> Result<PullRequestDraft, FerryError> {
        let _ = (id,);
        Err(not_yet())
    }

    /// Opens a pull request.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_open_pull_request(
        &self,
        id: i64,
        draft: PullRequestDraft,
    ) -> Result<PullRequest, FerryError> {
        let _ = (id, draft);
        Err(not_yet())
    }
}
