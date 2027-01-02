//! Repositories (SPEC §11): the calls the apps make about git and GitHub.

mod calls;
mod client_id;
mod clones;
mod convert;
mod github_calls;
mod github_types;
mod run;
mod state;
#[cfg(test)]
mod tests;
mod types;

use std::sync::Arc;

pub use github_types::*;
pub use types::*;

pub(crate) use run::{is_clone_name, valid_pin};

use calls::{count, page_of};
use ferry_db::{AutoSync, keys};
use ferry_engine::trigger::Trigger;
use ferry_git::Repo;
use run::Work;

use crate::accounts::AccountRecord;
use crate::convert::{joined, now_ms};
use crate::core::Core;
use crate::error::FerryError;
use crate::job::job_handle;
use crate::runtime;
use crate::syncs::SyncTrigger;

pub(crate) use state::State;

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
    waiting: github_calls::Waiting,
}

#[uniffi::export]
impl GitHubSignIn {
    /// The code to type on GitHub's page, such as `WDJB-MJHT`.
    #[must_use]
    pub fn user_code(&self) -> String {
        self.waiting.code.user_code.clone()
    }

    /// The page to open.
    #[must_use]
    pub fn url(&self) -> String {
        self.waiting.code.verification_url.clone()
    }

    /// When the code stops working, in Unix milliseconds.
    #[must_use]
    pub fn expires_ms(&self) -> i64 {
        self.waiting.expires_ms
    }

    /// Gives up. Nothing is kept.
    pub fn cancel(&self) {
        self.waiting.cancel.cancel();
    }

    /// Waits until the user has approved the code, and returns the
    /// account, which is then recorded.
    ///
    /// # Errors
    ///
    /// `Auth`, code `github.sign-in.denied` or `github.sign-in.expired`;
    /// `Cancelled`.
    pub async fn wait(self: Arc<Self>) -> Result<AccountRecord, FerryError> {
        runtime::run(async move { self.waiting.finish().await }).await
    }
}

fn info() -> GitHubSignInInfo {
    client_id::sign_in_info(client_id::built_in())
}

/// What only Ferry on a computer needs (SPEC §28.7). Not exported.
impl Core {
    /// What to call this computer in a commit's message, unless a setting
    /// says something else.
    #[doc(hidden)]
    pub fn call_this_computer(&self, name: &str) {
        *state::locked(&self.shared.git.called) = Some(name.to_owned());
    }

    /// When a repository syncs by itself.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    #[doc(hidden)]
    pub fn repo_when(&self, id: i64) -> Result<Vec<SyncTrigger>, FerryError> {
        let repo = self.shared.repo_row(id)?;
        let triggers = crate::core::Shared::repo_triggers(&repo);
        Ok(triggers.into_iter().map(Into::into).collect())
    }

    /// Has a repository sync by itself at these times. None: only when
    /// somebody says so.
    ///
    /// # Errors
    ///
    /// `NotFound`, or when it cannot be kept.
    #[doc(hidden)]
    pub fn set_repo_when(&self, id: i64, when: Vec<SyncTrigger>) -> Result<(), FerryError> {
        let when: Vec<Trigger> = when.into_iter().map(Into::into).collect();
        let on_change = |trigger: &Trigger| matches!(trigger, Trigger::OnChange { .. });
        let by_time = |trigger: &Trigger| matches!(trigger, Trigger::Scheduled(_));
        self.shared.edit_repo(id, |repo| {
            repo.auto_sync = if when.iter().any(by_time) {
                AutoSync::Scheduled
            } else if when.iter().any(on_change) {
                AutoSync::OnChange
            } else {
                AutoSync::Off
            };
            repo.schedule = (!when.is_empty())
                .then(|| serde_json::to_value(&when))
                .transpose()
                .map_err(|error| FerryError::internal("git.internal", error))?;
            Ok(())
        })?;
        Ok(())
    }

    /// Starts the repositories that are owed a run. With `look`, each that
    /// syncs on a change is looked into for one that nobody told of. How
    /// many were started.
    ///
    /// # Errors
    ///
    /// When the core has stopped.
    #[doc(hidden)]
    pub async fn start_due_repos(&self, look: bool) -> Result<usize, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let due = shared.due_repos_of(false, look).await;
            for id in &due {
                // One that somebody removed just now.
                let _ = shared.start_repo_run(*id, Work::Sync { message: None }, true);
            }
            Ok(due.len())
        })
        .await
    }

    /// When the next repository wants to be looked at, in Unix milliseconds.
    #[doc(hidden)]
    #[must_use]
    pub fn next_repo_look(&self) -> Option<i64> {
        self.shared.next_repo_wake()
    }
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let reading = Arc::clone(&shared);
            joined(
                tokio::task::spawn_blocking(move || {
                    let mut repos = Vec::new();
                    for repo in reading.db.repos()? {
                        repos.push(reading.repo_record(&repo)?);
                    }
                    repos.sort_by_key(|repo| repo.name.to_lowercase());
                    Ok(repos)
                })
                .await,
            )
        })
        .await
    }

    /// One repository.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo(&self, id: i64) -> Result<RepoRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            joined(
                tokio::task::spawn_blocking(move || shared.repo_record(&shared.repo_row(id)?))
                    .await,
            )
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.repo_holding(location_id, &path) }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.find_repos(location_id, path).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.add_repo(location_id, &path, &sign_in).await }).await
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
        self.shared.start_clone(request)
    }

    /// Takes a repository out of Ferry. **No file is touched.** Its own token
    /// is deleted.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn remove_repo(&self, id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.remove_repo(id).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.update_repo(id, settings) }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_repo_sign_in(id, &sign_in).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            if let Some(pin) = &fingerprint {
                run::valid_pin(pin)?;
            }
            shared.edit_repo(id, |spec| {
                spec.pinned_certificate = fingerprint;
                Ok(())
            })
        })
        .await
    }

    /// Changes the remote's address, or gives a repository its first one.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn set_repo_remote(&self, id: i64, url: String) -> Result<RepoRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.set_repo_remote(id, &url).await }).await
    }

    /// Who commits in this repository are made as, and where that comes from.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_identity(&self, id: i64) -> Result<RepoIdentity, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.identity_of(&shared.repo_row(id)?) }).await
    }

    /// Where a repository stands. Reads the device, never the network.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_status(&self, id: i64) -> Result<RepoStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.repo_status(id).await }).await
    }

    /// The person has read about files that were given back: those that were
    /// shown, as `RepoStatus.given_back` had them. One that came since is
    /// still said, also one of the same path.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, `git.busy` while a run is
    /// under way, and the codes of `docs/handoff/git-api.md`.
    pub async fn repo_given_back_seen(
        &self,
        id: i64,
        files: Vec<RepoGivenBack>,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        let files: Vec<_> = files.into_iter().map(Into::into).collect();
        runtime::run(async move {
            shared
                .hold_repo(
                    id,
                    Repo::hold,
                    move |repo| Ok(repo.given_back_seen(&files)?),
                )
                .await
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.files_are_remembered(id).await;
            let all = shared.look_at_repo(id, |repo| Ok(repo.changes()?)).await?;
            Ok(RepoChangePage {
                total: count(all.len()),
                changes: page_of(all, offset, limit),
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let Some(place) = shared.repo_holding(location_id, &path)? else {
                return Ok(None);
            };
            let folder = place.path.clone();
            let began = std::time::Instant::now();
            let (branch, marks) = shared
                .look_at_repo(place.repo_id, move |repo| {
                    Ok((repo.branch_or_commit(), repo.marks(&folder)?))
                })
                .await?;
            shared.remember_files(place.repo_id, began.elapsed());
            Ok(Some(RepoFolderMarks {
                repo_id: place.repo_id,
                path: place.path,
                branch,
                marks: marks
                    .into_iter()
                    .map(|(name, mark)| RepoItemMark {
                        name,
                        mark: mark.into(),
                    })
                    .collect(),
            }))
        })
        .await
    }

    /// Stages files, or everything below folders. An empty list: all.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_stage(&self, id: i64, paths: Vec<String>) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .change_repo(id, move |repo| Ok(repo.stage(&paths)?))
                .await
        })
        .await
    }

    /// Unstages files, or everything below folders. An empty list: all. The
    /// files themselves are not touched.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_unstage(&self, id: i64, paths: Vec<String>) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .change_repo(id, move |repo| Ok(repo.unstage(&paths)?))
                .await
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let preview = shared
                .look_at_repo(id, move |repo| Ok(repo.discard_preview(&paths)?))
                .await?;
            Ok(RepoDiscardPreview {
                changed: preview.changed,
                new_files: preview.new_files,
                restored: preview.restored,
                kept_days: shared.db.setting(&keys::SYNC_TRASH_DAYS)?,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .change_repo(id, move |repo| {
                    Ok((repo.discard(&paths, now_ms())?, repo.still_staged()))
                })
                .await;
            shared.repo_wrote(id);
            let (kept, still_staged) = done?;
            if let Some(error) = still_staged {
                let code = error.code().unwrap_or_default();
                let line = format!("repository {id}: discarded, and still staged: {code}");
                crate::log::warn(&shared, "git", &line);
            }
            Ok(kept.map(Into::into))
        })
        .await
    }

    /// What was discarded and is still kept, newest first.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_discarded(&self, id: i64) -> Result<Vec<RepoDiscarded>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let kept = shared
                .look_at_repo(id, |repo| Ok(repo.discarded()?))
                .await?;
            Ok(kept.into_iter().map(Into::into).collect())
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .change_repo(id, move |repo| {
                    Ok(repo.restore_discarded(&discarded, now_ms())?)
                })
                .await;
            shared.repo_wrote(id);
            done
        })
        .await
    }

    /// Commits what is staged. Refused with `git.commit.nothing` when
    /// nothing is, and with `git.identity.missing` when no author is known.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_commit(&self, id: i64, message: String) -> Result<RepoCommit, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let author = shared.author_of(&shared.repo_row(id)?)?;
            let commit = shared
                .change_repo(id, move |repo| {
                    let id = repo.commit(&message, author.as_ref())?;
                    Ok(repo.commit_details(&id.to_string())?)
                })
                .await?;
            Ok(commit.into())
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let page = shared
                .look_at_repo(id, move |repo| {
                    Ok(repo.history(
                        request.start.as_deref(),
                        request.path.as_deref(),
                        request.after.as_deref(),
                        usize::try_from(request.limit.clamp(1, 200)).unwrap_or(200),
                    )?)
                })
                .await?;
            Ok(RepoHistoryPage {
                commits: page.commits.into_iter().map(Into::into).collect(),
                next: page.next,
                cut_off: page.cut_off,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (files, total) = shared
                .look_at_repo(id, move |repo| Ok(repo.diff_files(&scope.into())?))
                .await?;
            Ok(RepoDiffFiles {
                files: files.into_iter().map(Into::into).collect(),
                total,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let diff = shared
                .look_at_repo(id, move |repo| {
                    Ok(repo.diff_file(&scope.into(), &path, context)?)
                })
                .await?;
            Ok(diff.into())
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (branches, total) = shared
                .look_at_repo(id, move |repo| {
                    let at = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
                    Ok(repo.branches(at(offset), at(limit.min(500)))?)
                })
                .await?;
            Ok(RepoBranchPage {
                branches: branches.into_iter().map(Into::into).collect(),
                total,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .change_repo(id, move |repo| {
                    Ok(repo.create_branch(&name, from.as_deref(), switch_to, &|_, _| {})?)
                })
                .await;
            if switch_to {
                shared.repo_moved(id).await;
            }
            done
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let done = shared
                .change_repo(id, move |repo| Ok(repo.switch(&name, &|_, _| {})?))
                .await;
            shared.repo_moved(id).await;
            done
        })
        .await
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
        self.shared
            .start_repo_run(id, Work::Sync { message }, false)
    }

    /// Asks the remote what is new. Changes no branch and no file.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_fetch(&self, id: i64) -> Result<Arc<RepoRun>, FerryError> {
        self.shared.start_repo_run(id, Work::Fetch, false)
    }

    /// Fetches and brings the branch up to date. Refused with
    /// `git.pull.changes` while a changed file is in the way.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_pull(&self, id: i64, mode: RepoPullMode) -> Result<Arc<RepoRun>, FerryError> {
        self.shared.start_repo_run(id, Work::Pull(mode), false)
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
        self.shared.start_repo_run(id, Work::Push, false)
    }

    /// Gets this many older commits of a shallow clone; `None`: all.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub fn repo_deepen(&self, id: i64, commits: Option<u32>) -> Result<Arc<RepoRun>, FerryError> {
        self.shared.start_repo_run(id, Work::Deepen(commits), false)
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
        self.shared.start_repo_run(id, Work::Away { name }, false)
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.begin_github(client_id::built_in()).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.github_account(&token, &[]).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            let github = shared.github_as(account_id).await?;
            let found = shared.heard(
                account_id,
                github.repositories(query.as_deref(), page).await,
            )?;
            Ok(GitHubRepositoryPage {
                repositories: found.items.into_iter().map(Into::into).collect(),
                next_page: found.next,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (github, name, account) = shared.github_of(id).await?;
            let found = shared.heard_of(
                account,
                github.pull_requests(&name, filter.into(), page).await,
            )?;
            Ok(PullRequestPage {
                pull_requests: found.items.into_iter().map(Into::into).collect(),
                next_page: found.next,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (github, name, account) = shared.github_of(id).await?;
            Ok(shared
                .heard_of(account, github.pull_request(&name, number).await)?
                .into())
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (github, name, account) = shared.github_of(id).await?;
            let (comments, truncated) =
                shared.heard_of(account, github.comments(&name, number).await)?;
            Ok(PullRequestComments {
                comments: comments.into_iter().map(Into::into).collect(),
                truncated,
            })
        })
        .await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (github, name, account) = shared.github_of(id).await?;
            let found = shared.heard_of(account, github.files(&name, number, page).await)?;
            Ok(PullRequestFilePage {
                files: found.items.into_iter().map(Into::into).collect(),
                next_page: found.next,
            })
        })
        .await
    }

    /// A filled-in form for a pull request from the current branch: the last
    /// commit's message, into the remote's default branch.
    ///
    /// # Errors
    ///
    /// `NotFound` for an ID that is not there, and the codes of
    /// `docs/handoff/git-api.md`.
    pub async fn repo_pull_request_draft(&self, id: i64) -> Result<PullRequestDraft, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.pull_request_draft(id).await }).await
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
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (github, name, account) = shared.github_of(id).await?;
            Ok(shared
                .heard_of(
                    account,
                    github.open_pull_request(&name, &draft.into()).await,
                )?
                .into())
        })
        .await
    }
}
