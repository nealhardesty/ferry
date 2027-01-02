//! Syncs that run with nobody there (SPEC §28.6).
//!
//! The core knows which sync is owed a run and may have it now; a folder's
//! change it runs by itself once the folder is quiet. What is here is what
//! a phone's system would do: to look when the time has come, to notice
//! that the computer slept or that a folder is back, and to keep an eye on
//! the folders.
//!
//! Between events there is one look at the clock a minute, and one at
//! whether the folders are still there.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ferry_ffi::{
    Core, Event, EventListener, EventSubscription, FerryError, LocationKind, RunTrigger,
    StandingState, SyncOverview, SyncTrigger,
};
use tokio::sync::Notify;

use crate::folders::{Folders, Known, LOOK_EVERY, Listener, Tell, Wanted};
use crate::system::{Circumstances, TheSystem, ThisComputer, Wants, Watching};

/// How many syncs run at once (SPEC §28.6).
pub const AT_ONCE: usize = 3;

/// How often the clock is looked at.
const MINUTE: Duration = Duration::from_secs(60);

/// How long after something happened the syncs are looked at, so that much
/// at once is one look.
const GATHER: Duration = Duration::from_millis(100);

/// By how much the clock and the time that the computer was awake may
/// differ before it slept, or somebody set the clock.
const JUMP_MS: i64 = 20_000;

/// How often the distance from UTC is looked at when nothing is due.
const OFFSET: Duration = Duration::from_secs(15 * 60);

/// The time.
pub trait Clock: Send + Sync + 'static {
    /// As people have it, in Unix milliseconds.
    fn now_ms(&self) -> i64;
    /// How long this computer has been awake, from any beginning.
    fn awake(&self) -> Duration;
    /// The local time's distance from UTC, in minutes east, when that can
    /// be found out.
    fn utc_offset_minutes(&self) -> Option<i32>;
}

/// This computer's clock.
pub struct SystemClock {
    began: Instant,
    offset: fn() -> Option<i32>,
}

impl SystemClock {
    /// A clock that asks `offset` for the distance from UTC.
    #[must_use]
    pub fn new(offset: fn() -> Option<i32>) -> Self {
        Self {
            began: Instant::now(),
            offset,
        }
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        crate::now_ms()
    }

    fn awake(&self) -> Duration {
        // Stands still while a Mac or a Linux computer sleeps.
        self.began.elapsed()
    }

    fn utc_offset_minutes(&self) -> Option<i32> {
        (self.offset)()
    }
}

/// What syncs that run by themselves need of the computer.
pub struct Parts {
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// Power, network, Tailscale.
    pub circumstances: Arc<dyn Circumstances>,
    /// Makes what watches folders.
    pub watching: Box<dyn FnOnce(Listener) -> Box<dyn Watching> + Send>,
    /// How often a folder is looked at that cannot be watched.
    pub look_every: Duration,
    /// How often the clock is looked at.
    pub minute: Duration,
    /// Where to say how each folder is kept an eye on.
    pub known: Known,
    /// Held by whoever states other circumstances for a while.
    pub stated: Arc<tokio::sync::Mutex<()>>,
    /// Called when a run has ended and none is under way.
    pub at_rest: Box<dyn Fn() + Send + Sync>,
    /// The vaults that somebody opened and that stay open.
    pub held: Box<dyn Fn() -> BTreeSet<i64> + Send + Sync>,
}

impl Parts {
    /// Those of this computer.
    #[must_use]
    pub fn of_this_computer(offset: fn() -> Option<i32>) -> Self {
        Self {
            clock: Arc::new(SystemClock::new(offset)),
            circumstances: Arc::new(ThisComputer),
            watching: Box::new(|listener| Box::new(TheSystem::new(listener))),
            look_every: LOOK_EVERY,
            minute: MINUTE,
            known: Known::default(),
            stated: Arc::default(),
            at_rest: Box::new(|| ()),
            held: Box::new(BTreeSet::new),
        }
    }
}

/// What happened since the last look.
#[derive(Default)]
struct Happened {
    /// The setup may be another one.
    setup: bool,
    /// A run ended.
    run_ended: bool,
    /// The locations whose folder is there again, or is another one.
    back: BTreeSet<i64>,
    /// Those whose folder is not there.
    away: BTreeSet<i64>,
    /// The vaults that were unlocked, also those that were open already: a
    /// command that skips damaged files has one to itself for a while.
    unlocked: BTreeSet<i64>,
}

struct Inbox {
    core: Arc<Core>,
    happened: Mutex<Happened>,
    something: Notify,
}

impl Inbox {
    fn happened(&self) -> MutexGuard<'_, Happened> {
        self.happened.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Tell for Inbox {
    fn changed(&self, location: i64, paths: Option<Vec<String>>) {
        self.core.note_reported(location, paths.as_deref());
    }

    fn away(&self, locations: BTreeSet<i64>) {
        self.core.note_away(locations.clone());
        let mut happened = self.happened();
        let back = &happened.away - &locations;
        happened.back.extend(back);
        happened.away = locations;
        drop(happened);
        self.something.notify_one();
    }

    fn exchanged(&self, location: i64) {
        self.happened().back.insert(location);
        self.something.notify_one();
    }
}

impl EventListener for Inbox {
    fn on_event(&self, event: Event) {
        match event {
            Event::SyncsChanged | Event::DefinitionsChanged { .. } | Event::Missed { .. } => {
                self.happened().setup = true;
            }
            Event::SyncRunFinished { .. } => self.happened().run_ended = true,
            Event::VaultUnlocked { vault_id } => {
                self.happened().unlocked.insert(vault_id);
            }
            Event::EnvironmentChanged { .. }
            | Event::SettingChanged { .. }
            | Event::VaultLocked { .. } => {}
            _ => return,
        }
        self.something.notify_one();
    }
}

/// What starts syncs by itself. Its work is [`ByItself::run`].
pub struct ByItself {
    core: Arc<Core>,
    inbox: Arc<Inbox>,
    _subscription: Arc<EventSubscription>,
    folders: Folders,
    clock: Arc<dyn Clock>,
    circumstances: Arc<dyn Circumstances>,
    minute: Duration,
    stated: Arc<tokio::sync::Mutex<()>>,
    at_rest: Box<dyn Fn() + Send + Sync>,
    held: Box<dyn Fn() -> BTreeSet<i64> + Send + Sync>,
    /// The locations in a vault that a sync can open at the moment.
    open: BTreeSet<i64>,
    syncs: Vec<SyncOverview>,
    wanted: Vec<Wanted>,
    wants: Wants,
    /// The syncs owed a run because their disk is back.
    missed: BTreeSet<i64>,
    /// When the distance from UTC was last looked at.
    offset_at: Option<Duration>,
}

/// The two times, to compare with a later look.
#[derive(Clone, Copy)]
struct Looked {
    now_ms: i64,
    awake: Duration,
}

impl Looked {
    fn at(clock: &dyn Clock) -> Self {
        Self {
            now_ms: clock.now_ms(),
            awake: clock.awake(),
        }
    }

    /// Whether between the two looks more or less time went by than this
    /// computer was awake for.
    fn jumped_to(self, later: Self) -> bool {
        let awake = later.awake.saturating_sub(self.awake).as_millis();
        let awake = i64::try_from(awake).unwrap_or(i64::MAX);
        (later.now_ms - self.now_ms - awake).abs() > JUMP_MS
    }
}

/// The locations a sync has a folder in.
pub(crate) fn sides(sync: &SyncOverview) -> impl Iterator<Item = i64> + '_ {
    let others = sync.targets.iter().filter(|target| target.enabled);
    std::iter::once(sync.sync.settings.hub_location_id)
        .chain(others.map(|target| target.location_id))
}

/// Whether nothing happens at this by itself.
fn needs_somebody(when: &SyncTrigger) -> bool {
    matches!(
        when,
        SyncTrigger::Manual | SyncTrigger::OnOpen | SyncTrigger::Automation
    )
}

/// Whether a sync is switched on and has a trigger that needs nobody.
fn runs_by_itself(sync: &SyncOverview) -> bool {
    let settings = &sync.sync.settings;
    settings.enabled && !settings.triggers.iter().all(needs_somebody)
}

impl ByItself {
    /// Begins to keep an eye on the folders. Call it inside the runtime.
    ///
    /// # Errors
    ///
    /// When the core has stopped, or no thread can be started.
    pub fn start(core: &Arc<Core>, parts: Parts) -> Result<Self, FerryError> {
        let inbox = Arc::new(Inbox {
            core: Arc::clone(core),
            happened: Mutex::new(Happened {
                setup: true,
                ..Happened::default()
            }),
            something: Notify::new(),
        });
        let listener: Arc<dyn EventListener> = Arc::clone(&inbox) as _;
        let subscription = core.subscribe(listener)?;
        let tell: Arc<dyn Tell> = Arc::clone(&inbox) as _;
        let folders = Folders::start(parts.watching, tell, parts.known, parts.look_every)
            .map_err(|error| FerryError::internal("daemon.folders", error))?;
        Ok(Self {
            core: Arc::clone(core),
            inbox,
            _subscription: subscription,
            folders,
            clock: parts.clock,
            circumstances: parts.circumstances,
            minute: parts.minute,
            stated: parts.stated,
            at_rest: parts.at_rest,
            held: parts.held,
            open: BTreeSet::new(),
            syncs: Vec::new(),
            wanted: Vec::new(),
            wants: Wants::default(),
            missed: BTreeSet::new(),
            offset_at: None,
        })
    }

    /// Runs what is due when it is due, for as long as it is let.
    pub async fn run(mut self) {
        let mut before = Looked::at(self.clock.as_ref());
        // When the folders and the circumstances were last looked at.
        let mut around = before.awake;
        let mut jumped = false;
        loop {
            let next = match self.look(jumped).await {
                Ok(next) => next,
                Err(error) => {
                    self.note(&format!("not looked: {}", error.detail().code));
                    None
                }
            };
            loop {
                // A time that has passed is no time to wait for: what is
                // owed then waits for something else to happen.
                let until = next
                    .and_then(|at| u64::try_from(at - self.clock.now_ms()).ok())
                    .map_or(self.minute, |ms| {
                        Duration::from_millis(ms.saturating_add(10)).min(self.minute)
                    });
                let told = tokio::select! {
                    () = self.inbox.something.notified() => {
                        tokio::time::sleep(GATHER).await;
                        true
                    }
                    () = tokio::time::sleep(until) => false,
                };
                let now = Looked::at(self.clock.as_ref());
                jumped = before.jumped_to(now);
                before = now;
                if jumped {
                    self.note("the computer slept, or its clock was set");
                }
                if jumped || now.awake.saturating_sub(around) >= self.minute {
                    around = now.awake;
                    self.folders.want(self.wanted.clone());
                    self.look_around().await;
                }
                if told || jumped || next.is_some_and(|at| at <= now.now_ms) {
                    break;
                }
            }
        }
    }

    fn note(&self, text: &str) {
        self.core.log_note("by-itself".to_owned(), text.to_owned());
    }

    /// Looks at every sync once, starts what is due, and says when the next
    /// one will be.
    async fn look(&mut self, jumped: bool) -> Result<Option<i64>, FerryError> {
        let (setup, run_ended, back) = {
            let mut happened = self.inbox.happened();
            let back = std::mem::take(&mut happened.back);
            let flags = (happened.setup, happened.run_ended);
            (happened.setup, happened.run_ended) = (false, false);
            (flags.0, flags.1, back)
        };
        if run_ended {
            if self.core.running_syncs().is_empty() {
                (self.at_rest)();
            }
            // It may have found a folder gone.
            self.folders.want(self.wanted.clone());
        }
        self.syncs = self.core.syncs().await?;
        if setup {
            self.read_setup().await?;
        }
        let mut due = self.core.due_syncs(false).await?;
        let by_the_clock = due.iter().any(|due| due.trigger == RunTrigger::Scheduled);
        if self.tell_offset(jumped || by_the_clock).await {
            // What is due at two o'clock is due at another moment now.
            due = self.core.due_syncs(false).await?;
        }
        let mut start: Vec<(i64, RunTrigger)> = due
            .into_iter()
            .map(|due| (due.sync_id, due.trigger))
            .collect();
        let opened = self.opened().await?;
        let pauses = self.core.pauses();
        let standings = self.core.sync_standings().await?;
        for standing in &standings {
            let id = standing.sync_id;
            if pauses.of(id).is_some() {
                continue;
            }
            let Some(sync) = self.syncs.iter().find(|sync| sync.sync.id == id) else {
                continue;
            };
            // A disk is back: one run, for whatever it missed. That also
            // answers a run that stopped because its folder was empty.
            if runs_by_itself(sync) && sides(sync).any(|side| back.contains(&side)) {
                self.missed.insert(id);
            }
            // The vault it waited for has been opened, or its password kept.
            if standing.trigger.is_some()
                && standing
                    .waiting_for
                    .as_deref()
                    .is_some_and(|code| code.starts_with("locked"))
                && sides(sync).any(|side| opened.contains(&side))
            {
                self.missed.insert(id);
            }
            if self.missed.contains(&id) {
                start.push((id, RunTrigger::Scheduled));
            }
            // A side that did not answer is left alone for a while. That is
            // over when the computer wakes, perhaps somewhere else.
            if jumped
                && standing.state == StandingState::Waiting
                && standing.retry_at_ms.is_some()
                && let Some(trigger) = standing.trigger
            {
                start.push((id, trigger));
            }
        }
        for (id, trigger) in start {
            if self.begin(id, trigger) {
                self.missed.remove(&id);
            }
        }
        let times = standings.iter().filter_map(|standing| {
            match (standing.retry_at_ms, standing.next_run_ms) {
                (Some(retry), _) if standing.trigger.is_some() => Some(retry),
                (_, next) => next,
            }
        });
        let mut repositories = None;
        if pauses.all.is_none() {
            // What changed while nobody watched is looked for once.
            let look = setup || jumped || !back.is_empty();
            self.core.start_due_repos(look).await?;
            repositories = self.core.next_repo_look();
        }
        Ok(times.chain(pauses.next_end()).chain(repositories).min())
    }

    /// The locations in a vault that no sync could open at the last look,
    /// and one can now.
    async fn opened(&mut self) -> Result<BTreeSet<i64>, FerryError> {
        // A run under way may have found one locked before it was unlocked
        // and not have said so yet: then this is asked again when it ends.
        let unlocked = if self.core.running_syncs().is_empty() {
            std::mem::take(&mut self.inbox.happened().unlocked)
        } else {
            self.inbox.happened().unlocked.clone()
        };
        let mut vaults = (self.held)();
        for status in self.core.vaults().await? {
            if status.vault.unattended {
                vaults.insert(status.vault.id);
            }
            if status.skipping_unreadable {
                // To a sync it is locked, until the command has ended.
                vaults.remove(&status.vault.id);
            }
        }
        let mut again = BTreeSet::new();
        let open = if vaults.is_empty() {
            BTreeSet::new()
        } else {
            let locations = self.core.locations().await?;
            let mut open = BTreeSet::new();
            for location in locations {
                let Some(vault) = location.vault_id.filter(|id| vaults.contains(id)) else {
                    continue;
                };
                open.insert(location.id);
                if unlocked.contains(&vault) {
                    again.insert(location.id);
                }
            }
            open
        };
        let opened = &(&open - &self.open) | &again;
        self.open = open;
        Ok(opened)
    }

    /// Starts a run if there is room, and no run has one of its folders.
    /// What cannot start now is looked at again when a run ends. Whether it
    /// has started.
    fn begin(&self, id: i64, trigger: RunTrigger) -> bool {
        let running: Vec<i64> = self
            .core
            .running_syncs()
            .iter()
            .map(|run| run.sync_id())
            .collect();
        let find = |id: i64| self.syncs.iter().find(|sync| sync.sync.id == id);
        let Some(sync) = find(id) else {
            return false;
        };
        let shares = |other: &i64| {
            find(*other)
                .is_some_and(|other| sides(other).any(|side| sides(sync).any(|s| s == side)))
        };
        if running.len() >= AT_ONCE || running.contains(&id) || running.iter().any(shares) {
            return false;
        }
        match self.core.start_sync(id, trigger) {
            Ok(_) => true,
            Err(error) => {
                self.note(&format!("sync {id} not started: {}", error.detail().code));
                false
            }
        }
    }

    /// Tells the core the distance from UTC, when `now` or when it has not
    /// been looked at for a while. Whether it is another one.
    async fn tell_offset(&mut self, now: bool) -> bool {
        let awake = self.clock.awake();
        let lately = self
            .offset_at
            .is_some_and(|at| awake.saturating_sub(at) < OFFSET);
        if lately && !now {
            return false;
        }
        self.offset_at = Some(awake);
        let clock = Arc::clone(&self.clock);
        let asked = tokio::task::spawn_blocking(move || clock.utc_offset_minutes()).await;
        let Ok(Some(minutes)) = asked else {
            return false;
        };
        self.core.set_utc_offset_minutes(minutes);
        true
    }

    /// What of the setup matters here: the folders to keep an eye on, and
    /// what the conditions ask for.
    async fn read_setup(&mut self) -> Result<(), FerryError> {
        let on: Vec<&SyncOverview> = self
            .syncs
            .iter()
            .filter(|sync| sync.sync.settings.enabled)
            .collect();
        let on_change = |sync: &&&SyncOverview| {
            let when = &sync.sync.settings.triggers;
            when.iter()
                .any(|when| matches!(when, SyncTrigger::OnChange { .. }))
        };
        let watched: BTreeSet<i64> = on
            .iter()
            .filter(on_change)
            .flat_map(|sync| sides(sync))
            .collect();
        let used: BTreeSet<i64> = on
            .iter()
            .filter(|sync| runs_by_itself(sync))
            .flat_map(|sync| sides(sync))
            .collect();
        let locations = self.core.locations().await?;
        let vaults = self.core.vaults().await?;
        let mut wanted = Vec::new();
        for id in used {
            let find = |id: i64| locations.iter().find(|location| location.id == id);
            let Some(location) = find(id) else { continue };
            let (folder, by_name) = match location.kind {
                LocationKind::Device => (location, true),
                LocationKind::Vault => {
                    // What changes there is encrypted, names too.
                    let vault = vaults
                        .iter()
                        .find(|vault| Some(vault.vault.id) == location.vault_id);
                    match vault.and_then(|vault| find(vault.vault.storage_location_id)) {
                        Some(storage) if storage.kind == LocationKind::Device => (storage, false),
                        _ => continue,
                    }
                }
                _ => continue,
            };
            wanted.push(Wanted {
                location: id,
                folder: PathBuf::from(&folder.path),
                by_name,
                changes: watched.contains(&id),
            });
        }
        for repo in self.core.repos().await? {
            let when = self.core.repo_when(repo.id)?;
            if when.iter().all(needs_somebody) {
                continue;
            }
            let changes = when
                .iter()
                .any(|when| matches!(when, SyncTrigger::OnChange { .. }));
            // It may be a folder of a sync too.
            let known = wanted
                .iter_mut()
                .find(|known| known.location == repo.location_id);
            match known {
                Some(known) => known.changes |= changes,
                None => wanted.push(Wanted {
                    location: repo.location_id,
                    folder: PathBuf::from(&repo.path),
                    by_name: true,
                    changes,
                }),
            }
        }
        let mut wants = Wants::default();
        for sync in on {
            let Some(conditions) = &sync.sync.settings.conditions else {
                continue;
            };
            wants.power |= conditions.charging || conditions.not_low_power;
            wants.network |= !conditions.wifi_names.is_empty();
            wants.tailscale |= conditions.tailscale;
        }
        self.wants = wants;
        self.wanted = wanted;
        self.folders.want(self.wanted.clone());
        self.look_around().await;
        Ok(())
    }

    /// Finds out the computer's circumstances, if a condition asks for them.
    async fn look_around(&self) {
        if !self.wants.any() {
            return;
        }
        // Somebody tries others out at the moment; in a minute, then.
        let Ok(_alone) = self.stated.try_lock() else {
            return;
        };
        let (look, wants) = (Arc::clone(&self.circumstances), self.wants);
        if let Ok(now) = tokio::task::spawn_blocking(move || look.look(wants)).await
            && now != self.core.environment()
        {
            self.core.report_environment(now);
        }
    }
}

#[cfg(test)]
mod tests;
