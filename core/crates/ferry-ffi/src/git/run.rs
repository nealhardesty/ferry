//! Runs that use the network: clone, the Sync button and its steps; and
//! the ones that begin by themselves (SPEC §11.3).

use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ferry_db::{AutoSync, LocationSpec, NewNotice, RepoState, keys};
use ferry_engine::trigger::{Conditions, Schedule, Trigger, next_fire, unmet};
use ferry_git::{
    Address, CloneOptions, Net, Outcome, Phase, Progress, PullMode, Report, SyncRequest, Watcher,
};

use super::state::{locked, refused, repo_secret};
use super::types::{
    RepoCloneRequest, RepoPhase, RepoProgress, RepoPullMode, RepoRecord, RepoRunKind,
    RepoRunReport, RepoRunResult, RepoSignIn,
};
use super::{RepoCloneRun, RepoRun};
use crate::convert::{joined, now_ms};
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::job::{Job, JobContext};
use crate::runtime;
use crate::sync_runs::environment;

/// After an unattended run that could not reach its server.
const RETRY_MS: i64 = 15 * 60_000;

/// Progress is told this often at most.
const TELL_MS: i64 = 100;

/// What to do on a repository.
#[derive(Debug, Clone)]
pub(super) enum Work {
    Sync { message: Option<String> },
    Fetch,
    Pull(RepoPullMode),
    Push,
    Deepen(Option<u32>),
    Away { name: Option<String> },
}

impl Work {
    fn kind(&self) -> RepoRunKind {
        match self {
            Self::Sync { .. } => RepoRunKind::Sync,
            Self::Fetch => RepoRunKind::Fetch,
            Self::Pull(_) => RepoRunKind::Pull,
            Self::Push => RepoRunKind::Push,
            Self::Deepen(_) => RepoRunKind::Deepen,
            Self::Away { .. } => RepoRunKind::PushToNewBranch,
        }
    }
}

/// Codes that waiting does not cure: a person has to look.
fn needs_a_person(error: &FerryError) -> bool {
    match error.kind() {
        ErrorKind::Unreachable | ErrorKind::Cancelled | ErrorKind::Quota | ErrorKind::Internal => {
            false
        }
        _ => !matches!(
            error.detail().code.as_str(),
            "git.busy" | "git.push.behind" | "git.pull.changes" | "core.stopped"
        ),
    }
}

/// Whether an error says that there is no repository where one was.
fn seems_gone(error: &ferry_git::Error) -> bool {
    matches!(
        error.code(),
        Some("git.open.not-a-repository" | "git.repo.missing")
    )
}

/// A local date and time, for a message or a branch's name.
fn local_time(now_ms: i64, offset_minutes: i32) -> (String, String) {
    let minutes = now_ms.div_euclid(60_000) + i64::from(offset_minutes);
    let (days, minute) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    // The calendar date, counted from 1 March of year 0.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{:02}{:02}", minute / 60, minute % 60),
    )
}

/// A name with only what a branch's name may hold.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') && c != '\'' && c != '\u{2019}' {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() {
        "device".to_owned()
    } else {
        out
    }
}

/// Whether a folder can have this name when it is cloned into.
pub(crate) fn is_clone_name(name: &str) -> bool {
    !(name.is_empty() || name.contains('/') || name.starts_with('.'))
}

pub(crate) fn valid_pin(fingerprint: &str) -> Result<(), FerryError> {
    ferry_store::backend::net::CertFingerprint::from_hex(fingerprint)
        .map(drop)
        .map_err(FerryError::from)
}

impl Shared {
    fn device_name(&self) -> String {
        self.db
            .setting(&keys::DEVICE_NAME)
            .ok()
            .flatten()
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .or_else(|| locked(&self.git.called).clone())
            .unwrap_or_else(|| "Ferry".to_owned())
    }

    fn sync_request(
        &self,
        repo: &ferry_db::Repo,
        branch: &str,
        message: Option<String>,
    ) -> Result<SyncRequest, FerryError> {
        let given = message
            .map(|message| message.trim().to_owned())
            .filter(|message| !message.is_empty());
        let template = match (&given, &repo.commit_message) {
            (Some(given), _) => given.clone(),
            (None, Some(own)) if !own.trim().is_empty() => own.clone(),
            _ => self.db.setting(&keys::GIT_COMMIT_MESSAGE)?,
        };
        let (date, _) = local_time(now_ms(), self.syncs.utc_offset.load(Ordering::Relaxed));
        let filled = if given.is_some() {
            // Somebody's own words, braces and all.
            template
        } else {
            template
                .replace("{device}", &self.device_name())
                .replace("{date}", &date)
                .replace("{branch}", branch)
        };
        let by_hand = given.is_some();
        Ok(SyncRequest {
            identity: self.author_of(repo)?,
            message: Arc::new(move |files| {
                if by_hand {
                    filled.clone()
                } else {
                    filled.replace("{count}", &files.to_string())
                }
            }),
        })
    }

    /// Tells the apps how far a run is, ten times a second at most, and
    /// always when it begins something else.
    fn watcher(self: &Arc<Self>, job: u64, repo_id: Option<i64>) -> Watcher {
        let core = Arc::downgrade(self);
        let last = AtomicI64::new(0);
        let phase: Mutex<Option<Phase>> = Mutex::new(None);
        Arc::new(move |at: Progress| {
            let now = now_ms();
            let new_phase = {
                let mut phase = locked(&phase);
                let new = *phase != Some(at.phase);
                *phase = Some(at.phase);
                new
            };
            let whole = at.total > 0 && at.done == at.total;
            if !new_phase && !whole && now - last.load(Ordering::Relaxed) < TELL_MS {
                return;
            }
            last.store(now, Ordering::Relaxed);
            if let Some(core) = core.upgrade() {
                core.bus.emit(Event::RepoProgress {
                    job,
                    repo_id,
                    progress: at.into(),
                });
            }
        })
    }

    // ----------------------------------------------------------- clone

    pub(super) fn start_clone(
        self: &Arc<Self>,
        request: RepoCloneRequest,
    ) -> Result<Arc<RepoCloneRun>, FerryError> {
        self.start_clone_of(std::future::ready(Ok(request)), false)
    }

    /// As [`start_clone`](Self::start_clone), with a request that takes a
    /// moment to make. `any_branch`: when the branch it names is not
    /// there, the remote's own default.
    pub(crate) fn start_clone_of(
        self: &Arc<Self>,
        request: impl Future<Output = Result<RepoCloneRequest, FerryError>> + Send + 'static,
        any_branch: bool,
    ) -> Result<Arc<RepoCloneRun>, FerryError> {
        self.ensure_running()?;
        let shared = Arc::clone(self);
        let job = Job::spawn(&self.tasks, &self.root, |job| async move {
            let request = request.await?;
            let again = any_branch.then(|| RepoCloneRequest {
                branch: None,
                ..request.clone()
            });
            let mut result = shared.clone_now(request, &job).await;
            if let (Err(error), Some(again)) = (&result, again)
                && error.detail().code == "git.branch.missing"
            {
                result = shared.clone_now(again, &job).await;
            }
            if let Err(error) = &result {
                crate::log::warn(&shared, "git", &format!("clone: {}", error.detail().code));
            }
            result
        })?;
        Ok(RepoCloneRun::new(job))
    }

    async fn clone_now(
        self: &Arc<Self>,
        request: RepoCloneRequest,
        job: &JobContext,
    ) -> Result<RepoRecord, FerryError> {
        let parsed = Address::parse(&request.url)?;
        let address = parsed.address;
        // An address pasted with a token in it: that is the sign-in, and
        // the address is kept without it.
        let sign_in = match (&request.sign_in, parsed.secret) {
            (RepoSignIn::None, Some((user_name, token))) if !token.is_empty() => {
                RepoSignIn::Token { user_name, token }
            }
            (given, _) => given.clone(),
        };
        if let Some(pin) = &request.pinned_certificate {
            valid_pin(pin)?;
        }
        let name = request
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map_or_else(|| address.folder_name(), str::to_owned);
        if !is_clone_name(&name) {
            return Err(refused("git.clone.name").with_path(name));
        }
        let parent = match request.location_id {
            Some(location) => self.device_folder(location, &request.parent_path)?,
            None => self.own_repositories(),
        };
        let folder = parent.join(&name);
        // What an earlier process left there, first: it may be this very one.
        self.finish_clones().await;
        let net = Net::new(
            address.clone(),
            self.credentials_for(&address, &sign_in).await?,
            request.pinned_certificate.as_deref(),
            runtime::handle()?.handle().clone(),
            job.token().clone(),
            self.watcher(job.id(), None),
        )?;
        let place = match request.location_id {
            Some(location) => {
                let path = [request.parent_path.trim_matches('/'), &name].join("/");
                Place::In(location, path.trim_matches('/').to_owned())
            }
            None => Place::Own,
        };
        let pin = request.pinned_certificate.clone();
        let note = self
            .note_clone(&place, &name, &address, &sign_in, pin)
            .await?;
        #[cfg(test)]
        self.cut_clone(super::clones::Cut::Noted)?;
        let options = CloneOptions {
            branch: request.branch.clone(),
            depth: request.depth,
            mark: Some(note.mark().to_owned()),
        };
        let into = folder.clone();
        let cloned = joined(
            tokio::task::spawn_blocking(move || {
                Ok(ferry_git::clone(&net, &into, &options)?.branch_or_commit())
            })
            .await,
        );
        let branch = match cloned {
            Ok(branch) => branch,
            Err(error) => {
                self.forget_clone(note).await;
                if let (ErrorKind::Auth, RepoSignIn::Account { account_id }) =
                    (error.kind(), &sign_in)
                {
                    self.account_refused(*account_id);
                }
                return Err(error);
            }
        };
        #[cfg(test)]
        self.cut_clone(super::clones::Cut::InPlace)?;
        let recorded = self
            .record_repo(
                place,
                &folder,
                &name,
                Some(&address),
                &branch,
                &sign_in,
                |spec| {
                    spec.pinned_certificate = request.pinned_certificate.clone();
                },
            )
            .await;
        #[cfg(test)]
        for here in [
            super::clones::Cut::Located,
            super::clones::Cut::Rowed,
            super::clones::Cut::Recorded,
        ] {
            self.cut_clone(here)?;
        }
        // Before the folder goes: half of one must never be taken in.
        ferry_git::unmark(&folder);
        if recorded.is_err() {
            // Nobody has seen it yet, and nothing in it is anybody's work.
            let _ = ferry_store::remove::remove_dir_all(&folder);
        }
        self.forget_clone(note).await;
        recorded
    }

    /// Makes the location and the row for a working copy.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn record_repo(
        self: &Arc<Self>,
        place: Place,
        folder: &Path,
        name: &str,
        address: Option<&Address>,
        branch: &str,
        sign_in: &RepoSignIn,
        also: impl FnOnce(&mut ferry_db::RepoSpec),
    ) -> Result<RepoRecord, FerryError> {
        let path = folder.to_string_lossy().into_owned();
        let known = self
            .db
            .locations()?
            .into_iter()
            .find(|location| location.root_path == path && location.vault_id.is_none());
        let (location, made) = match (known, place) {
            (Some(known), _) => (known.id, false),
            (None, Place::In(parent, at)) => {
                let made = self.add_folder_of(parent, &at).await?;
                (ferry_db::LocationId(made), true)
            }
            (None, Place::Own) => {
                let spec = LocationSpec::device(name, path);
                (self.db.create_location(&spec, now_ms())?.id, true)
            }
        };
        let undo = |error: FerryError| {
            if made {
                self.registry.forget_location(location.0);
                let _ = self.db.delete_location(location);
            }
            error
        };
        if made {
            let mut spec = self.db.location(location)?.spec.clone();
            name.clone_into(&mut spec.name);
            self.db
                .update_location(location, &spec, now_ms())
                .map_err(|error| undo(error.into()))?;
        }
        #[cfg(test)]
        self.cut_clone(super::clones::Cut::Located)?;
        let mut spec =
            ferry_db::RepoSpec::new(location, address.map_or("", Address::as_str), branch);
        also(&mut spec);
        let row = self.db.create_repo(&spec, now_ms()).map_err(|error| {
            let error = FerryError::from(error);
            undo(if error.detail().code == "db.duplicate" {
                FerryError::new(ErrorKind::Conflict, "git.repo.exists").with_retryable(false)
            } else {
                error
            })
        })?;
        #[cfg(test)]
        self.cut_clone(super::clones::Cut::Rowed)?;
        let stored = async {
            self.store_sign_in(row.id.0, &mut spec, sign_in).await?;
            Ok::<_, FerryError>(self.db.update_repo(row.id, &spec, now_ms())?)
        };
        let row = match stored.await {
            Ok(row) => row,
            Err(error) => {
                let _ = self.services.secrets.delete(repo_secret(row.id.0)).await;
                let _ = self.db.delete_repo(row.id);
                return Err(undo(error));
            }
        };
        self.bus.emit(Event::DefinitionsChanged {
            what: crate::events::Definition::Locations,
        });
        self.repos_changed();
        self.repo_wrote(row.id.0);
        self.repo_record(&row)
    }

    // ------------------------------------------------------------ runs

    pub(super) fn start_repo_run(
        self: &Arc<Self>,
        id: i64,
        work: Work,
        unattended: bool,
    ) -> Result<Arc<RepoRun>, FerryError> {
        self.repo_row(id)?;
        let shared = Arc::clone(self);
        let job = Job::spawn(&self.tasks, &self.root, |job| async move {
            shared.repo_run(id, work, unattended, &job).await
        })?;
        Ok(RepoRun::new(job))
    }

    async fn repo_run(
        self: Arc<Self>,
        id: i64,
        work: Work,
        unattended: bool,
        job: &JobContext,
    ) -> Result<RepoRunReport, FerryError> {
        let turn = self.git.turn(id);
        let _held = if let Ok(held) = turn.try_lock() {
            held
        } else {
            self.bus.emit(Event::RepoProgress {
                job: job.id(),
                repo_id: Some(id),
                progress: RepoProgress {
                    phase: RepoPhase::Waiting,
                    done: 0,
                    total: 0,
                    bytes: 0,
                },
            });
            job.until_cancelled(async { Ok(turn.lock().await) }).await?
        };
        locked(&self.git.running).insert(id, job.id());
        self.repo_changed(id);
        let kind = work.kind();
        let result = self.work_on(id, work, unattended, job).await;
        locked(&self.git.running).remove(&id);
        let result = self.record_run(id, kind, unattended, result);
        self.repo_changed(id);
        result
    }

    async fn work_on(
        self: &Arc<Self>,
        id: i64,
        work: Work,
        unattended: bool,
        job: &JobContext,
    ) -> Result<RepoRunReport, FerryError> {
        let repo = self.repo_row(id)?;
        let root = self.repo_root(&repo)?;
        if repo.remote_url.is_empty() {
            return Err(refused("git.remote.missing"));
        }
        let address = Address::parse(&repo.remote_url)?.address;
        let sign_in = self.sign_in_of(&repo).await?;
        let net = Net::new(
            address.clone(),
            self.credentials_for(&address, &sign_in).await?,
            repo.pinned_certificate.as_deref(),
            runtime::handle()?.handle().clone(),
            job.token().clone(),
            self.watcher(job.id(), Some(id)),
        )?;
        let kind = work.kind();
        let message = match &work {
            Work::Sync { message } => message.clone(),
            _ => None,
        };
        let request = self.sync_request(&repo, &repo.branch, message)?;
        let (date, time) = local_time(now_ms(), self.syncs.utc_offset.load(Ordering::Relaxed));
        let away = format!("ferry/{}-{date}-{time}", plain(&self.device_name()));
        let trash_days = self.db.setting(&keys::SYNC_TRASH_DAYS)?;
        let shared = Arc::clone(self);
        let ran = joined(
            tokio::task::spawn_blocking(move || {
                let changing = match ferry_git::Repo::change(&root) {
                    Err(error) if unattended && seems_gone(&error) => {
                        shared.look_again(id, &error);
                        ferry_git::Repo::change(&root)?
                    }
                    opened => opened?,
                };
                let report = match work {
                    Work::Sync { .. } => changing.sync(&net, &request),
                    Work::Fetch => changing.fetch(&net),
                    Work::Pull(mode) => changing.pull(
                        &net,
                        match mode {
                            RepoPullMode::FastForward => PullMode::FastForward,
                            RepoPullMode::Rebase => PullMode::Rebase,
                        },
                        request.identity.as_ref(),
                    ),
                    Work::Push => changing.push(&net),
                    Work::Deepen(more) => changing.deepen(&net, more),
                    Work::Away { name } => changing.push_to_new_branch(
                        &net,
                        name.as_deref().unwrap_or(&away),
                        &request,
                    ),
                }?;
                // Runs are when a repository is tidied.
                let _ =
                    changing.forget_discarded(now_ms() - i64::from(trash_days) * ferry_db::DAY_MS);
                Ok((report, changing.is_on_github(), changing.gave_back()))
            })
            .await,
        );
        // Stopped half way, files may have been written all the same.
        if !matches!(
            kind,
            RepoRunKind::Fetch | RepoRunKind::Deepen | RepoRunKind::Push
        ) {
            self.repo_wrote(id);
        }
        let (report, on_github, given_back) = ran.inspect_err(|error| {
            self.say_whose_lock(id, error);
            if error.kind() == ErrorKind::Auth
                && let Some(account) = repo.account_id
            {
                self.account_refused(account.0);
            }
        })?;
        self.say_given_back(id, given_back);
        if repo.branch != report.branch {
            let mut spec = self.repo_row(id)?.spec;
            spec.branch.clone_from(&report.branch);
            self.db.update_repo(repo.id, &spec, now_ms())?;
        }
        Ok(run_report(id, kind, &report, &address, on_github))
    }

    /// A person is not alarmed over one answer: shared storage has once said
    /// that a repository was not there that was (ROADMAP V-49).
    fn look_again(&self, id: i64, error: &ferry_git::Error) {
        let missing = match error {
            ferry_git::Error::Git {
                code,
                message: Some(message),
                ..
            } => format!("{code} ({message})"),
            other => other.code().unwrap_or_default().to_owned(),
        };
        let line = format!("repository {id}: {missing}, looking again");
        crate::log::warn(self, "git", &line);
        std::thread::sleep(self.git.second_look());
    }

    /// Writes down how a run went, and says so when a person has to look
    /// (SPEC §11.2).
    fn record_run(
        &self,
        id: i64,
        kind: RepoRunKind,
        unattended: bool,
        result: Result<RepoRunReport, FerryError>,
    ) -> Result<RepoRunReport, FerryError> {
        let repo_id = ferry_db::RepoId(id);
        let (code, attention) = match &result {
            Ok(report) => match (&report.conflict_reason, report.result) {
                (Some(reason), _) => (reason.clone(), true),
                (None, RepoRunResult::UpToDate) => ("up_to_date".to_owned(), false),
                (None, _) => ("done".to_owned(), false),
            },
            Err(error) => (error.detail().code, needs_a_person(error)),
        };
        let line = format!("repository {id}: {kind:?} ended {code}");
        if result.is_err() {
            crate::log::warn(self, "git", &line);
        } else {
            crate::log::info(self, "git", &line);
        }
        let cancelled = matches!(&result, Err(error) if error.kind() == ErrorKind::Cancelled);
        // Learning what is new, or older, says nothing about how the
        // branch stands.
        let about_branch = !matches!(kind, RepoRunKind::Fetch | RepoRunKind::Deepen);
        if cancelled || !about_branch {
            return result;
        }
        if result.is_ok() || attention {
            locked(&self.git.not_before).remove(&id);
            let state = if attention {
                RepoState::NeedsAttention
            } else {
                RepoState::Ok
            };
            let _ = self
                .db
                .record_repo_sync(repo_id, state, Some(&code), now_ms());
        } else {
            // It will go by itself; what needed a person before still does.
            locked(&self.git.not_before).insert(id, now_ms() + RETRY_MS);
        }
        if !attention {
            if result.is_ok() {
                let _ = self.db.withdraw_repo_notices(repo_id);
            }
            return result;
        }
        if unattended {
            let conflict = result.is_ok();
            let wanted = self
                .db
                .setting(if conflict {
                    &keys::NOTIFY_CONFLICT
                } else {
                    &keys::NOTIFY_FAILED
                })
                .unwrap_or(true);
            if wanted {
                // The same trouble is said once a day.
                let day = now_ms().div_euclid(ferry_db::DAY_MS);
                let mut notice = NewNotice::new(
                    ferry_db::NoticeKind::RepoAttention,
                    format!("repo:{id}:{code}:day:{day}"),
                )
                .with_detail(code);
                notice.repo_id = Some(repo_id);
                self.raise(&notice);
            }
        }
        result
    }

    // ------------------------------------------------------- auto-sync

    /// When a repository syncs by itself. An app writes one trigger, a
    /// computer's setup file a list.
    pub(crate) fn repo_triggers(repo: &ferry_db::RepoSpec) -> Vec<Trigger> {
        let Some(json) = repo.schedule.clone() else {
            return Vec::new();
        };
        if json.is_array() {
            serde_json::from_value(json).unwrap_or_default()
        } else if repo.auto_sync == AutoSync::Off {
            Vec::new()
        } else {
            serde_json::from_value(json).into_iter().collect()
        }
    }

    /// The schedules of a repository.
    fn repo_schedules(repo: &ferry_db::RepoSpec) -> Vec<Schedule> {
        let triggers = Self::repo_triggers(repo).into_iter();
        triggers
            .filter_map(|trigger| match trigger {
                Trigger::Scheduled(schedule) => Some(schedule),
                _ => None,
            })
            .collect()
    }

    /// How long a repository is left quiet after a change. `None`: a change
    /// starts nothing.
    pub(crate) fn repo_change_delay(repo: &ferry_db::RepoSpec) -> Option<u32> {
        let triggers = Self::repo_triggers(repo).into_iter();
        triggers
            .filter_map(|trigger| match trigger {
                Trigger::OnChange { delay_secs } => Some(delay_secs),
                _ => None,
            })
            .min()
    }

    /// When a repository is next owed a run by its schedule. In the past:
    /// it is due.
    fn next_repo_run(&self, repo: &ferry_db::Repo, schedule: &Schedule) -> Option<i64> {
        let since = repo
            .last_sync_at
            .unwrap_or(repo.created_at)
            .max(repo.created_at);
        let offset = self.syncs.utc_offset.load(Ordering::Relaxed);
        let due = next_fire(schedule, since, offset)?;
        Some(
            locked(&self.git.not_before)
                .get(&repo.id.0)
                .map_or(due, |not_before| due.max(*not_before)),
        )
    }

    /// The conditions of every sync hold for repositories too: Wi-Fi only
    /// is a promise about mobile data (SPEC §5.4).
    fn repo_may_run(&self) -> bool {
        let conditions = self
            .db
            .setting(&keys::SYNC_CONDITIONS)
            .ok()
            .and_then(|json| Conditions::from_json(&json).ok())
            .unwrap_or_default();
        let device = self
            .environment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        unmet(&conditions, &environment(&device), true).is_empty()
    }

    /// Whether a repository's folder can be used with no app window open:
    /// a folder picked with the system's picker cannot (SPEC §15).
    fn repo_reachable(&self, repo: &ferry_db::Repo, in_background: bool) -> bool {
        !in_background || self.reachable_unattended(repo.location_id)
    }

    /// Repositories that are owed a run now: a schedule that has come
    /// round, or a change that nothing has carried, such as one from
    /// before the app was last closed.
    pub(crate) async fn due_repos(self: &Arc<Self>, in_background: bool) -> Vec<i64> {
        self.due_repos_of(in_background, true).await
    }

    /// The same. Without `look`, for somebody who is told of changes, only a
    /// repository that could not be reached is looked into for some.
    pub(crate) async fn due_repos_of(
        self: &Arc<Self>,
        in_background: bool,
        look: bool,
    ) -> Vec<i64> {
        if !self.repo_may_run() {
            return Vec::new();
        }
        let now = now_ms();
        let mut due = Vec::new();
        for repo in self.db.repos().unwrap_or_default() {
            let id = repo.id.0;
            // Its disk is not plugged in.
            let away = self
                .background
                .away
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&repo.location_id.0);
            if away || self.git.is_running(id) || !self.repo_reachable(&repo, in_background) {
                continue;
            }
            let fires = Self::repo_schedules(&repo)
                .iter()
                .filter_map(|schedule| self.next_repo_run(&repo, schedule))
                .any(|at| at <= now);
            if fires {
                due.push(id);
                continue;
            }
            if Self::repo_change_delay(&repo).is_none() {
                continue;
            }
            let again = locked(&self.git.not_before).get(&id).copied();
            // One that waits for a person would only stop again.
            let waits = repo.state == RepoState::NeedsAttention
                || locked(&self.git.changed).contains_key(&id)
                || again.is_some_and(|at| at > now);
            if waits || (!look && again.is_none()) {
                continue;
            }
            if self.repo_has_work(id).await {
                due.push(id);
            } else {
                locked(&self.git.not_before).remove(&id);
            }
        }
        due
    }

    async fn repo_has_work(&self, id: i64) -> bool {
        self.look_at_repo(id, |repo| Ok(repo.has_work()?))
            .await
            .unwrap_or(false)
    }

    /// Runs what is due, one after another, until told to stop.
    pub(crate) async fn run_due_repos(
        self: &Arc<Self>,
        in_background: bool,
        stop: &tokio_util::sync::CancellationToken,
    ) -> u32 {
        let mut ran = 0;
        for id in self.due_repos(in_background).await {
            if stop.is_cancelled() {
                break;
            }
            let Ok(run) = self.start_repo_run(id, Work::Sync { message: None }, true) else {
                continue;
            };
            ran += 1;
            tokio::select! {
                _ = run.wait() => {}
                () = stop.cancelled() => {
                    // It stops between two steps, with nothing cut in half.
                    run.cancel();
                    let _ = run.wait().await;
                }
            }
        }
        ran
    }

    /// When a repository next wants the app to be woken.
    pub(crate) fn next_repo_wake(&self) -> Option<i64> {
        self.db
            .repos()
            .unwrap_or_default()
            .iter()
            .filter(|repo| self.repo_reachable(repo, true))
            .filter_map(|repo| {
                let by_time = Self::repo_schedules(repo);
                let by_time = by_time
                    .iter()
                    .filter_map(|schedule| self.next_repo_run(repo, schedule));
                let again = Self::repo_change_delay(repo)
                    .and_then(|_| locked(&self.git.not_before).get(&repo.id.0).copied());
                by_time.chain(again).min()
            })
            // One that is due and is held back is looked at again later.
            .map(|at| at.max(now_ms() + 60_000))
            .min()
    }

    /// Something in a location changed: repositories that hold it, or are
    /// in it, sync once it has been quiet (SPEC §11.3).
    pub(crate) fn note_repo_change(&self, location_id: i64) {
        let Ok(repos) = self.db.repos() else { return };
        let Ok(place) = self.db.location(ferry_db::LocationId(location_id)) else {
            return;
        };
        for repo in repos {
            let Some(delay_secs) = Self::repo_change_delay(&repo) else {
                continue;
            };
            let Ok(root) = self.repo_root(&repo) else {
                continue;
            };
            let touches = repo.location_id.0 == location_id
                || root.starts_with(&place.root_path)
                || Path::new(&place.root_path).starts_with(&root);
            if touches {
                self.settle_then_sync_repo(repo.id.0, delay_secs);
            }
        }
    }

    pub(crate) fn settle_then_sync_repo(&self, id: i64, delay_secs: u32) {
        if locked(&self.git.changed).insert(id, now_ms()).is_some() {
            // Its task is waiting already, and sees the later time.
            return;
        }
        let Ok(handle) = runtime::handle() else {
            return;
        };
        let (core, stop) = (self.this.clone(), self.root.clone());
        let delay = i64::from(delay_secs) * 1000;
        self.tasks.spawn_on(
            async move {
                loop {
                    let Some(shared) = core.upgrade() else { return };
                    let last = locked(&shared.git.changed).get(&id).copied();
                    let Some(last) = last else { return };
                    let wait = last + delay - now_ms();
                    // A run under way may have passed the changed file.
                    if wait <= 0 && !shared.git.is_running(id) {
                        break;
                    }
                    drop(shared);
                    let pause = Duration::from_millis(u64::try_from(wait.max(250)).unwrap_or(250));
                    tokio::select! {
                        () = stop.cancelled() => return,
                        () = tokio::time::sleep(pause) => {}
                    }
                }
                let Some(shared) = core.upgrade() else { return };
                locked(&shared.git.changed).remove(&id);
                // What was written may have been git's own doing.
                if shared.repo_may_run()
                    && shared.pauses().all.is_none()
                    && shared.repo_has_work(id).await
                {
                    let _ = shared.start_repo_run(id, Work::Sync { message: None }, true);
                }
            },
            handle.handle(),
        );
    }
}

/// Where a working copy is.
pub(super) enum Place {
    /// In a folder of a location.
    In(i64, String),
    /// In Ferry's own `Repositories`: a location of its own.
    Own,
}

impl From<Progress> for RepoProgress {
    fn from(at: Progress) -> Self {
        Self {
            phase: match at.phase {
                Phase::Connecting => RepoPhase::Connecting,
                Phase::Receiving => RepoPhase::Receiving,
                Phase::Resolving => RepoPhase::Resolving,
                Phase::Committing => RepoPhase::Committing,
                Phase::Rebasing => RepoPhase::Rebasing,
                Phase::WritingFiles => RepoPhase::WritingFiles,
                Phase::Sending => RepoPhase::Sending,
            },
            done: at.done,
            total: at.total,
            bytes: at.bytes,
        }
    }
}

fn run_report(
    repo_id: i64,
    kind: RepoRunKind,
    report: &Report,
    address: &Address,
    on_github: bool,
) -> RepoRunReport {
    let github = address.github_name();
    let new_branch = kind == RepoRunKind::PushToNewBranch;
    RepoRunReport {
        repo_id,
        kind,
        result: match report.outcome() {
            Outcome::Done => RepoRunResult::Done,
            Outcome::UpToDate => RepoRunResult::UpToDate,
            Outcome::Conflict => RepoRunResult::Conflict,
        },
        branch: report.branch.clone(),
        committed: report.committed.clone(),
        committed_files: report.committed_files,
        pulled: report.pulled,
        pushed: report.pushed,
        rebased: report.rebased,
        received_bytes: report.received_bytes,
        conflict_reason: report
            .conflict
            .as_ref()
            .map(|conflict| conflict.reason.to_owned()),
        conflict_files: report
            .conflict
            .as_ref()
            .map(|conflict| conflict.files.clone())
            .unwrap_or_default(),
        can_open_pull_request: on_github && github.is_some(),
        web_url: github
            .filter(|_| new_branch)
            .map(|name| format!("https://github.com/{name}/tree/{}", report.branch)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_date_is_right_across_months_and_zones() {
        let at = 1_798_502_100_000; // 2026-12-28T23:55:00Z
        assert_eq!(local_time(at, 0), ("2026-12-28".into(), "2355".into()));
        assert_eq!(local_time(at, 330), ("2026-12-29".into(), "0525".into()));
        assert_eq!(local_time(0, -1), ("1969-12-31".into(), "2359".into()));
        let leap = 951_782_400_000; // 2000-02-29
        assert_eq!(local_time(leap, 0).0, "2000-02-29");
    }

    #[test]
    fn a_device_name_becomes_a_branch_name() {
        assert_eq!(plain("Ada's iPhone 17 Pro"), "adas-iphone-17-pro");
        assert_eq!(plain("  "), "device");
        assert_eq!(plain("\u{96fb}\u{8a71}"), "device");
    }
}
