//! What the calls about repositories share: finding the working copy,
//! taking turns, signing in, whose name is on a commit, and what an error
//! of `ferry-git` is to the apps.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ferry_db::{AutoSync, LocationId, LocationKind, RepoId, RepoState, keys};
use ferry_engine::trigger::{Schedule, Trigger};
use ferry_git::github::{Endpoints, GitHub};
use ferry_git::{Address, Changing, Credentials, Identity, Repo};

use super::types::{
    RepoAutoSync, RepoIdentity, RepoIdentitySource, RepoPlace, RepoRecord, RepoSignIn,
};
use crate::convert::{joined, now_ms, rel_path};
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::registry::account_secret;
use crate::runtime;

/// How long a short call waits for a run on the same repository.
const TURN: Duration = Duration::from_secs(10);

/// Before a person is told that a repository is gone.
const SECOND_LOOK: Duration = Duration::from_secs(2);

/// A look that takes longer may be reading files for nothing.
const SLOW_LOOK: Duration = Duration::from_millis(30);

type Turn = Arc<tokio::sync::Mutex<()>>;

/// How long a look leaves alone a move that it could not finish.
const LOOK_AGAIN_MS: i64 = 30_000;

/// What is kept for repositories while the core runs.
#[derive(Debug, Default)]
pub(crate) struct State {
    turns: Mutex<HashMap<i64, Turn>>,
    /// Runs under way, by repository.
    pub(super) running: Mutex<HashMap<i64, u64>>,
    /// Repositories with a change that has not been quiet long enough:
    /// when the last one was.
    pub(super) changed: Mutex<HashMap<i64, i64>>,
    /// Not before this, after an unattended run could not reach a server.
    pub(super) not_before: Mutex<HashMap<i64, i64>>,
    /// Repositories whose move that was cut off could not be finished by
    /// looking at them, and when a look may try again.
    pub(super) unfinished: Mutex<HashMap<i64, i64>>,
    /// About how many bytes every look at a repository reads again, by the
    /// last count.
    unremembered: Mutex<HashMap<i64, u64>>,
    /// Held while the index of a repository learns what a look has read.
    remembering: Mutex<HashMap<i64, Turn>>,
    /// Tests: every look counts as slow.
    #[cfg(test)]
    pub(super) looks_are_slow: std::sync::atomic::AtomicBool,
    endpoints: Mutex<Endpoints>,
    /// What this device is called where its settings do not say.
    pub(super) called: Mutex<Option<String>>,
    /// One at a time finishes the clones that an earlier process left
    /// (`clones.rs`).
    pub(super) finishing: tokio::sync::Mutex<()>,
    /// Where a test ends a clone.
    #[cfg(test)]
    pub(super) cut: Mutex<Option<super::clones::Cut>>,
    /// Tests set how long [`State::second_look`] is, in milliseconds.
    #[cfg(test)]
    pub(super) second_look_ms: std::sync::atomic::AtomicU64,
}

pub(super) fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl State {
    pub(super) fn turn(&self, id: i64) -> Turn {
        Arc::clone(locked(&self.turns).entry(id).or_default())
    }

    fn remembering(&self, id: i64) -> Turn {
        Arc::clone(locked(&self.remembering).entry(id).or_default())
    }

    fn is_slow(&self, look: Duration) -> bool {
        #[cfg(test)]
        if self
            .looks_are_slow
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return true;
        }
        look > SLOW_LOOK
    }

    pub(super) fn is_running(&self, id: i64) -> bool {
        locked(&self.running).contains_key(&id)
    }

    /// How long an unattended run waits before it looks again for a
    /// repository that was not there.
    pub(super) fn second_look(&self) -> Duration {
        #[cfg(test)]
        {
            let set = self
                .second_look_ms
                .load(std::sync::atomic::Ordering::Relaxed);
            if set > 0 {
                return Duration::from_millis(set);
            }
        }
        SECOND_LOOK
    }

    /// Tests put a stand-in for GitHub here.
    #[cfg(test)]
    pub(super) fn set_endpoints(&self, endpoints: Endpoints) {
        *locked(&self.endpoints) = endpoints;
    }
}

impl From<ferry_git::Error> for FerryError {
    fn from(error: ferry_git::Error) -> Self {
        use ferry_git::Kind;
        let (kind, code, path, message) = match error {
            ferry_git::Error::Net(error) => return error.into(),
            ferry_git::Error::Git {
                kind,
                code,
                path,
                message,
            } => (kind, code, path, message),
        };
        let kind = match kind {
            Kind::Auth => ErrorKind::Auth,
            Kind::Unreachable => ErrorKind::Unreachable,
            Kind::NotFound => ErrorKind::NotFound,
            Kind::Permission => ErrorKind::Permission,
            Kind::Conflict => ErrorKind::Conflict,
            Kind::Unsupported => ErrorKind::Unsupported,
            Kind::Corrupt => ErrorKind::Corrupt,
            Kind::Quota => ErrorKind::Quota,
            Kind::Cancelled => return Self::cancelled(),
            Kind::Internal => ErrorKind::Internal,
        };
        let mut out = Self::new(kind, code)
            // Trying the same again helps when somebody else was busy or
            // quicker, and with a server that counts requests.
            .with_retryable(matches!(
                code,
                "git.busy" | "git.push.behind" | "github.rate-limited" | "github.unavailable"
            ));
        if let Some(path) = path {
            out = out.with_path(path);
        }
        if let Some(message) = message {
            out = out.with_message(message);
        }
        out
    }
}

pub(super) fn refused(code: &str) -> FerryError {
    FerryError::new(ErrorKind::Unsupported, code).with_retryable(false)
}

pub(crate) fn repo_secret(id: i64) -> String {
    format!("repo.{id}.token")
}

/// The path of `folder` inside `root`; empty when they are the same.
fn inside(folder: &Path, root: &Path) -> Option<String> {
    let rest = folder.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rest
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    Some(parts?.join("/"))
}

/// The system's own two names for some folders (`/private/var`), made one.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

pub(super) fn auto_sync_of(spec: &ferry_db::RepoSpec) -> RepoAutoSync {
    // The first of several, for an app that knows one.
    let trigger = Shared::repo_triggers(spec).into_iter().next();
    match (spec.auto_sync, trigger) {
        (AutoSync::OnChange, Some(Trigger::OnChange { delay_secs })) => {
            RepoAutoSync::OnChange { delay_secs }
        }
        (AutoSync::Scheduled, Some(Trigger::Scheduled(Schedule::Every { minutes }))) => {
            RepoAutoSync::Every { minutes }
        }
        (AutoSync::Scheduled, Some(Trigger::Scheduled(Schedule::Daily { hour, minute }))) => {
            RepoAutoSync::Daily { hour, minute }
        }
        _ => RepoAutoSync::Off,
    }
}

pub(super) fn set_auto_sync(
    spec: &mut ferry_db::RepoSpec,
    auto_sync: &RepoAutoSync,
) -> Result<(), FerryError> {
    let (kind, trigger, fits) = match *auto_sync {
        RepoAutoSync::Off => (AutoSync::Off, None, true),
        RepoAutoSync::OnChange { delay_secs } => (
            AutoSync::OnChange,
            Some(Trigger::OnChange { delay_secs }),
            (5..=3600).contains(&delay_secs),
        ),
        RepoAutoSync::Every { minutes } => (
            AutoSync::Scheduled,
            Some(Trigger::Scheduled(Schedule::Every { minutes })),
            (Schedule::MIN_INTERVAL_MINUTES..=31 * 24 * 60).contains(&minutes),
        ),
        RepoAutoSync::Daily { hour, minute } => (
            AutoSync::Scheduled,
            Some(Trigger::Scheduled(Schedule::Daily { hour, minute })),
            hour < 24 && minute < 60,
        ),
    };
    if !fits {
        return Err(refused("git.auto-sync.invalid"));
    }
    spec.auto_sync = kind;
    spec.schedule = trigger
        .map(serde_json::to_value)
        .transpose()
        .map_err(|error| FerryError::internal("git.internal", error))?;
    Ok(())
}

impl Shared {
    pub(crate) fn repo_row(&self, id: i64) -> Result<ferry_db::Repo, FerryError> {
        self.ensure_running()?;
        Ok(self.db.repo(RepoId(id))?)
    }

    pub(super) fn repo_root(&self, repo: &ferry_db::Repo) -> Result<PathBuf, FerryError> {
        Ok(PathBuf::from(
            &self.db.location(repo.location_id)?.root_path,
        ))
    }

    /// A row as the apps see it. Looks at the working copy for its branch.
    pub(super) fn repo_record(&self, repo: &ferry_db::Repo) -> Result<RepoRecord, FerryError> {
        let location = self.db.location(repo.location_id)?;
        let github_name = Address::parse(&repo.remote_url)
            .ok()
            .and_then(|parsed| parsed.address.github_name());
        let branch = Repo::open(Path::new(&location.root_path))
            .map(|repo| repo.branch_or_commit())
            .ok()
            .filter(|branch| !branch.is_empty())
            .unwrap_or_else(|| repo.branch.clone());
        Ok(RepoRecord {
            id: repo.id.0,
            location_id: location.id.0,
            name: location.name.clone(),
            path: location.root_path.clone(),
            remote_url: Some(repo.remote_url.clone()).filter(|url| !url.is_empty()),
            web_url: github_name
                .as_ref()
                .map(|name| format!("https://github.com/{name}")),
            github_name,
            branch,
            account_id: repo.account_id.map(|id| id.0),
            user_name: repo.user_name.clone(),
            has_token: repo.secret_ref.is_some(),
            pinned_certificate: repo.pinned_certificate.clone(),
            auto_sync: auto_sync_of(repo),
            author_name: repo.author_name.clone(),
            author_email: repo.author_email.clone(),
            commit_message: repo.commit_message.clone(),
            attention: (repo.state == RepoState::NeedsAttention)
                .then(|| repo.last_result.clone())
                .flatten(),
            last_sync_ms: repo.last_sync_at,
            last_result: repo.last_result.clone(),
            created_ms: repo.created_at,
        })
    }

    pub(super) fn repos_changed(&self) {
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Repositories,
        });
    }

    pub(super) fn repo_changed(&self, id: i64) {
        self.bus.emit(Event::RepoChanged { repo_id: id });
    }

    /// Reads a working copy.
    pub(super) async fn look_at_repo<T: Send + 'static>(
        &self,
        id: i64,
        look: impl FnOnce(&Repo) -> Result<T, FerryError> + Send + 'static,
    ) -> Result<T, FerryError> {
        let root = self.repo_root(&self.repo_row(id)?)?;
        joined(tokio::task::spawn_blocking(move || look(&Repo::open(&root)?)).await)
    }

    /// Finishes a switch that Ferry was ended in the middle of, before the
    /// repository is looked at: until then the folder is half of one branch
    /// and half of another, and shows changes nobody made. Whoever holds the
    /// repository is left alone, and what cannot be finished is only shown.
    pub(super) async fn finish_cut_off(&self, id: i64) {
        let waits = locked(&self.git.unfinished)
            .get(&id)
            .is_some_and(|until| now_ms() < *until);
        if waits || self.git.is_running(id) {
            return;
        }
        if !matches!(
            self.look_at_repo(id, |repo| Ok(repo.is_moving())).await,
            Ok(true)
        ) {
            return;
        }
        let turn = self.git.turn(id);
        let Ok(held) = turn.try_lock() else { return };
        let Ok(root) = self.repo_row(id).and_then(|repo| self.repo_root(&repo)) else {
            return;
        };
        let done =
            joined(tokio::task::spawn_blocking(move || Ok(Repo::finish_cut_off(&root)?)).await);
        drop(held);
        match done {
            Ok(Some(given_back)) => {
                locked(&self.git.unfinished).remove(&id);
                self.say_given_back(id, given_back);
                self.repo_moved(id).await;
                // Who looked meanwhile saw it half done.
                self.repo_changed(id);
            }
            // Another program is at work in it, or has begun something.
            Ok(None) => {}
            // The folder cannot be written now, or the note is damaged. What
            // is there is shown, and nobody is told of a change: a screen
            // that hears of one looks again at once.
            Err(_) => {
                locked(&self.git.unfinished).insert(id, now_ms() + LOOK_AGAIN_MS);
            }
        }
    }

    /// After a look that took so long: files that a sync wrote again are read
    /// at every look, until the index knows what they look like now. It
    /// learns that in the background, and nobody is kept from the repository.
    pub(super) fn remember_files(self: &Arc<Self>, id: i64, took: Duration) {
        if !self.git.is_slow(took) || self.git.is_running(id) {
            return;
        }
        let (Ok(turn), Ok(runtime)) =
            (self.git.remembering(id).try_lock_owned(), runtime::handle())
        else {
            return;
        };
        let Ok(root) = self.repo_row(id).and_then(|repo| self.repo_root(&repo)) else {
            return;
        };
        let known = locked(&self.git.unremembered).get(&id).copied();
        // Taken for the last step only: a change waits for that moment and is
        // not refused, and one that is under way is left alone.
        let changes = self.git.turn(id);
        let shared = Arc::clone(self);
        runtime.handle().spawn_blocking(move || {
            // Refused while somebody is at work there: the next look tries.
            if let Ok(left) =
                Repo::remember_files(&root, known.unwrap_or(0), || changes.try_lock_owned().ok())
            {
                locked(&shared.git.unremembered).insert(id, left);
            }
            drop(turn);
        });
    }

    /// Waits until the index has learnt what the last look read, which takes
    /// no longer than to read it once more.
    pub(super) async fn files_are_remembered(&self, id: i64) {
        drop(self.git.remembering(id).lock_owned().await);
    }

    /// Changes a working copy, once nobody else in Ferry is using it.
    pub(super) async fn change_repo<T: Send + 'static>(
        &self,
        id: i64,
        change: impl FnOnce(&Changing) -> Result<T, FerryError> + Send + 'static,
    ) -> Result<T, FerryError> {
        self.hold_repo(id, Repo::change, change).await
    }

    /// The same, with [`Repo::change`] or [`Repo::hold`].
    pub(super) async fn hold_repo<T: Send + 'static>(
        &self,
        id: i64,
        hold: fn(&Path) -> ferry_git::Result<Changing>,
        change: impl FnOnce(&Changing) -> Result<T, FerryError> + Send + 'static,
    ) -> Result<T, FerryError> {
        let root = self.repo_root(&self.repo_row(id)?)?;
        let turn = self.git.turn(id);
        let _held = tokio::time::timeout(TURN, turn.lock())
            .await
            .map_err(|_| FerryError::new(ErrorKind::Conflict, "git.busy"))?;
        let done = joined(
            tokio::task::spawn_blocking(move || {
                let changing = hold(&root)?;
                let done = change(&changing);
                Ok((done, changing.gave_back()))
            })
            .await,
        );
        self.repo_changed(id);
        let (done, given_back) = done.inspect_err(|error| self.say_whose_lock(id, error))?;
        self.say_given_back(id, given_back);
        done
    }

    /// Edits that another program made during a move, and that were found in
    /// Ferry's own folder, are back in the working copy.
    pub(super) fn say_given_back(&self, id: i64, files: usize) {
        if files > 0 {
            crate::log::warn(
                self,
                "git",
                &format!("repository {id}: {files} edits made during a move were given back"),
            );
        }
    }

    /// A change was cut off, and a lock is there that Ferry cannot tell to
    /// be its own. Ferry 0.9.0 and older ones could leave such a lock.
    pub(super) fn say_whose_lock(&self, id: i64, error: &FerryError) {
        // Any other text may have a path in it.
        if let Some(message) = error.detail().message
            && message.starts_with(ferry_git::UNMARKED)
        {
            crate::log::warn(self, "git", &format!("repository {id}: {message}"));
        }
    }

    /// Git wrote files of a working copy: what is shown of them is old,
    /// and syncs that carry the folder have something to carry.
    pub(super) fn repo_wrote(&self, id: i64) {
        let Ok(repo) = self.repo_row(id) else { return };
        let Ok(root) = self.repo_root(&repo) else {
            return;
        };
        let root = real(&root);
        // The working copy itself, and every location it is in.
        for location in self.db.locations().unwrap_or_default() {
            if location.kind != LocationKind::Device {
                continue;
            }
            if let Some(folder) = inside(&root, &real(Path::new(&location.root_path))) {
                self.drop_and_tell(location.id.0, &folder, true);
                self.note_sync_change(location.id.0, None);
            }
        }
    }

    /// The repository that holds a folder of a location.
    pub(super) fn repo_holding(
        &self,
        location_id: i64,
        path: &str,
    ) -> Result<Option<RepoPlace>, FerryError> {
        self.ensure_running()?;
        let location = self.db.location(LocationId(location_id))?;
        if location.kind != LocationKind::Device {
            return Ok(None);
        }
        let folder = real(Path::new(&location.root_path)).join(rel_path(path)?.as_str());
        let mut best: Option<(usize, RepoPlace)> = None;
        for repo in self.db.repos()? {
            let root = real(&self.repo_root(&repo)?);
            if let Some(path) = inside(&folder, &root) {
                let length = root.as_os_str().len();
                if best.as_ref().is_none_or(|(known, _)| length > *known) {
                    best = Some((
                        length,
                        RepoPlace {
                            repo_id: repo.id.0,
                            path,
                        },
                    ));
                }
            }
        }
        Ok(best.map(|(_, place)| place))
    }

    /// A folder of a location on this device, as a full path.
    pub(super) fn device_folder(
        &self,
        location_id: i64,
        path: &str,
    ) -> Result<PathBuf, FerryError> {
        self.ensure_running()?;
        let location = self.db.location(LocationId(location_id))?;
        if location.kind != LocationKind::Device {
            return Err(refused("git.place"));
        }
        let path = rel_path(path)?;
        let root = PathBuf::from(&location.root_path);
        Ok(if path.is_root() {
            root
        } else {
            root.join(path.as_str())
        })
    }

    // ------------------------------------------------------ signing in

    /// What a repository's row says about signing in, once `sign_in` is
    /// stored. A token that no longer belongs to anything is deleted.
    pub(super) async fn store_sign_in(
        &self,
        id: i64,
        spec: &mut ferry_db::RepoSpec,
        sign_in: &RepoSignIn,
    ) -> Result<(), FerryError> {
        match sign_in {
            RepoSignIn::Token { user_name, token } => {
                let name = repo_secret(id);
                self.services
                    .secrets
                    .set(name.clone(), token.trim().to_owned())
                    .await?;
                spec.secret_ref = Some(name);
                spec.user_name = Some(user_name.trim().to_owned());
                spec.account_id = None;
            }
            RepoSignIn::None | RepoSignIn::Account { .. } => {
                if let Some(name) = spec.secret_ref.take() {
                    self.services.secrets.delete(name).await?;
                }
                spec.user_name = None;
                spec.account_id = match sign_in {
                    RepoSignIn::Account { account_id } => Some(ferry_db::AccountId(*account_id)),
                    _ => None,
                };
            }
        }
        Ok(())
    }

    /// The user name and token for a remote. A GitHub account's token goes
    /// to GitHub and to nobody else.
    pub(super) async fn credentials_for(
        &self,
        address: &Address,
        sign_in: &RepoSignIn,
    ) -> Result<Option<Credentials>, FerryError> {
        match sign_in {
            RepoSignIn::None => Ok(None),
            RepoSignIn::Token { user_name, token } => {
                let user = user_name.trim();
                // Hosts that go by the token alone still want some name.
                let user = if user.is_empty() { "git" } else { user };
                Ok(Some(Credentials::new(user, token.trim())))
            }
            RepoSignIn::Account { account_id } => {
                if address.github_name().is_none() {
                    return Err(refused("github.not-github"));
                }
                Ok(Some(Credentials::github(
                    self.github_token(*account_id).await?,
                )))
            }
        }
    }

    pub(super) async fn sign_in_of(&self, repo: &ferry_db::Repo) -> Result<RepoSignIn, FerryError> {
        if let Some(name) = &repo.secret_ref {
            let token = self
                .services
                .secrets
                .get(name.clone())
                .await?
                .ok_or_else(|| FerryError::new(ErrorKind::Auth, "git.auth"))?;
            return Ok(RepoSignIn::Token {
                user_name: repo.user_name.clone().unwrap_or_default(),
                token,
            });
        }
        Ok(match repo.account_id {
            Some(account) => RepoSignIn::Account {
                account_id: account.0,
            },
            None => RepoSignIn::None,
        })
    }

    pub(super) async fn github_token(&self, account_id: i64) -> Result<String, FerryError> {
        let missing = || FerryError::new(ErrorKind::Auth, "github.account.missing");
        let account = self
            .db
            .account(ferry_db::AccountId(account_id))
            .map_err(|_| missing())?;
        if account.kind != ferry_db::AccountKind::GitHub {
            return Err(missing());
        }
        self.services
            .secrets
            .get(account_secret(account_id))
            .await?
            .ok_or_else(missing)
    }

    /// GitHub, asked as nobody.
    pub(super) fn github(&self) -> Result<GitHub, FerryError> {
        Ok(GitHub::new(locked(&self.git.endpoints).clone(), None)?)
    }

    /// GitHub, asked as an account.
    pub(super) async fn github_as(&self, account_id: i64) -> Result<GitHub, FerryError> {
        let token = self.github_token(account_id).await?;
        Ok(self.github()?.with_token(&token))
    }

    /// A server did not take an account's token: it needs signing in
    /// again.
    pub(super) fn account_refused(&self, account_id: i64) {
        let account = ferry_db::AccountId(account_id);
        if self
            .db
            .set_account_state(account, ferry_db::AccountState::NeedsSignIn, now_ms())
            .is_ok()
        {
            self.bus.emit(Event::DefinitionsChanged {
                what: Definition::Accounts,
            });
        }
    }

    // -------------------------------------------------- whose commits

    pub(super) fn identity_of(&self, repo: &ferry_db::Repo) -> Result<RepoIdentity, FerryError> {
        use RepoIdentitySource as From;
        let account = match repo.account_id {
            Some(id) => self.db.account(id).ok(),
            None => {
                // One GitHub account is signed in: the repository is a
                // clone of the same person's.
                let mut all = self.db.accounts()?;
                all.retain(|account| account.kind == ferry_db::AccountKind::GitHub);
                if all.len() == 1 { all.pop() } else { None }
            }
        };
        let first = |options: [(Option<String>, From); 3]| {
            options
                .into_iter()
                .find_map(|(value, from)| {
                    let value = value?.trim().to_owned();
                    (!value.is_empty()).then_some((Some(value), from))
                })
                .unwrap_or((None, From::Missing))
        };
        let (name, name_from) = first([
            (repo.author_name.clone(), From::Repository),
            (self.db.setting(&keys::GIT_AUTHOR_NAME)?, From::Settings),
            (
                account.as_ref().map(|account| account.display_name.clone()),
                From::GitHub,
            ),
        ]);
        let (email, email_from) = first([
            (repo.author_email.clone(), From::Repository),
            (self.db.setting(&keys::GIT_AUTHOR_EMAIL)?, From::Settings),
            (
                account.and_then(|account| account.commit_email),
                From::GitHub,
            ),
        ]);
        Ok(RepoIdentity {
            name,
            email,
            name_from,
            email_from,
        })
    }

    pub(super) fn author_of(&self, repo: &ferry_db::Repo) -> Result<Option<Identity>, FerryError> {
        let found = self.identity_of(repo)?;
        Ok(match (found.name, found.email) {
            (Some(name), Some(email)) => Some(Identity { name, email }),
            _ => None,
        })
    }
}
