//! How every sync is, kept up to date from the core's events
//! (ARCHITECTURE §15.3).
//!
//! The events say *that* something changed; what it is now is read from the
//! core, from the same records that `--json` prints. Only how far a run is
//! comes from the events themselves. Nothing is read while nobody watches,
//! and never more than ten times a second.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use ferry_ffi::{
    ConnectionKind, ConnectionRecord, Core, Event, EventListener, EventSubscription, FerryError,
    RunRecord, RunResult, StandingState, SyncItemState, SyncOverview, SyncStanding, error_words,
};
use ferry_wire::State;
use ferry_wire::state::{LastRun, Need, Paused, Progress, Reason, SyncState};
use serde::Serialize;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

use crate::by_itself::sides;
use crate::folders::{How, Known};

/// The least time between two states.
const PAUSE: Duration = Duration::from_millis(100);

/// How often a standing is looked at with no event: one becomes due or
/// overdue by the clock alone.
const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// A run under way.
#[derive(Debug, Default)]
struct Run {
    sync_id: i64,
    progress: Progress,
    /// Bytes of the items that are finished.
    finished: u64,
    /// The items under way: their size, and how far each is.
    items: HashMap<i64, (u64, u64)>,
}

#[derive(Debug, Default)]
struct Live {
    runs: HashMap<i64, Run>,
    /// What was read of the syncs is out of date.
    stale: bool,
}

/// Keeps the newest state for whoever watches.
pub(crate) struct Keeper {
    core: Arc<Core>,
    known: Known,
    live: Mutex<Live>,
    newest: watch::Sender<Option<Arc<State>>>,
    changed: Notify,
    over: CancellationToken,
    subscription: OnceLock<Arc<EventSubscription>>,
}

impl Keeper {
    /// Begins to listen to the core. Call it inside the runtime.
    pub(crate) fn start(core: &Arc<Core>, known: &Known) -> Result<Arc<Self>, FerryError> {
        let keeper = Arc::new(Self {
            core: Arc::clone(core),
            known: Arc::clone(known),
            live: Mutex::default(),
            newest: watch::Sender::new(None),
            changed: Notify::new(),
            over: CancellationToken::new(),
            subscription: OnceLock::new(),
        });
        let listener: Arc<dyn EventListener> = Arc::clone(&keeper) as _;
        let _ = keeper.subscription.set(core.subscribe(listener)?);
        tokio::spawn(Arc::clone(&keeper).keep());
        Ok(keeper)
    }

    /// The newest state, from now on. Empty until it has been read.
    pub(crate) fn watch(&self) -> watch::Receiver<Option<Arc<State>>> {
        if self.newest.receiver_count() == 0 {
            // Nobody kept it up to date.
            self.newest.send_replace(None);
        }
        let watching = self.newest.subscribe();
        self.touch();
        watching
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The syncs must be read again.
    fn touch(&self) {
        self.live().stale = true;
        self.changed.notify_one();
    }

    async fn keep(self: Arc<Self>) {
        let mut syncs = Vec::new();
        loop {
            tokio::select! {
                biased;
                () = self.over.cancelled() => return,
                () = self.changed.notified() => {}
                () = tokio::time::sleep(LOOK_AGAIN),
                    if self.newest.receiver_count() > 0 => self.live().stale = true,
            }
            if self.newest.receiver_count() == 0 {
                continue;
            }
            let stale = std::mem::take(&mut self.live().stale);
            if stale {
                match read(&self.core, &self.known).await {
                    Ok(read) => syncs = read,
                    // Read again with the next event, or in a minute. What
                    // was there stays.
                    Err(_) => self.live().stale = true,
                }
            }
            let now = Arc::new(self.with_progress(&syncs));
            self.newest.send_if_modified(|newest| {
                let differs = newest.as_ref() != Some(&now);
                if differs {
                    *newest = Some(now);
                }
                differs
            });
            tokio::time::sleep(PAUSE).await;
        }
    }

    fn with_progress(&self, syncs: &[SyncState]) -> State {
        let mut live = self.live();
        // A run whose end was missed is not under way for ever.
        live.runs.retain(|_, run| {
            syncs
                .iter()
                .any(|sync| sync.id == run.sync_id && sync.standing == "running")
        });
        State {
            syncs: syncs
                .iter()
                .map(|sync| {
                    let mut sync = sync.clone();
                    sync.progress = live
                        .runs
                        .values()
                        .find(|run| run.sync_id == sync.id)
                        .map(|run| run.progress.clone());
                    (sync.id, sync)
                })
                .collect(),
        }
    }
}

impl EventListener for Keeper {
    fn on_event(&self, event: Event) {
        let mut live = self.live();
        let Live { runs, stale } = &mut *live;
        match event {
            Event::SyncRunStarted {
                run_id, sync_id, ..
            } => {
                let progress = Progress {
                    run_id,
                    comparing: true,
                    ..Progress::default()
                };
                runs.insert(
                    run_id,
                    Run {
                        sync_id,
                        progress,
                        ..Run::default()
                    },
                );
                *stale = true;
            }
            Event::SyncPairScanning { run_id, .. } => {
                let Some(run) = runs.get_mut(&run_id) else {
                    return;
                };
                run.progress.comparing = true;
            }
            Event::SyncPairPlanned {
                run_id, summary, ..
            } => {
                let Some(run) = runs.get_mut(&run_id) else {
                    return;
                };
                run.progress.comparing = false;
                run.progress.items_total += summary.changes;
                run.progress.bytes_total += summary.bytes_to_target + summary.bytes_to_hub;
            }
            Event::SyncItemStarted {
                run_id,
                item_id,
                path,
                bytes,
                ..
            } => {
                let Some(run) = runs.get_mut(&run_id) else {
                    return;
                };
                run.progress.path = Some(path);
                run.items.insert(item_id, (bytes, 0));
            }
            Event::SyncItemProgress {
                run_id,
                item_id,
                bytes_done,
                ..
            } => {
                let Some(run) = runs.get_mut(&run_id) else {
                    return;
                };
                if let Some(item) = run.items.get_mut(&item_id) {
                    item.1 = bytes_done;
                }
                run.count();
            }
            Event::SyncItemFinished {
                run_id,
                item_id,
                state,
                ..
            } => {
                let Some(run) = runs.get_mut(&run_id) else {
                    return;
                };
                if let Some((bytes, _)) = run.items.remove(&item_id) {
                    run.progress.items_done += 1;
                    if state == SyncItemState::Done {
                        run.finished += bytes;
                    }
                }
                run.count();
            }
            Event::SyncRunFinished { run_id, .. } => {
                runs.remove(&run_id);
                *stale = true;
            }
            Event::SyncsChanged
            | Event::SyncConflictRaised { .. }
            | Event::DefinitionsChanged { .. }
            | Event::ConnectionStateChanged { .. }
            | Event::EnvironmentChanged { .. }
            | Event::SettingChanged { .. }
            | Event::VaultUnlocked { .. }
            | Event::VaultLocked { .. }
            | Event::NoticesWaiting { .. }
            | Event::Missed { .. } => *stale = true,
            Event::Stopped => self.over.cancel(),
            _ => return,
        }
        drop(live);
        self.changed.notify_one();
    }
}

impl Run {
    fn count(&mut self) {
        self.progress.bytes_done =
            self.finished + self.items.values().map(|(_, done)| done).sum::<u64>();
    }
}

/// The word `--json` has for a value.
fn word<T: Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn reason(code: &str) -> Reason {
    Reason {
        code: code.to_owned(),
        words: Some(words_or(code)).filter(|words| words != code),
    }
}

/// How every sync is, in their order, all but how far a run is. It reads
/// what is known and asks no server.
///
/// # Errors
///
/// When the core has stopped, or its database cannot be read.
pub async fn read(core: &Core, known: &Known) -> Result<Vec<SyncState>, FerryError> {
    let known = known.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let pauses = core.pauses();
    let standings: HashMap<i64, SyncStanding> = core
        .sync_standings()
        .await?
        .into_iter()
        .map(|standing| (standing.sync_id, standing))
        .collect();
    let mut all = Vec::new();
    for (position, overview) in core.syncs().await?.into_iter().enumerate() {
        // Removed between the two questions.
        let Some(standing) = standings.get(&overview.sync.id) else {
            continue;
        };
        let paused = pauses.of(overview.sync.id);
        let away = sides(&overview)
            .filter_map(|side| known.get(&side))
            .find(|how| **how == How::Away)
            .filter(|_| overview.sync.settings.enabled && !overview.running);
        let (last_run, before) = last_runs(core, &overview).await?;
        let cut_off = last_run
            .as_ref()
            .filter(|run| goes_on(run, standing))
            .map(|_| CUT_OFF);
        let waiting_for = cut_off.or(standing.waiting_for.as_deref());
        let needs = Needs {
            core,
            overview: &overview,
            standing,
            waiting_for,
            last_run: last_run.as_ref(),
            before: before.as_ref(),
            rests: paused.is_some() || away.is_some(),
        }
        .all()
        .await?;
        let failed = last_run.as_ref().map_or(0, |run| run.counts.failed);
        let mut folders: Vec<String> = sides(&overview)
            .filter_map(|side| known.get(&side))
            .filter(|how| **how != How::Away)
            .filter_map(|how| how.words())
            .collect();
        folders.dedup();
        all.push(SyncState {
            id: overview.sync.id,
            name: overview.sync.settings.name,
            position: u32::try_from(position).unwrap_or(u32::MAX),
            standing: if overview.running {
                word(StandingState::Running)
            } else if (away.is_some() && standing.state != StandingState::NeedsApproval)
                || cut_off.is_some()
            {
                word(StandingState::Waiting)
            } else {
                word(standing.state)
            },
            overdue: standing.overdue,
            waiting_for: match away {
                Some(how) => Some(Reason {
                    code: "folder_away".to_owned(),
                    words: how.words(),
                }),
                None => waiting_for.map(reason),
            },
            owed_since_ms: standing.owed_since_ms,
            retry_at_ms: standing.retry_at_ms.filter(|_| standing.trigger.is_some()),
            last_run: last_run.map(described),
            next_run_ms: standing.next_run_ms,
            progress: None,
            conflicts: overview.open_conflicts,
            problems: overview.issues + failed,
            paused: paused.map(|pause| Paused {
                until_ms: pause.until_ms,
            }),
            folders,
            needs,
        });
    }
    Ok(all)
}

/// The last run that ended, the newest one may be under way; and the one
/// before it, where that matters.
async fn last_runs(
    core: &Core,
    overview: &SyncOverview,
) -> Result<(Option<RunRecord>, Option<RunRecord>), FerryError> {
    match &overview.last_run {
        Some(run) if run.ended_ms.is_none() || run.result == Some(RunResult::DoneWithIssues) => {
            let runs = core.sync_runs(overview.sync.id, None, 3).await?.runs;
            let mut ended = runs.into_iter().filter(|run| run.ended_ms.is_some());
            Ok((ended.next(), ended.next()))
        }
        last => Ok((last.clone(), None)),
    }
}

/// The code of a run that its process died under.
const CUT_OFF: &str = "interrupted";

/// Whether a run that was cut off is made again by itself, and nothing else
/// holds it.
fn goes_on(run: &RunRecord, standing: &SyncStanding) -> bool {
    run.result == Some(RunResult::Failed)
        && run.error_code.as_deref() == Some(CUT_OFF)
        && standing.trigger.is_some()
        && matches!(
            standing.state,
            StandingState::Due | StandingState::Overdue | StandingState::Waiting
        )
}

fn described(run: RunRecord) -> LastRun {
    LastRun {
        id: run.id,
        started_ms: run.started_ms,
        ended_ms: run.ended_ms,
        result: run.result.map(word),
        why: run
            .error_code
            .as_deref()
            .or(run.detail.as_deref())
            .map(reason),
        files: run.counts.files_to_target + run.counts.files_to_hub,
        bytes: run.counts.bytes_to_target + run.counts.bytes_to_hub,
    }
}

fn counted(count: u64, one: &str, several: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {several}")
    }
}

/// After how long something that waits needs a person (SPEC §28.8).
const TOO_LONG_MS: i64 = 24 * 60 * 60 * 1000;

/// What the needs of one sync are read from.
struct Needs<'a> {
    core: &'a Core,
    overview: &'a SyncOverview,
    standing: &'a SyncStanding,
    /// What holds it, as a code.
    waiting_for: Option<&'a str>,
    last_run: Option<&'a RunRecord>,
    before: Option<&'a RunRecord>,
    /// It is paused, or a disk is away: it clears by itself, or when its
    /// person wants.
    rests: bool,
}

fn need(kind: &str, words: String, command: &[&str]) -> Need {
    Need {
        kind: kind.to_owned(),
        words,
        command: command.iter().map(|word| (*word).to_owned()).collect(),
    }
}

/// The words for a code, or the code.
fn words_or(code: &str) -> String {
    if code == CUT_OFF {
        return "The last run was cut off. It goes on by itself.".to_owned();
    }
    error_words(code.to_owned()).unwrap_or_else(|| code.to_owned())
}

/// Whether a code is one of these, in the words of a store or of the table,
/// with the side it is of or without.
fn is_one(code: &str, of: &[&str]) -> bool {
    let code = code.split(':').next().unwrap_or(code);
    code.rsplit('.')
        .next()
        .is_some_and(|last| of.contains(&last.replace('-', "_").as_str()))
}

/// Whether a computer's files are no longer reached the way they were: a
/// person says whether another way will do (SPEC §8.12), and no run does.
fn is_other_way(code: &str) -> bool {
    is_one(code, &["files_another_way", "files_failed"])
}

/// Whether nobody has accepted the key that a computer shows.
fn is_host_key(code: &str) -> bool {
    is_one(code, &["host_key_unknown", "host_key_changed"]) || code.contains("ssh.host-key.")
}

/// Whether a code says that a server wants another sign-in.
fn is_sign_in(code: &str) -> bool {
    code.strip_prefix("store.")
        .unwrap_or(code)
        .split([':', '.'])
        .next()
        == Some("auth")
}

impl Needs<'_> {
    /// What of a sync needs a person, the most pressing first, with the
    /// command for each (SPEC §28.8).
    async fn all(&self) -> Result<Vec<Need>, FerryError> {
        let (overview, standing) = (self.overview, self.standing);
        let name = overview.sync.settings.name.as_str();
        let mut needs = Vec::new();
        if standing.state == StandingState::NeedsApproval {
            let why = self
                .core
                .pending_approval_detail(overview.sync.id)
                .await?
                .map(|pending| {
                    pending
                        .guards
                        .into_iter()
                        .map(|stopped| stopped.guard.message)
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .filter(|why| !why.is_empty())
                .unwrap_or_else(|| "needs approval".to_owned());
            needs.push(need("approval", why, &["sync", "plan", name]));
        }
        needs.extend(self.stuck().await?);
        if overview.open_conflicts > 0 {
            let words = counted(overview.open_conflicts, "conflict", "conflicts");
            needs.push(need("conflicts", words, &["sync", "conflicts", name]));
        }
        // Once is no reason: a file that was being written is taken by the
        // next run.
        let with_problems = |run: Option<&RunRecord>| {
            run.is_some_and(|run| run.result == Some(RunResult::DoneWithIssues))
        };
        if with_problems(self.last_run)
            && with_problems(self.before)
            && let Some(run) = self.last_run
            && let count = overview.issues + self.failed_twice().await?
            && count > 0
        {
            let words = format!("{} could not be copied", counted(count, "file", "files"));
            let run = run.id.to_string();
            let command = ["sync", "history", name, "--run", &run];
            needs.push(need("problems", words, &command));
        }
        Ok(needs)
    }

    /// How many files failed in the last run and in the one before it. On a
    /// busy computer some file is open at any time, and never the same one.
    async fn failed_twice(&self) -> Result<u64, FerryError> {
        /// As many as are compared by name.
        const MOST: u32 = 1000;
        let mut both = Vec::new();
        let mut fewest = u64::MAX;
        for run in [self.last_run, self.before].into_iter().flatten() {
            fewest = fewest.min(run.counts.failed);
            if run.counts.failed == 0 {
                return Ok(0);
            }
            let failed = Some(SyncItemState::Failed);
            let page = self.core.sync_run_items(run.id, failed, None, None, MOST);
            let items = page.await?.items.into_iter();
            both.push(
                items
                    .map(|item| (item.pair_id, item.path))
                    .collect::<HashSet<_>>(),
            );
        }
        let [last, before] = both.as_slice() else {
            return Ok(0);
        };
        if fewest > u64::from(MOST) {
            return Ok(fewest);
        }
        Ok(last.intersection(before).count() as u64)
    }

    /// What keeps the sync from running, if a person must do something
    /// about it. One thing: the others follow from it.
    async fn stuck(&self) -> Result<Option<Need>, FerryError> {
        let name = self.overview.sync.settings.name.as_str();
        let waits = self.waiting_for;
        let failed = self.last_run.filter(|run| {
            run.result == Some(RunResult::Failed)
                // Stopped by a person: nobody needs to be told.
                && run.detail.as_deref() != Some("cancelled")
                && waits != Some(CUT_OFF)
                // Its folder went away under it: it waits for that.
                && !(self.rests && run.error_code.as_deref() == Some("not_found"))
        });
        let failed_by = failed.and_then(|run| run.error_code.as_deref());
        if let Some(code) = waits.filter(|code| code.starts_with("locked")) {
            let Some(vault) = self.vault().await? else {
                return Ok(Some(need("vault", words_or(code), &["sync", "run", name])));
            };
            let words = format!("the vault \"{vault}\" is locked");
            return Ok(Some(need("vault", words, &["vault", "unlock", &vault])));
        }
        if let Some(code) = waits.filter(|code| is_one(code, &["folder_not_picked"])) {
            let command = match self.not_picked().await? {
                Some(location) => need(
                    "folder",
                    words_or(code),
                    &["location", "pick", &location, "FOLDER"],
                ),
                None => need("folder", words_or(code), &["location", "list"]),
            };
            return Ok(Some(command));
        }
        let codes = || waits.into_iter().chain(failed_by);
        let connections = self.connections().await?;
        // What a run met, unless somebody has changed the connection since
        // (the next run tells then), or what is known of the connection.
        let changed_since = failed.and_then(|run| run.ended_ms).is_some_and(|ended| {
            connections
                .iter()
                .any(|connection| connection.updated_ms > ended)
        });
        type Is = fn(&str) -> bool;
        for (is, kind, verb) in [
            (is_other_way as Is, "other_way", "files"),
            (is_host_key, "host_key", "trust"),
        ] {
            let known = connections
                .iter()
                .filter(|_| failed.is_some() || waits.is_some())
                .find_map(|one| Some((one, one.state_code.as_deref().filter(|code| is(code))?)));
            let met = codes()
                .find(|code| is(code) && !changed_since)
                .and_then(|code| {
                    let mut computers = connections.iter();
                    let one = computers.find(|one| one.kind == ConnectionKind::Ssh)?;
                    Some((one, code))
                });
            if let Some((connection, code)) = known.or(met) {
                let command = ["connection", verb, connection.name.as_str()];
                return Ok(Some(need(kind, words_or(code), &command)));
            }
        }
        if let Some(code) = codes().find(|code| is_sign_in(code)) {
            let mut command = vec!["secrets", "ask"];
            if let [only] = connections.as_slice() {
                command.push(only.name.as_str());
            }
            return Ok(Some(need("sign_in", words_or(code), &command)));
        }
        if failed.is_some() && !changed_since {
            let words = failed_by.map_or_else(|| "the last run failed".to_owned(), words_or);
            return Ok(Some(need("failed", words, &["sync", "history", name])));
        }
        let since = self.standing.owed_since_ms;
        if let (Some(code), Some(since), false) = (waits, since, self.rests) {
            let days = (crate::now_ms() - since) / TOO_LONG_MS;
            if days >= 1 {
                let days = counted(days.unsigned_abs(), "day", "days");
                let words = format!("waiting for {days}: {}", words_or(code));
                return Ok(Some(need("waiting", words, &["sync", "run", name])));
            }
        }
        Ok(None)
    }

    /// The vault the sync waits for, by name.
    async fn vault(&self) -> Result<Option<String>, FerryError> {
        let locations = self.core.locations().await?;
        let used: Vec<i64> = sides(self.overview)
            .filter_map(|side| locations.iter().find(|location| location.id == side))
            .filter_map(|location| location.vault_id)
            .collect();
        let vaults = self.core.vaults().await?;
        let mut shut: Vec<_> = vaults
            .into_iter()
            .filter(|status| used.contains(&status.vault.id))
            .filter(|status| !status.unlocked || status.skipping_unreadable)
            .collect();
        // One whose password is kept opens by itself.
        shut.sort_by_key(|status| status.vault.unattended);
        Ok(shut.into_iter().next().map(|status| status.vault.name))
    }

    /// The folder that came with a backup and was not picked here yet.
    async fn not_picked(&self) -> Result<Option<String>, FerryError> {
        let locations = self.core.locations().await?;
        let of = |id: i64| locations.iter().find(|location| location.id == id);
        Ok(sides(self.overview)
            .filter_map(of)
            .filter_map(|side| side.parent_location_id.and_then(of).or(Some(side)))
            .find(|location| location.waits_to_be_picked)
            .map(|location| location.name.clone()))
    }

    /// The connections the sync uses.
    async fn connections(&self) -> Result<Vec<ConnectionRecord>, FerryError> {
        let locations = self.core.locations().await?;
        let used: Vec<i64> = sides(self.overview)
            .filter_map(|side| locations.iter().find(|location| location.id == side))
            .filter_map(|location| location.connection_id)
            .collect();
        let mut connections = self.core.connections().await?;
        connections.retain(|connection| used.contains(&connection.id));
        Ok(connections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_sign_in_is_known_by_its_code() {
        for code in ["auth", "store.auth", "auth:target", "store.auth.expired"] {
            assert!(is_sign_in(code), "{code}");
        }
        for code in ["store.unreachable", "authority", "git.auth"] {
            assert!(!is_sign_in(code), "{code}");
        }
    }

    #[test]
    fn what_a_person_has_to_say_about_a_computer_is_known_by_its_code() {
        for code in [
            "files_another_way",
            "unsupported.files_another_way:target",
            "store.ssh.files-another-way",
            "store.ssh.files-failed",
        ] {
            assert!(is_other_way(code) && !is_host_key(code), "{code}");
        }
        for code in ["store.ssh.host-key.unknown", "auth.host_key_changed:hub"] {
            assert!(is_host_key(code) && !is_other_way(code), "{code}");
        }
        for code in ["store.ssh.no-files", "unreachable", "auth"] {
            assert!(!is_other_way(code) && !is_host_key(code), "{code}");
        }
    }
}
