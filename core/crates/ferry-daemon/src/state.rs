//! How every sync is, kept up to date from the core's events
//! (ARCHITECTURE §15.3).
//!
//! The events say *that* something changed; what it is now is read from the
//! core, from the same records that `--json` prints. Only how far a run is
//! comes from the events themselves. Nothing is read while nobody watches,
//! and never more than ten times a second.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use ferry_ffi::{
    Core, Event, EventListener, EventSubscription, FerryError, RunRecord, StandingState,
    SyncItemState, SyncOverview, SyncStanding, error_words,
};
use ferry_wire::State;
use ferry_wire::state::{LastRun, Need, Progress, Reason, SyncState};
use serde::Serialize;
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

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
    live: Mutex<Live>,
    newest: watch::Sender<Option<Arc<State>>>,
    changed: Notify,
    over: CancellationToken,
    subscription: OnceLock<Arc<EventSubscription>>,
}

impl Keeper {
    /// Begins to listen to the core. Call it inside the runtime.
    pub(crate) fn start(core: &Arc<Core>) -> Result<Arc<Self>, FerryError> {
        let keeper = Arc::new(Self {
            core: Arc::clone(core),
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
                match read(&self.core).await {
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
        words: error_words(code.to_owned()),
    }
}

async fn read(core: &Core) -> Result<Vec<SyncState>, FerryError> {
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
        let last_run = last_run(core, &overview).await?;
        let needs = needs(core, &overview, standing, last_run.as_ref()).await?;
        all.push(SyncState {
            id: overview.sync.id,
            name: overview.sync.settings.name,
            position: u32::try_from(position).unwrap_or(u32::MAX),
            standing: if overview.running {
                word(StandingState::Running)
            } else {
                word(standing.state)
            },
            overdue: standing.overdue,
            waiting_for: standing.waiting_for.as_deref().map(reason),
            last_run: last_run.map(described),
            next_run_ms: standing.next_run_ms,
            progress: None,
            conflicts: overview.open_conflicts,
            problems: overview.issues,
            needs,
        });
    }
    Ok(all)
}

/// The last run that ended: the newest one may be under way.
async fn last_run(core: &Core, overview: &SyncOverview) -> Result<Option<RunRecord>, FerryError> {
    match &overview.last_run {
        Some(run) if run.ended_ms.is_none() => Ok(core
            .sync_runs(overview.sync.id, None, 2)
            .await?
            .runs
            .into_iter()
            .find(|run| run.ended_ms.is_some())),
        last => Ok(last.clone()),
    }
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

/// What of a sync needs a person, with the command for each (SPEC §28.8).
async fn needs(
    core: &Core,
    overview: &SyncOverview,
    standing: &SyncStanding,
    last_run: Option<&RunRecord>,
) -> Result<Vec<Need>, FerryError> {
    let name = overview.sync.settings.name.as_str();
    let mut needs = Vec::new();
    let mut need = |kind: &str, words: String, command: &[&str]| {
        needs.push(Need {
            kind: kind.to_owned(),
            words,
            command: command.iter().map(|word| (*word).to_owned()).collect(),
        });
    };
    if standing.state == StandingState::NeedsApproval {
        let why = core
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
        need("approval", why, &["sync", "plan", name]);
    }
    if let Some(code) = standing
        .waiting_for
        .as_deref()
        .filter(|code| code.starts_with("locked"))
    {
        let words = error_words(code.to_owned()).unwrap_or_else(|| code.to_owned());
        need("vault", words, &["sync", "run", name]);
    }
    if overview.open_conflicts > 0 {
        let words = counted(overview.open_conflicts, "conflict", "conflicts");
        need("conflicts", words, &["sync", "conflicts", name]);
    }
    if let Some(run) = last_run
        && run.result == Some(ferry_ffi::RunResult::Failed)
        // Stopped by a person: nobody needs to be told.
        && run.detail.as_deref() != Some("cancelled")
    {
        let words = run
            .error_code
            .clone()
            .map(|code| error_words(code.clone()).unwrap_or(code))
            .unwrap_or_else(|| "the last run failed".to_owned());
        need("failed", words, &["sync", "history", name]);
    }
    if overview.issues > 0 {
        let words = format!(
            "{} could not be copied",
            counted(overview.issues, "file", "files")
        );
        let run = last_run.map(|run| run.id.to_string()).unwrap_or_default();
        need("problems", words, &["sync", "history", name, "--run", &run]);
    }
    Ok(needs)
}
