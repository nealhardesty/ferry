//! Syncs: making and changing them, and the engine behind them
//! (SPEC §5, §6; ARCHITECTURE §9.2, "Syncs").
//!
//! `ferry-engine` plans and applies. This file gives it the core's stores
//! (a vault's inside is a location like any other, so a vault can be a
//! hub or a target), forwards its events, and holds the records a sync is
//! described with. Runs, history, conflicts, trash and exclusions are in
//! `sync_runs.rs`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Instant;

use ferry_db::{LocationId, PairId, SyncId};
use ferry_engine::trigger::{Conditions, Schedule, Trigger, Triggers};
use ferry_engine::{Engine, EngineConfig};
use ferry_store::Store;
use serde::{Deserialize, Serialize};

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::ops::mirror;
use crate::runtime;
use crate::sync_runs::{RunRecord, RunResult};

mirror!(
    /// What a sync does (SPEC §5.2).
    SyncMode = ferry_db::SyncMode {
        /// The targets become the hub. Nothing flows back.
        Mirror,
        /// Changes flow both ways.
        TwoWay,
        /// New and changed files are added to the targets; nothing is
        /// ever deleted or overwritten by rule.
        AddOnly,
    }
);

mirror!(
    /// What a sync does when both sides changed a file (SPEC §6.7).
    ConflictRule = ferry_db::ConflictRule {
        /// Keep both, the target's under a conflict name.
        KeepBoth,
        /// The newer file wins; the other goes to trash.
        NewestWins,
        /// The hub's wins.
        HubWins,
        /// The target's wins.
        TargetWins,
    }
);

mirror!(
    /// One side of a sync's pair.
    SyncSide = ferry_db::Side {
        /// The hub.
        Hub,
        /// The target.
        Target,
    }
);

/// One way a sync starts (SPEC §5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum SyncTrigger {
    /// The Sync button, pull to refresh, `ferry sync run`.
    Manual,
    /// The app came to the foreground.
    OnOpen,
    /// A few seconds after a file is saved in Ferry.
    OnChange {
        /// How long to wait after the last change. Five by default.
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
    /// A five-field cron expression. For the command line.
    Cron {
        /// The expression.
        expr: String,
    },
    /// A Shortcuts action, or a request from an automation app.
    Automation,
}

impl From<Trigger> for SyncTrigger {
    fn from(trigger: Trigger) -> Self {
        match trigger {
            Trigger::Manual => Self::Manual,
            Trigger::OnOpen => Self::OnOpen,
            Trigger::OnChange { delay_secs } => Self::OnChange { delay_secs },
            Trigger::Scheduled(Schedule::Every { minutes }) => Self::Every { minutes },
            Trigger::Scheduled(Schedule::Daily { hour, minute }) => Self::Daily { hour, minute },
            Trigger::Scheduled(Schedule::Cron { expr }) => Self::Cron { expr },
            Trigger::Automation => Self::Automation,
        }
    }
}

impl From<SyncTrigger> for Trigger {
    fn from(trigger: SyncTrigger) -> Self {
        match trigger {
            SyncTrigger::Manual => Self::Manual,
            SyncTrigger::OnOpen => Self::OnOpen,
            SyncTrigger::OnChange { delay_secs } => Self::OnChange { delay_secs },
            SyncTrigger::Every { minutes } => Self::Scheduled(Schedule::Every { minutes }),
            SyncTrigger::Daily { hour, minute } => {
                Self::Scheduled(Schedule::Daily { hour, minute })
            }
            SyncTrigger::Cron { expr } => Self::Scheduled(Schedule::Cron { expr }),
            SyncTrigger::Automation => Self::Automation,
        }
    }
}

/// What must hold before a sync runs by itself (SPEC §5.4). A manual run
/// ignores all of it but the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct SyncConditions {
    /// Only on Wi-Fi or a wired network.
    pub wifi_only: bool,
    /// Only on these Wi-Fi networks. Empty: any.
    pub wifi_names: Vec<String>,
    /// Only while charging.
    pub charging: bool,
    /// Only while Tailscale is connected.
    pub tailscale: bool,
    /// Not in Low Power Mode.
    pub not_low_power: bool,
}

impl From<Conditions> for SyncConditions {
    fn from(conditions: Conditions) -> Self {
        Self {
            wifi_only: conditions.wifi_only,
            wifi_names: conditions.wifi_names,
            charging: conditions.charging,
            tailscale: conditions.tailscale,
            not_low_power: conditions.not_low_power,
        }
    }
}

impl From<SyncConditions> for Conditions {
    fn from(conditions: SyncConditions) -> Self {
        Self {
            wifi_only: conditions.wifi_only,
            wifi_names: conditions.wifi_names,
            charging: conditions.charging,
            tailscale: conditions.tailscale,
            not_low_power: conditions.not_low_power,
        }
    }
}

/// What a sync is, as it is made or edited. [`new_sync_draft`] fills in
/// the defaults of SPEC §18.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncDraft {
    /// The name shown in the interface.
    pub name: String,
    /// The hub: the source, or the centre of the star.
    pub hub_location_id: i64,
    /// The targets, when the sync is made. Ignored by an edit: targets
    /// are added and removed by their own calls.
    pub target_location_ids: Vec<i64>,
    /// What the sync does.
    pub mode: SyncMode,
    /// What it does with a conflict.
    pub conflict_rule: ConflictRule,
    /// How it starts.
    pub triggers: Vec<SyncTrigger>,
    /// Its conditions. `None`: the default in Settings.
    pub conditions: Option<SyncConditions>,
    /// Its filter patterns, in `.gitignore` syntax (SPEC §6.14).
    pub filter_text: String,
    /// Sync `.git/` folders too.
    pub include_git: bool,
    /// Skip files larger than this many bytes.
    pub max_file_size: Option<u64>,
    /// Skip files not modified since this time, in Unix milliseconds.
    pub oldest_modified_ms: Option<i64>,
    /// On mobile data, skip files larger than this many bytes.
    pub mobile_max_size: Option<u64>,
    /// The share of files a run may remove before it stops and asks
    /// (SPEC §6.9), as a percentage.
    pub guard_percent: u8,
    /// How long trash is kept, in days.
    pub trash_days: u32,
    /// Whether what a run removes or replaces goes to trash.
    pub use_trash: bool,
    /// Whether the sync runs at all.
    pub enabled: bool,
    /// Review the first run before it applies (SPEC §6.10). Off by
    /// default: a first run then goes ahead unless it would raise a
    /// conflict or merge two folders with no file in common. On, every
    /// first run shows its plan and waits.
    #[uniffi(default = false)]
    #[serde(default)]
    pub review_first_run: bool,
}

/// A draft with the built-in defaults: keep both in a conflict, manual
/// and on open, trash kept thirty days.
#[uniffi::export]
#[must_use]
pub fn new_sync_draft(
    name: String,
    hub_location_id: i64,
    target_location_ids: Vec<i64>,
    mode: SyncMode,
) -> SyncDraft {
    let spec = ferry_db::SyncSpec::new(name, LocationId(hub_location_id), mode.into());
    draft_of(&spec, target_location_ids)
}

fn draft_of(spec: &ferry_db::SyncSpec, targets: Vec<i64>) -> SyncDraft {
    SyncDraft {
        name: spec.name.clone(),
        hub_location_id: spec.hub_location_id.0,
        target_location_ids: targets,
        mode: spec.mode.into(),
        conflict_rule: spec.conflict_rule.into(),
        triggers: Triggers::from_json(&spec.triggers)
            .unwrap_or_default()
            .0
            .into_iter()
            .map(Into::into)
            .collect(),
        conditions: spec
            .conditions
            .as_ref()
            .and_then(|value| Conditions::from_json(value).ok())
            .map(Into::into),
        filter_text: spec.filter_text.clone(),
        include_git: spec.include_git,
        max_file_size: spec.max_file_size,
        oldest_modified_ms: spec.oldest_modified,
        mobile_max_size: spec.mobile_max_size,
        guard_percent: spec.guard_percent,
        trash_days: spec.trash_days,
        use_trash: spec.use_trash,
        enabled: spec.enabled,
        review_first_run: spec.review_first_run,
    }
}

fn spec_of(draft: SyncDraft) -> Result<ferry_db::SyncSpec, FerryError> {
    if draft.name.trim().is_empty() {
        return Err(FerryError::new(ErrorKind::Unsupported, "sync.name.empty")
            .with_message("a sync needs a name"));
    }
    for trigger in &draft.triggers {
        match trigger {
            SyncTrigger::Every { minutes } if *minutes < Schedule::MIN_INTERVAL_MINUTES => {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "sync.schedule.too-often")
                        .with_message("a schedule runs every 15 minutes at the most"),
                );
            }
            SyncTrigger::Daily { hour, minute } if *hour > 23 || *minute > 59 => {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "sync.schedule.time")
                        .with_message("a daily time is an hour 0 to 23 and a minute 0 to 59"),
                );
            }
            SyncTrigger::Cron { expr } if !ferry_engine::trigger::cron_is_valid(expr) => {
                return Err(
                    FerryError::new(ErrorKind::Unsupported, "sync.schedule.cron")
                        .with_message(format!("\"{expr}\" is not a five-field cron expression")),
                );
            }
            _ => {}
        }
    }
    let mut spec = ferry_db::SyncSpec::new(
        draft.name.trim(),
        LocationId(draft.hub_location_id),
        draft.mode.into(),
    );
    spec.conflict_rule = draft.conflict_rule.into();
    spec.triggers = Triggers(draft.triggers.into_iter().map(Into::into).collect()).to_json();
    spec.conditions = draft
        .conditions
        .map(|conditions| Conditions::from(conditions).to_json());
    spec.filter_text = draft.filter_text;
    spec.include_git = draft.include_git;
    spec.max_file_size = draft.max_file_size;
    spec.oldest_modified = draft.oldest_modified_ms;
    spec.mobile_max_size = draft.mobile_max_size;
    spec.guard_percent = draft.guard_percent.min(100);
    spec.trash_days = draft.trash_days;
    spec.use_trash = draft.use_trash;
    spec.enabled = draft.enabled;
    spec.review_first_run = draft.review_first_run;
    Ok(spec)
}

/// What a sync in a backup comes to (SPEC §13), checked as one that was
/// just set up. Its first folder is not known here.
pub(crate) fn spec_from_backup(
    sync: &ferry_backup::Sync,
) -> Result<ferry_db::SyncSpec, FerryError> {
    let unknown = || {
        FerryError::new(ErrorKind::Unsupported, "backup.item.unknown-kind")
            .with_message("this sync has something in it that is not known here")
    };
    let triggers = Triggers::from_json(&sync.triggers).map_err(|_| unknown())?;
    let conditions = sync
        .conditions
        .as_ref()
        .map(Conditions::from_json)
        .transpose()
        .map_err(|_| unknown())?;
    spec_of(SyncDraft {
        name: sync.name.clone(),
        hub_location_id: 0,
        target_location_ids: Vec::new(),
        mode: ferry_db::SyncMode::parse(&sync.mode)
            .ok_or_else(unknown)?
            .into(),
        conflict_rule: ferry_db::ConflictRule::parse(&sync.conflict_rule)
            .ok_or_else(unknown)?
            .into(),
        triggers: triggers.0.into_iter().map(Into::into).collect(),
        conditions: conditions.map(Into::into),
        filter_text: sync.filter.clone(),
        include_git: sync.include_git,
        max_file_size: sync.max_file_size,
        oldest_modified_ms: sync.oldest_modified_ms,
        mobile_max_size: sync.mobile_max_size,
        guard_percent: sync.guard_percent,
        trash_days: sync.trash_days,
        use_trash: sync.use_trash,
        enabled: false,
        review_first_run: sync.review_first_run,
    })
}

/// A sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncRecord {
    /// Its ID.
    pub id: i64,
    /// What it is: the same fields it was made with. The targets listed
    /// are the ones it has now.
    pub settings: SyncDraft,
    /// Its next run shows its plan and waits, because it was reset, or
    /// its mode, hub or targets changed after it had run (SPEC §6.18). A
    /// new sync is not flagged: whether its first run asks is decided
    /// from what that run would do (SPEC §6.10).
    pub needs_preview: bool,
    /// Its place in the list.
    pub position: i64,
    /// When it was made, in Unix milliseconds.
    pub created_ms: i64,
    /// When it was last edited.
    pub updated_ms: i64,
}

/// One target of a sync: a pair of the hub and one location.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncTarget {
    /// Names the pair in later calls.
    pub pair_id: i64,
    /// Its sync.
    pub sync_id: i64,
    /// The target location.
    pub location_id: i64,
    /// Its place among the sync's targets.
    pub position: i64,
    /// Whether runs include it.
    pub enabled: bool,
    /// It has never finished a run: its next one is a first run, which
    /// deletes nothing, and asks before applying only when it is risky
    /// or the sync is set to review it (SPEC §6.10).
    pub first_run: bool,
    /// Its last run.
    pub last_run_id: Option<i64>,
    /// When that was.
    pub last_run_ms: Option<i64>,
    /// How it ended for this target.
    pub last_result: Option<RunResult>,
    /// The unmet condition or the guard, as a code.
    pub last_detail: Option<String>,
    /// When it last finished cleanly.
    pub last_success_ms: Option<i64>,
    /// The sync's first folder is recognised by its stable ID: a run
    /// stops and asks if another folder answers in its place
    /// (SPEC §6.19). False before the first run, and where the store
    /// keeps no IDs; then nothing but the limits on deleting
    /// (SPEC §6.9) stands between a swapped folder and a run.
    #[uniffi(default = false)]
    pub hub_known_by_id: bool,
    /// The same, for this target's folder.
    #[uniffi(default = false)]
    pub known_by_id: bool,
}

impl From<ferry_db::SyncPair> for SyncTarget {
    fn from(pair: ferry_db::SyncPair) -> Self {
        Self {
            first_run: pair.is_first_run(),
            hub_known_by_id: pair.hub_marker.is_some(),
            known_by_id: pair.target_marker.is_some(),
            pair_id: pair.id.0,
            sync_id: pair.sync_id.0,
            location_id: pair.target_location_id.0,
            position: pair.position,
            enabled: pair.enabled,
            last_run_id: pair.last_run_id.map(|id| id.0),
            last_run_ms: pair.last_run_at,
            last_result: pair.last_result.map(Into::into),
            last_detail: pair.last_detail,
            last_success_ms: pair.last_success_at,
        }
    }
}

/// A sync with what the list of syncs shows beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncOverview {
    /// The sync.
    pub sync: SyncRecord,
    /// Its targets, in order.
    pub targets: Vec<SyncTarget>,
    /// Its last run.
    pub last_run: Option<RunRecord>,
    /// Conflicts waiting in the inbox.
    pub open_conflicts: u64,
    /// Files it cannot handle (SPEC §6.5).
    pub issues: u64,
    /// A run of it is under way in this process.
    pub running: bool,
    /// When its schedule next asks for a run, in Unix milliseconds
    /// (SPEC §5.3). `None` when that cannot be known: it is switched off,
    /// or none of its triggers is a schedule. Not in the future: the run
    /// is owed, and starts at the next `run_due`.
    #[uniffi(default = None)]
    pub next_run_ms: Option<i64>,
    /// One of its sides is inside a vault that is unlocked to skip the
    /// entries it cannot read (SPEC §10.4), now. While this is true no
    /// run of it goes through that side, and three things the user could
    /// ask for are refused with `Locked`, code
    /// `sync.locked.skipping_unreadable`: settling a conflict
    /// ([`Core::resolve_conflict`]), emptying its trash
    /// ([`Core::empty_sync_trash`], and [`Core::remove_sync`] with
    /// `empty_trash`), and leaving something out while removing its
    /// copies ([`Core::exclude`] with `remove_copies`). An app disables
    /// those controls and says why. It ends when the vault is unlocked
    /// the ordinary way; `VaultUnlocked` and `VaultLocked` are the
    /// moments to ask again.
    #[uniffi(default = false)]
    pub skipping_unreadable: bool,
}

/// Another sync whose folder is nested with one of this sync's
/// (SPEC §6.12): allowed, and worth saying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncWarning {
    /// The other sync.
    pub sync_id: i64,
    /// Its location that overlaps.
    pub location_id: i64,
}

/// A sync that was just made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncCreated {
    /// The sync.
    pub sync: SyncOverview,
    /// Overlaps with other syncs.
    pub warnings: Vec<SyncWarning>,
}

/// The engine, and what the core keeps beside it.
pub(crate) struct Syncs {
    engine: OnceLock<Engine>,
    /// Minutes east of UTC, as the app last said.
    pub(crate) utc_offset: Arc<AtomicI32>,
    /// When that last changed, and what it was before. `None` until the
    /// app has said it a first time.
    offset_before: Mutex<Option<Option<(i64, i32)>>>,
    /// The runs under way in this process, by their handle's number.
    pub(crate) running: Mutex<HashMap<u64, Arc<crate::sync_runs::SyncRun>>>,
    /// Held for writing by a test, it stops every run just after the
    /// engine has ended it.
    #[cfg(test)]
    pub(crate) hold_ended_runs: tokio::sync::RwLock<()>,
    /// Overlays of target folders, kept for a moment.
    pub(crate) overlays: Mutex<Overlays>,
    /// Runs, and changes of where a sync's sides lead, take turns here.
    pub(crate) gates: crate::elsewhere::Gates,
}

/// What is known of target folders beside their listings, kept for a
/// moment ([`Shared::overlay_for`]).
#[derive(Default)]
pub(crate) struct Overlays {
    pub(crate) kept: HashMap<(i64, String), (Instant, ferry_ops::Overlay)>,
    /// How often everything was forgotten. One that was begun before the
    /// last time is out of date when it is ready, and is not kept.
    pub(crate) forgotten: u64,
}

impl Syncs {
    /// The local time, for schedules that name a time of day.
    pub(crate) fn local_time(&self) -> ferry_engine::schedule::LocalTime {
        ferry_engine::schedule::LocalTime {
            utc_offset_minutes: self.utc_offset.load(Ordering::Relaxed),
            before: self
                .offset_before
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .flatten(),
        }
    }

    fn set_utc_offset(&self, minutes: i32) {
        let mut before = self
            .offset_before
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let was = self.utc_offset.swap(minutes, Ordering::Relaxed);
        *before = match *before {
            None => Some(None),
            Some(_) if was != minutes => Some(Some((crate::convert::now_ms(), was))),
            known => known,
        };
    }
}

impl Default for Syncs {
    fn default() -> Self {
        Self {
            engine: OnceLock::new(),
            utc_offset: Arc::new(AtomicI32::new(0)),
            offset_before: Mutex::default(),
            running: Mutex::new(HashMap::new()),
            #[cfg(test)]
            hold_ended_runs: tokio::sync::RwLock::new(()),
            overlays: Mutex::default(),
            gates: crate::elsewhere::Gates::default(),
        }
    }
}

impl std::fmt::Debug for Syncs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Syncs")
    }
}

impl Shared {
    /// A sync's side is a folder, and the top of a connection to all of a
    /// server's shares is not one: it holds shares, and nothing can be
    /// written there (SPEC §8.11). Refused before the engine is asked,
    /// with the next step in the words.
    pub(crate) fn refuse_share_level_sides(&self, sides: &[i64]) -> Result<(), FerryError> {
        if sides.iter().any(|side| self.is_all_shares_top(*side)) {
            return Err(
                FerryError::new(ErrorKind::Unsupported, "sync.side.all-shares")
                    .with_retryable(false)
                    .with_message(
                        "A sync needs a folder inside a share. Open a share and choose a folder there.",
                    ),
            );
        }
        Ok(())
    }
}

/// How the engine opens a location: through the core's registry.
struct EngineStores(Weak<Shared>);

#[ferry_store::async_trait]
impl ferry_engine::Stores for EngineStores {
    async fn open(&self, location: &ferry_db::Location) -> ferry_store::Result<Arc<dyn Store>> {
        let Some(shared) = self.0.upgrade() else {
            return Err(ferry_store::Error::new(
                ferry_store::ErrorKind::Cancelled,
                "the core has stopped",
            ));
        };
        // The kind survives: `Locked` and `Unreachable` make the pair
        // wait, which is what a locked vault should do to a sync.
        shared
            .store(location.id.0)
            .await
            .map_err(|error| crate::ops::store_error(&error))
    }
}

impl From<ferry_engine::Error> for FerryError {
    fn from(error: ferry_engine::Error) -> Self {
        use ferry_engine::Error as Engine;
        match error {
            Engine::Db(error) => error.into(),
            Engine::Store(error) => error.into(),
            Engine::Invalid { code, message } => {
                let kind = match code {
                    "overlap" | "conflict_resolved" | "not_stopped" => ErrorKind::Conflict,
                    // `sync.locked.skipping_unreadable` (SPEC §10.4).
                    code if code.starts_with("locked") => ErrorKind::Locked,
                    _ => ErrorKind::Unsupported,
                };
                Self::new(kind, &format!("sync.{code}")).with_message(message)
            }
            other => Self::internal("sync.internal", other),
        }
    }
}

impl Shared {
    /// What a draft for a new sync comes to, refused where a side cannot
    /// be one.
    pub(crate) fn checked_draft(
        &self,
        draft: SyncDraft,
    ) -> Result<(ferry_db::SyncSpec, Vec<LocationId>), FerryError> {
        self.refuse_share_level_sides(&[draft.hub_location_id])?;
        self.refuse_share_level_sides(&draft.target_location_ids)?;
        let targets = locations(&draft.target_location_ids);
        Ok((spec_of(draft)?, targets))
    }

    /// A sync that has just been made, for the app.
    pub(crate) fn sync_created(
        &self,
        created: ferry_engine::CreatedSync,
    ) -> Result<SyncCreated, FerryError> {
        Ok(SyncCreated {
            sync: self.overview_of(created.sync.id.0)?,
            warnings: warnings(created.warnings),
        })
    }

    /// The engine. Made at the first call that needs it, so that the app
    /// has had the chance to say what the local time is.
    pub(crate) fn engine(self: &Arc<Self>) -> Result<&Engine, FerryError> {
        self.ensure_running()?;
        if let Some(engine) = self.syncs.engine.get() {
            return Ok(engine);
        }
        let config = EngineConfig {
            utc_offset_minutes: self.syncs.utc_offset.load(Ordering::Relaxed),
            max_runs: self.max_runs,
            ..EngineConfig::default()
        };
        let engine = Engine::new(
            self.db.clone(),
            Arc::new(EngineStores(Arc::downgrade(self))),
            config,
        );
        if self.syncs.engine.set(engine).is_ok() {
            self.forward_engine_events()?;
        }
        self.syncs
            .engine
            .get()
            .ok_or_else(|| FerryError::internal("sync.engine", "the engine was not made"))
    }

    fn forward_engine_events(self: &Arc<Self>) -> Result<(), FerryError> {
        let Some(engine) = self.syncs.engine.get() else {
            return Ok(());
        };
        let mut events = engine.subscribe();
        let core = Arc::downgrade(self);
        let stop = self.root.clone();
        self.tasks.spawn_on(
            async move {
                loop {
                    let event = tokio::select! {
                        () = stop.cancelled() => return,
                        event = events.recv() => event,
                    };
                    let Some(core) = core.upgrade() else { return };
                    match event {
                        // The folders a run wrote into: their listings
                        // go, and whoever shows one is told, before the
                        // run is said to have finished (`folders.rs`).
                        Ok(ferry_engine::Event::FoldersChanged {
                            pair,
                            side,
                            folders,
                            everything,
                            ..
                        }) => core.sync_wrote(pair, side, &folders, everything),
                        Ok(event) => {
                            if let Some(event) = crate::sync_runs::translate(event) {
                                core.bus.emit(event);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(count)) => {
                            // Which folders were written into may be among
                            // what was not heard.
                            core.forget_sync_listings();
                            core.bus.emit(Event::Missed { count });
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    }
                }
            },
            runtime::handle()?.handle(),
        );
        Ok(())
    }

    pub(crate) fn sync_overview(
        &self,
        overview: ferry_db::SyncOverview,
    ) -> Result<SyncOverview, FerryError> {
        let running = self.is_running(overview.sync.id.0);
        let next_run_ms = self.next_run_of(&overview.sync);
        let targets: Vec<SyncTarget> = overview.pairs.into_iter().map(Into::into).collect();
        let sync = overview.sync;
        let skipping_unreadable = self.skips_unreadable(sync.spec.hub_location_id.0)
            || targets
                .iter()
                .any(|target| self.skips_unreadable(target.location_id));
        Ok(SyncOverview {
            skipping_unreadable,
            sync: SyncRecord {
                id: sync.id.0,
                settings: draft_of(
                    &sync.spec,
                    targets.iter().map(|target| target.location_id).collect(),
                ),
                needs_preview: sync.needs_preview,
                position: sync.position,
                created_ms: sync.created_at,
                updated_ms: sync.updated_at,
            },
            targets,
            last_run: overview.last_run.map(Into::into),
            open_conflicts: overview.open_conflicts,
            issues: overview.issues,
            running,
            next_run_ms,
        })
    }

    /// Whether a location is inside a vault that is unlocked, now, to
    /// skip the entries it cannot read (SPEC §10.4). From what is in
    /// memory: no store is opened and nothing is unlocked to answer.
    pub(crate) fn skips_unreadable(&self, location_id: i64) -> bool {
        self.db
            .location(LocationId(location_id))
            .ok()
            .and_then(|location| location.vault_id)
            .and_then(|vault| self.registry.vault(vault.0))
            .is_some_and(|handle| !handle.is_locked() && handle.skips_unreadable())
    }

    pub(crate) fn overview_of(&self, sync_id: i64) -> Result<SyncOverview, FerryError> {
        let id = SyncId(sync_id);
        let overview = ferry_db::SyncOverview {
            sync: self.db.sync(id)?,
            pairs: self.db.pairs(id)?,
            last_run: self.db.last_run(id)?,
            open_conflicts: self.db.open_conflict_count(Some(id))?,
            issues: self.db.issue_count(id)?,
        };
        self.sync_overview(overview)
    }

    /// Syncs changed: tell the app, and forget what was worked out about
    /// their folders.
    pub(crate) fn syncs_changed(&self) {
        self.forget_overlays();
        self.bus.emit(Event::SyncsChanged);
    }

    /// Forgets what was worked out about targets' folders. Always before
    /// the app is told of a change: it asks again at once, and would be
    /// given the old marks for good.
    pub(crate) fn forget_overlays(&self) {
        let mut overlays = self
            .syncs
            .overlays
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        overlays.kept.clear();
        overlays.forgotten += 1;
    }
}

fn warnings(found: Vec<(SyncId, LocationId)>) -> Vec<SyncWarning> {
    found
        .into_iter()
        .map(|(sync, location)| SyncWarning {
            sync_id: sync.0,
            location_id: location.0,
        })
        .collect()
}

fn locations(ids: &[i64]) -> Vec<LocationId> {
    ids.iter().copied().map(LocationId).collect()
}

#[uniffi::export]
impl Core {
    /// Tells the core the local time's distance from UTC, in minutes
    /// east. It names conflict copies and trash folders by the local
    /// date, and decides when a daily schedule is due. Call it once after
    /// starting, before the first sync call, and again when it changes.
    pub fn set_utc_offset_minutes(&self, minutes: i32) {
        self.shared
            .syncs
            .set_utc_offset(minutes.clamp(-14 * 60, 14 * 60));
    }

    /// Every sync, in the order of the list, with its targets, its last
    /// run and its counts.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn syncs(&self) -> Result<Vec<SyncOverview>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .db
                .sync_overviews()?
                .into_iter()
                .map(|overview| shared.sync_overview(overview))
                .collect()
        })
        .await
    }

    /// One sync.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn sync(&self, sync_id: i64) -> Result<SyncOverview, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.overview_of(sync_id) }).await
    }

    /// Checks a sync's folders before it is saved (SPEC §6.12), and
    /// returns the overlaps with other syncs, which are allowed.
    /// `except`: the sync being edited.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `sync.overlap`, when the hub and a target are the
    /// same folder or one is inside the other.
    pub async fn check_sync_folders(
        &self,
        hub_location_id: i64,
        target_location_ids: Vec<i64>,
        except: Option<i64>,
    ) -> Result<Vec<SyncWarning>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.refuse_share_level_sides(&[hub_location_id])?;
            shared.refuse_share_level_sides(&target_location_ids)?;
            Ok(warnings(shared.engine()?.check_folders(
                LocationId(hub_location_id),
                &locations(&target_location_ids),
                except.map(SyncId),
            )?))
        })
        .await
    }

    /// Makes a sync. Its first run is a first run: it deletes nothing,
    /// and it goes ahead without asking unless it would raise a conflict
    /// or merge two folders with no file in common, or the draft says
    /// `review_first_run` (SPEC §6.10). So `start_sync` straight after
    /// this is the whole of setting a sync up.
    ///
    /// # Errors
    ///
    /// As [`Core::check_sync_folders`]; `Unsupported` for a draft that
    /// cannot be (no name, a schedule under fifteen minutes).
    pub async fn add_sync(&self, draft: SyncDraft) -> Result<SyncCreated, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let (spec, targets) = shared.checked_draft(draft)?;
            let created = shared.engine()?.create_sync(&spec, &targets)?;
            shared.syncs_changed();
            shared.sync_created(created)
        })
        .await
    }

    /// Changes a sync. The draft's targets are ignored. A change that
    /// alters what a run would do makes the next run show its plan.
    ///
    /// # Errors
    ///
    /// `NotFound`; as [`Core::add_sync`].
    pub async fn update_sync(
        &self,
        sync_id: i64,
        draft: SyncDraft,
    ) -> Result<SyncOverview, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let id = SyncId(sync_id);
            shared.refuse_share_level_sides(&[draft.hub_location_id])?;
            let spec = spec_of(draft)?;
            let targets: Vec<LocationId> = shared
                .db
                .pairs(id)?
                .iter()
                .map(|pair| pair.target_location_id)
                .collect();
            shared
                .engine()?
                .check_folders(spec.hub_location_id, &targets, Some(id))?;
            // Another first folder: no run may write what it learned in the
            // old one after the change (SPEC §6.19).
            if shared.db.sync(id)?.spec.hub_location_id == spec.hub_location_id {
                shared.db.update_sync(id, &spec, now_ms())?;
            } else {
                let still = shared.still(&[id]).await;
                let _ = shared.withdraw_transfers(id).await;
                shared.db.update_sync(id, &spec, now_ms())?;
                shared.sides_changed(still);
            }
            shared.syncs_changed();
            shared.overview_of(sync_id)
        })
        .await
    }

    /// Switches a sync on or off. Off, it never runs, by hand or
    /// otherwise.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn set_sync_enabled(&self, sync_id: i64, enabled: bool) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .db
                .set_sync_enabled(SyncId(sync_id), enabled, now_ms())?;
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Puts the syncs in a new order: every sync's ID, as wanted.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn reorder_syncs(&self, order: Vec<i64>) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let order: Vec<SyncId> = order.into_iter().map(SyncId).collect();
            shared.db.reorder_syncs(&order)?;
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Forgets what a sync knows about its folders (SPEC §6.18): its next
    /// run is a first run again. No file is touched.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn reset_sync(&self, sync_id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.engine()?.reset_sync(SyncId(sync_id))?;
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Deletes a sync. The files stay where they are, on every side.
    /// `empty_trash`: also delete what its runs moved to trash.
    ///
    /// # Errors
    ///
    /// `NotFound`; a store's error when the trash cannot be reached;
    /// with `empty_trash`, `Locked`, code
    /// `sync.locked.skipping_unreadable`, when a side is in a vault
    /// unlocked to skip what it cannot read (SPEC §10.4): the sync and
    /// its trash are as they were. Without `empty_trash` it is removed.
    pub async fn remove_sync(&self, sync_id: i64, empty_trash: bool) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            // Read before it goes: where its sides were.
            let mut sides: Vec<i64> = shared
                .db
                .sync(SyncId(sync_id))
                .map(|sync| vec![sync.spec.hub_location_id.0])
                .unwrap_or_default();
            sides.extend(
                shared
                    .db
                    .pairs(SyncId(sync_id))
                    .unwrap_or_default()
                    .iter()
                    .map(|pair| pair.target_location_id.0),
            );
            shared
                .engine()?
                .delete_sync(SyncId(sync_id), empty_trash)
                .await?;
            crate::sync_runs::forget_approval(&shared, sync_id);
            // The trash at the top of each side is gone, or
            // is a folder like any other now (SPEC §17.5): either way the
            // top of each side is not what a list has kept. Said before the
            // sweep, while a folder still knows what it is a folder of.
            for side in sides {
                shared.folder_written(side, "", false);
            }
            // A folder that was only this sync's side is nobody's now.
            shared.sweep_sync_folders(false);
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Adds a target to a sync. Its first run with the sync is a first
    /// run.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`, code `sync.overlap`.
    pub async fn add_sync_target(
        &self,
        sync_id: i64,
        location_id: i64,
    ) -> Result<SyncTarget, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let id = SyncId(sync_id);
            shared.refuse_share_level_sides(&[location_id])?;
            let sync = shared.db.sync(id)?;
            let mut targets: Vec<LocationId> = shared
                .db
                .pairs(id)?
                .iter()
                .map(|pair| pair.target_location_id)
                .collect();
            targets.push(LocationId(location_id));
            shared
                .engine()?
                .check_folders(sync.spec.hub_location_id, &targets, Some(id))?;
            let pair = shared.db.add_pair(id, LocationId(location_id), now_ms())?;
            shared.syncs_changed();
            Ok(pair.into())
        })
        .await
    }

    /// Takes a target out of a sync. Its files stay where they are.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn remove_sync_target(&self, pair_id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.db.remove_pair(PairId(pair_id), now_ms())?;
            shared.sweep_sync_folders(false);
            shared.syncs_changed();
            Ok(())
        })
        .await
    }

    /// Leaves a target out of runs, or takes it back in.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn set_sync_target_enabled(
        &self,
        pair_id: i64,
        enabled: bool,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.db.set_pair_enabled(PairId(pair_id), enabled)?;
            shared.syncs_changed();
            Ok(())
        })
        .await
    }
}
