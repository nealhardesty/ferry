//! Signing in to GitHub, and what is asked of it (SPEC §11.4).

use std::sync::Arc;

use ferry_db::{AccountId, AccountKind, AccountSpec, AccountState};
use ferry_git::github::{self, DeviceCode, GitHub, Poll};
use tokio_util::sync::CancellationToken;

use super::github_types::*;
use super::state::refused;
use super::{GitHubSignIn, client_id};
use crate::accounts::AccountRecord;
use crate::convert::now_ms;
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::registry::account_secret;

/// A sign-in waiting for its code to be typed in.
#[derive(Debug)]
pub(super) struct Waiting {
    pub(super) shared: Arc<Shared>,
    pub(super) github: GitHub,
    pub(super) client_id: String,
    pub(super) code: DeviceCode,
    pub(super) expires_ms: i64,
    pub(super) cancel: CancellationToken,
}

impl Waiting {
    pub(super) async fn finish(&self) -> Result<AccountRecord, FerryError> {
        let mut pause = self.code.interval;
        loop {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Err(FerryError::cancelled()),
                () = tokio::time::sleep(pause) => {}
            }
            if now_ms() >= self.expires_ms {
                return Err(FerryError::new(ErrorKind::Auth, "github.sign-in.expired"));
            }
            let asked = tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Err(FerryError::cancelled()),
                asked = self.github.poll_device_flow(&self.client_id, &self.code) => asked,
            };
            match asked.map_err(FerryError::from) {
                Ok(Poll::Granted(token)) => {
                    return self.shared.github_account(&token, client_id::SCOPES).await;
                }
                Ok(Poll::Waiting(next)) => pause = next,
                // The person is in the browser: the app may be asleep and
                // its network gone for a moment.
                Err(error) if error.kind() == ErrorKind::Unreachable => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Shared {
    pub(super) async fn begin_github(
        self: &Arc<Self>,
        client_id: &str,
    ) -> Result<Arc<GitHubSignIn>, FerryError> {
        self.ensure_running()?;
        if client_id.is_empty() {
            return Err(refused("github.client.missing"));
        }
        let github = self.github()?;
        let code = github
            .begin_device_flow(client_id, &client_id::SCOPES.join(" "))
            .await?;
        let lasts = i64::try_from(code.expires_in.as_millis()).unwrap_or(900_000);
        Ok(Arc::new(GitHubSignIn {
            waiting: Waiting {
                shared: Arc::clone(self),
                github,
                client_id: client_id.to_owned(),
                code,
                expires_ms: now_ms() + lasts,
                cancel: self.root.child_token(),
            },
        }))
    }

    /// Records whose token this is. The same person's account is used
    /// again, with the new token.
    pub(super) async fn github_account(
        &self,
        token: &str,
        scopes: &[&str],
    ) -> Result<AccountRecord, FerryError> {
        self.ensure_running()?;
        let token = token.trim();
        if token.is_empty() || token.contains(char::is_whitespace) {
            return Err(
                FerryError::new(ErrorKind::Auth, "github.token.refused").with_retryable(false)
            );
        }
        let user = self.github()?.with_token(token).user().await?;
        let known = self.db.accounts()?.into_iter().find(|account| {
            account.kind == AccountKind::GitHub
                && account
                    .login
                    .as_deref()
                    .is_some_and(|login| login.eq_ignore_ascii_case(&user.login))
        });
        let mut spec = AccountSpec {
            kind: AccountKind::GitHub,
            display_name: user.name.clone().unwrap_or_else(|| user.login.clone()),
            login: Some(user.login.clone()),
            secret_ref: None,
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        };
        let (id, new) = match &known {
            Some(known) => (known.id, false),
            None => (self.db.create_account(&spec, now_ms())?.id, true),
        };
        let name = account_secret(id.0);
        if let Err(error) = self
            .services
            .secrets
            .set(name.clone(), token.to_owned())
            .await
        {
            if new {
                let _ = self.db.delete_account(id);
            }
            return Err(error);
        }
        spec.secret_ref = Some(name);
        let now = now_ms();
        self.db.update_account(id, &spec, now)?;
        self.db.set_account_state(id, AccountState::Ok, now)?;
        self.db
            .set_account_commit_email(id, Some(&user.no_reply_address()), now)?;
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Accounts,
        });
        Ok(AccountRecord::from(&self.db.account(id)?))
    }

    /// Notes a token GitHub no longer takes.
    pub(super) fn heard<T>(
        &self,
        account_id: i64,
        answer: ferry_git::Result<T>,
    ) -> Result<T, FerryError> {
        answer.map_err(|error| {
            let error = FerryError::from(error);
            if error.kind() == ErrorKind::Auth {
                self.account_refused(account_id);
            }
            error
        })
    }

    /// GitHub, asked as a repository's account, and the repository's name
    /// there.
    pub(super) async fn github_of(
        &self,
        id: i64,
    ) -> Result<(GitHub, String, Option<AccountId>), FerryError> {
        let repo = self.repo_row(id)?;
        let name = ferry_git::Address::parse(&repo.remote_url)
            .ok()
            .and_then(|parsed| parsed.address.github_name())
            .ok_or_else(|| refused("github.not-github"))?;
        let github = match (repo.account_id, &repo.secret_ref) {
            (Some(account), _) => self.github_as(account.0).await?,
            // A token of the repository's own is GitHub's too.
            (None, Some(secret)) => {
                let token = self.services.secrets.get(secret.clone()).await?;
                self.github()?.with_token(&token.unwrap_or_default())
            }
            // Anybody may read a public repository's pull requests.
            (None, None) => self.github()?,
        };
        Ok((github, name, repo.account_id))
    }

    pub(super) fn heard_of<T>(
        &self,
        account: Option<AccountId>,
        answer: ferry_git::Result<T>,
    ) -> Result<T, FerryError> {
        match account {
            Some(account) => self.heard(account.0, answer),
            None => Ok(answer?),
        }
    }

    pub(super) async fn pull_request_draft(&self, id: i64) -> Result<PullRequestDraft, FerryError> {
        let (github, name, account) = self.github_of(id).await?;
        let (branch, words) = self
            .look_at_repo(id, |repo| {
                Ok((
                    repo.branch_name().ok_or_else(|| {
                        FerryError::new(ErrorKind::Conflict, "git.state.detached")
                    })?,
                    repo.last_words()?,
                ))
            })
            .await?;
        let base = self
            .heard_of(account, github.repository(&name).await)?
            .default_branch;
        if base == branch {
            return Err(refused("github.pull-request.nothing"));
        }
        if let Some(open) =
            self.heard_of(account, github.open_pull_request_of(&name, &branch).await)?
        {
            return Err(
                FerryError::new(ErrorKind::Conflict, "github.pull-request.exists")
                    .with_retryable(false)
                    .with_message(open.web_url),
            );
        }
        let (title, body) = words.unwrap_or_default();
        Ok(PullRequestDraft {
            title,
            body,
            head: branch,
            base,
            draft: false,
        })
    }
}

impl From<github::Repository> for GitHubRepository {
    fn from(found: github::Repository) -> Self {
        Self {
            full_name: found.full_name,
            description: found.description,
            clone_url: found.clone_url,
            web_url: found.web_url,
            is_private: found.is_private,
            is_fork: found.is_fork,
            is_archived: found.is_archived,
            can_push: found.can_push,
            default_branch: found.default_branch,
            size_bytes: found.size_bytes,
            pushed_ms: found.pushed_ms,
        }
    }
}

impl From<PullRequestFilter> for github::Filter {
    fn from(filter: PullRequestFilter) -> Self {
        match filter {
            PullRequestFilter::Open => Self::Open,
            PullRequestFilter::Closed => Self::Closed,
            PullRequestFilter::All => Self::All,
        }
    }
}

impl From<github::PullRequest> for PullRequest {
    fn from(found: github::PullRequest) -> Self {
        Self {
            number: found.number,
            title: found.title,
            author: found.author,
            state: match found.state {
                github::State::Open => PullRequestState::Open,
                github::State::Draft => PullRequestState::Draft,
                github::State::Merged => PullRequestState::Merged,
                github::State::Closed => PullRequestState::Closed,
            },
            head: found.head,
            base: found.base,
            created_ms: found.created_ms,
            updated_ms: found.updated_ms,
            web_url: found.web_url,
        }
    }
}

impl From<github::Detail> for PullRequestDetail {
    fn from(found: github::Detail) -> Self {
        Self {
            pull_request: found.pull_request.into(),
            body: found.body,
            commits: found.commits,
            changed_files: found.changed_files,
            added: found.added,
            removed: found.removed,
            mergeable: found.mergeable,
            checks_unavailable: found.checks.is_none(),
            checks: found
                .checks
                .unwrap_or_default()
                .into_iter()
                .map(|check| PullRequestCheck {
                    name: check.name,
                    state: match check.state {
                        github::CheckState::Running => PullRequestCheckState::Running,
                        github::CheckState::Passed => PullRequestCheckState::Passed,
                        github::CheckState::Failed => PullRequestCheckState::Failed,
                        github::CheckState::Skipped => PullRequestCheckState::Skipped,
                    },
                    summary: check.summary,
                    web_url: check.web_url,
                })
                .collect(),
        }
    }
}

impl From<github::Comment> for PullRequestComment {
    fn from(found: github::Comment) -> Self {
        Self {
            id: found.id,
            author: found.author,
            body: found.body,
            created_ms: found.created_ms,
            path: found.path,
            line: found.line,
            web_url: found.web_url,
        }
    }
}

impl From<github::File> for PullRequestFile {
    fn from(found: github::File) -> Self {
        Self {
            path: found.path,
            old_path: found.old_path,
            kind: found.kind.into(),
            added: found.added,
            removed: found.removed,
            without_text: found.hunks.is_none(),
            hunks: found
                .hunks
                .unwrap_or_default()
                .into_iter()
                .map(Into::into)
                .collect(),
        }
    }
}

impl From<PullRequestDraft> for github::Draft {
    fn from(draft: PullRequestDraft) -> Self {
        Self {
            title: draft.title,
            body: draft.body,
            head: draft.head,
            base: draft.base,
            draft: draft.draft,
        }
    }
}
