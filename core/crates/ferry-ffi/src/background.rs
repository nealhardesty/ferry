//! Unattended sync: what is due, running it until a deadline, where each
//! sync stands, and what the user should be told (SPEC §5.3, §15, §16.3,
//! §21.4; ARCHITECTURE §9.2, "Background").
//!
//! The platform decides when Ferry may work: a background task, a
//! Shortcuts action, a timer while the app is open. Each time, it makes
//! one call, [`Core::run_due_until`], with the time it has. The core
//! decides everything else: which syncs are owed a run, in which order,
//! which must wait and why, when to stop so that nothing is cut in half,
//! and when it next wants to be woken.
//!
//! Three things are kept apart here that a person must never see mixed
//! up (SPEC §16.3): a sync that *waits* for something named, a sync that
//! is *overdue* because the system gave it no time, and a run that
//! *failed*.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ferry_db::{LocationId, LocationKind, NewNotice, RunId, SyncId, keys};
use ferry_engine::Approval;
use ferry_engine::schedule::{OUT_OF_TIME, Standing};
use ferry_engine::trigger::{Conditions, Happening, Trigger, Triggers};
use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;
use crate::job::Job;
use crate::ops::mirror;
use crate::runtime;
use crate::sync_runs::{RunCounts, RunOutcome, RunResult, RunTrigger, SyncRun, environment};

/// A run is not started with less than this left before the deadline:
/// it could do nothing but be cut off.
const MIN_START: Duration = Duration::from_secs(4);

/// How long before the deadline the core starts to stop, at most. The
/// engine stops between files and between chunks; this is the room that
/// takes, and the room to write the results down.
const MAX_GRACE: Duration = Duration::from_secs(3);

/// How often a platform should look in while something is owed and
/// nothing says when it can run.
const LOOK_AGAIN_MS: i64 = 15 * 60_000;

/// After how many times its delay a folder that is never quiet gets its run:
/// five minutes for a delay of five seconds.
const NEVER_QUIET: u32 = if cfg!(test) { 3 } else { 60 };

/// Why the platform is asking what is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum WakeKind {
    /// The app has just come to the foreground: "on open" syncs are due.
    AppOpened,
    /// A timer while the app is open.
    Timer,
    /// The system's short background task: about thirty seconds
    /// (SPEC §19.4).
    BackgroundRefresh,
    /// The system's long background task: minutes, usually overnight.
    BackgroundProcessing,
    /// A Shortcuts action or an automation app (SPEC §21): also runs
    /// every sync that has the automation trigger.
    Automation,
}

/// What the platform asks of [`Core::run_due_until`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DueRequest {
    /// Why it is asking.
    pub wake: WakeKind,
    /// When the system will take the time away, in Unix milliseconds.
    /// The core stops a little before. `None`: no deadline.
    pub deadline_ms: Option<i64>,
    /// Only this sync, and whether or not it is due: Run Now, and a
    /// Shortcuts action that names a sync. `None`: all that are due.
    pub sync_id: Option<i64>,
    /// The app has no screen. Syncs with a side in a folder the user
    /// picked outside Ferry are then left for the foreground
    /// (SPEC §19.6).
    pub in_background: bool,
}

/// One sync that [`Core::run_due_until`] started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DueRan {
    /// The sync.
    pub sync_id: i64,
    /// The run in the history. `None` when it ended before it had a row.
    pub run_id: Option<i64>,
    /// What started it.
    pub trigger: RunTrigger,
    /// How it ended. `None` when it could not be carried out at all.
    pub result: Option<RunResult>,
    /// The unmet condition or the guards, as codes (SPEC §16.3).
    pub detail: Option<String>,
    /// Why it failed, as a code.
    pub error_code: Option<String>,
    /// The deadline cut it off. What it finished is kept; the rest is
    /// done by the next run.
    pub cut_off: bool,
    /// A guard stopped it and it waits for approval.
    pub needs_approval: bool,
    /// What it did.
    pub counts: RunCounts,
}

/// One sync that is owed a run and was not started, with the reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DueWaiting {
    /// The sync.
    pub sync_id: i64,
    /// The trigger that is owed.
    pub trigger: RunTrigger,
    /// Why it was not started: a condition of SPEC §16.3 (`not_on_wifi`,
    /// `wrong_wifi`, `not_charging`, `no_tailscale`, `low_power`,
    /// `offline`), the detail of its last run when it is being left
    /// alone for a while (`unreachable:target`, `locked:hub`), or one of
    /// `running`, `needs_approval`, `foreground_only`, `out_of_time`.
    pub reason: String,
    /// Since when the run has been owed.
    pub owed_since_ms: Option<i64>,
    /// Not before this, when the core is leaving it alone for a while.
    pub retry_at_ms: Option<i64>,
}

/// What one wake came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DueReport {
    /// When the call began, in Unix milliseconds.
    pub started_ms: i64,
    /// When it ended.
    pub ended_ms: i64,
    /// The runs it started, in the order it started them: the longest
    /// owed first.
    pub ran: Vec<DueRan>,
    /// What is owed and was not started, and why.
    pub waiting: Vec<DueWaiting>,
    /// The deadline, or [`DueRun::expire`], stopped a run or kept one
    /// from starting.
    pub cut_off: bool,
    /// When the core next wants to be woken, in Unix milliseconds: the
    /// next scheduled run, or the time to try again what is owed. A time
    /// that is not in the future means "as soon as you can". `None`:
    /// nothing is scheduled.
    pub next_wake_ms: Option<i64>,
    /// Something that is owed or scheduled asks for power, so the next
    /// background request should (SPEC §19.4).
    pub wants_power: bool,
    /// Something that is owed or scheduled needs a network.
    pub wants_network: bool,
    /// Notices that wait for [`Core::take_notices`].
    pub notices_waiting: u32,
}

/// A wake in progress: [`Core::run_due_until`]. The system's expiration
/// handler calls [`expire`](Self::expire); a person's Stop button calls
/// [`cancel`](Self::cancel).
#[derive(Debug, uniffi::Object)]
pub struct DueRun {
    job: Job<DueReport>,
    expired: CancellationToken,
}

#[uniffi::export]
impl DueRun {
    /// The handle's number, unique within the process.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.job.id()
    }

    /// The system is taking the time away now. Every run stops at its
    /// next safe point and ends *waiting*, detail `out_of_time`; nothing
    /// is lost and the next wake carries on (SPEC §19.4). `wait` then
    /// returns the report, with `cut_off` set.
    pub fn expire(&self) {
        self.expired.cancel();
    }

    /// A person stopped it. Every run stops and ends as cancelled.
    pub fn cancel(&self) {
        self.job.cancel();
    }

    /// Whether the wake has ended.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.job.is_finished()
    }

    /// Waits for the wake to end and returns what it came to. May be
    /// called any number of times.
    ///
    /// # Errors
    ///
    /// `Internal` when the database could not be read.
    pub async fn wait(&self) -> Result<DueReport, FerryError> {
        self.job.wait().await
    }
}

/// Where a sync stands, in one word (SPEC §16.3). What the last run came
/// to is `SyncOverview.last_run`; this is about the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum StandingState {
    /// Switched off.
    Off,
    /// A run is under way.
    Running,
    /// A guard stopped its last run; it waits for approval and no
    /// unattended run starts until it has it.
    NeedsApproval,
    /// A run is owed and something named holds it back:
    /// `SyncStanding.waiting_for`.
    Waiting,
    /// A scheduled run has been owed for longer than its margin and
    /// nothing but time is known to hold it back. Shown with Run Now.
    Overdue,
    /// A run is owed and starts at the next wake.
    Due,
    /// Nothing is owed; the schedule's next run is `next_run_ms`.
    Scheduled,
    /// Nothing is owed and nothing is scheduled: it runs when the app is
    /// opened, when a file changes, or when it is asked to.
    Idle,
}

/// Where one sync stands against its triggers and conditions now:
/// [`Core::sync_standing`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SyncStanding {
    /// The sync.
    pub sync_id: i64,
    /// In one word.
    pub state: StandingState,
    /// The trigger that is owed a run.
    pub trigger: Option<RunTrigger>,
    /// Since when a run has been owed, in Unix milliseconds.
    pub owed_since_ms: Option<i64>,
    /// When the sync becomes overdue, or became so, if no run settles
    /// its schedule first. Known in advance, so the app can set a
    /// notification for it, named `overdue_notice`, and take it back
    /// when the time moves (SPEC §15.1). `None` without a schedule.
    pub overdue_at_ms: Option<i64>,
    /// Whether it is overdue now, whatever else holds it back.
    pub overdue: bool,
    /// The identifier the core's own overdue notice for this firing has
    /// or will have ([`NoticeRecord::identifier`]), so that a
    /// notification set in advance and the notice are one.
    pub overdue_notice: Option<String>,
    /// What holds a run back, as a code of SPEC §16.3: a condition that
    /// is unmet now, or what its last run waited for.
    pub waiting_for: Option<String>,
    /// Not before this, when the core is leaving it alone for a while.
    pub retry_at_ms: Option<i64>,
    /// The schedule's next run after now. `None` without a schedule.
    pub next_run_ms: Option<i64>,
    /// Whether it can run with the app closed: it has a trigger that
    /// fires by itself, and no side is in a folder picked outside Ferry
    /// (SPEC §19.6). "Syncs in background" against "Syncs when open".
    pub runs_in_background: bool,
    /// Why not, when it cannot: `no_trigger` or `picked_folder`.
    pub foreground_reason: Option<String>,
}

mirror!(
    /// What a notice says (SPEC §21.4).
    NoticeKind = ferry_db::NoticeKind {
        /// A scheduled sync is overdue. Button: Run Now.
        Overdue,
        /// A run stopped at a guard. Button: Review.
        NeedsApproval,
        /// A run raised conflicts. Button: Review.
        Conflict,
        /// A run failed. Button: Open.
        RunFailed,
        /// A connection needs sign-in. Button: Open.
        NeedsSignIn,
        /// A sync is waiting for a locked vault. Button: Unlock.
        LockedVault,
        /// A run finished normally. Off unless the user asks.
        RunFinished,
        /// A repository that syncs by itself needs a person: both sides
        /// changed the same files, or it cannot be synced as it is
        /// (SPEC §11.2). `NoticeRecord.repo_id` says which. Button:
        /// Review.
        RepoAttention,
    }
);

/// Something the user should be told, decided by the core and shown by
/// the app (SPEC §21.4). It carries no file name, so it is safe to show
/// for a sync through a vault (SPEC §14.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct NoticeRecord {
    /// The row.
    pub id: i64,
    /// What it says.
    pub kind: NoticeKind,
    /// A stable name for what it is about, such as `overdue.sync:3:owed:1800000000000`.
    /// Use it as the notification's identifier: the same thing said
    /// twice then replaces itself.
    pub identifier: String,
    /// The sync, when it is about one.
    pub sync_id: Option<i64>,
    /// That sync's name, to show.
    pub sync_name: Option<String>,
    /// The run, when it is about one.
    pub run_id: Option<i64>,
    /// The connection that needs sign-in.
    pub connection_id: Option<i64>,
    /// The vault to unlock.
    pub vault_id: Option<i64>,
    /// A code: the waiting reason, the guards, the error.
    pub detail: Option<String>,
    /// How many: conflicts raised, files moved.
    pub count: u64,
    /// When it was raised, in Unix milliseconds.
    pub raised_ms: i64,
    /// The repository, when it is about one.
    #[uniffi(default = None)]
    pub repo_id: Option<i64>,
    /// That repository's name, to show.
    #[uniffi(default = None)]
    pub repo_name: Option<String>,
}

/// What the core keeps for unattended work.
#[derive(Debug, Default)]
pub(crate) struct Background {
    /// When a file in one of a sync's folders last changed by something
    /// other than that sync, by sync.
    changes: Mutex<HashMap<i64, i64>>,
    /// Until when somebody waits to run a sync that changed while it was
    /// being left alone, by sync ID.
    left_alone: Mutex<HashMap<i64, i64>>,
    /// The syncs for which a task is waiting for changes to go quiet.
    settling: Mutex<HashMap<i64, ()>>,
    /// What a watcher reported and nobody has looked at yet, by sync
    /// (`by_itself.rs`).
    pub(crate) reported: Mutex<HashMap<i64, crate::by_itself::Reported>>,
    /// The locations whose folder is not there (`by_itself.rs`).
    pub(crate) away: Mutex<BTreeSet<i64>>,
}

/// What a wake starts, in order, and what it leaves waiting.
type Sorted = (Vec<(Looked, RunTrigger)>, Vec<DueWaiting>);

/// The waiting reason of a side that Tailscale being off puts out of
/// reach (SPEC §8.8, §16.3).
const TAILSCALE_OFF: &str = "tailscale_off";

/// The waiting reason of a side that came from a backup and was not picked
/// on this device yet (SPEC §13).
const FOLDER_NOT_PICKED: &str = "folder_not_picked";

/// Whether a run's wait already says `held`: the code itself, or the code
/// with the side it was met on (`tailscale_off:target`).
fn said(last_wait: Option<&str>, held: &str) -> bool {
    last_wait.is_some_and(|wait| {
        wait == held
            || wait
                .strip_prefix(held)
                .is_some_and(|rest| rest.starts_with(':'))
    })
}

/// One sync looked at for a wake.
struct Looked {
    sync: ferry_db::Sync,
    standing: Standing,
    conditions: Conditions,
    triggers: Triggers,
    held: Option<&'static str>,
    /// Tailscale is reported off and a side has an address reached over
    /// it (SPEC §8.8).
    tailscale_off: bool,
    capable: bool,
    remote: bool,
}

fn fires_by_itself(triggers: &Triggers) -> bool {
    triggers.0.iter().any(|trigger| {
        matches!(
            trigger,
            Trigger::Scheduled(_) | Trigger::OnChange { .. } | Trigger::Automation
        )
    })
}

impl Shared {
    /// What should start now, for [`Core::run_due`] and
    /// [`Core::due_syncs`]: the choice [`Core::run_due_until`] makes.
    pub(crate) fn due_now(
        self: &Arc<Self>,
        app_opened: bool,
    ) -> Result<Vec<crate::sync_runs::DueSync>, FerryError> {
        let request = DueRequest {
            wake: if app_opened {
                WakeKind::AppOpened
            } else {
                WakeKind::Timer
            },
            deadline_ms: None,
            sync_id: None,
            in_background: false,
        };
        Ok(self
            .sort_due(&request)?
            .0
            .into_iter()
            .map(|(looked, trigger)| crate::sync_runs::DueSync {
                sync_id: looked.sync.id.0,
                trigger,
            })
            .collect())
    }

    /// Whether a location can be read and written with the app closed:
    /// not a folder the user picked outside Ferry (SPEC §19.6), nor a
    /// folder or a vault inside one.
    pub(crate) fn reachable_unattended(&self, location: LocationId) -> bool {
        let mut next = Some(location);
        // A vault in a folder in a location: three steps at most.
        for _ in 0..8 {
            let Some(id) = next else { return true };
            let Ok(location) = self.db.location(id) else {
                return false;
            };
            if location.bookmark.is_some() {
                return false;
            }
            next = match location.kind {
                LocationKind::Vault => location
                    .vault_id
                    .and_then(|vault| self.db.vault(vault).ok())
                    .map(|vault| vault.location_id),
                _ => location.parent_location_id,
            };
        }
        true
    }

    fn look(
        self: &Arc<Self>,
        sync: ferry_db::Sync,
        happening: Happening,
    ) -> Result<Looked, FerryError> {
        let engine = self.engine()?;
        let changed_at = self
            .background
            .changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&sync.id.0)
            .copied();
        let standing = engine.standing(sync.id, happening, changed_at, self.syncs.local_time())?;
        let device = self
            .environment
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let held = engine
            .held_by(sync.id, &environment(&device))?
            .map(ferry_engine::trigger::Unmet::code);
        let conditions = match &sync.conditions {
            Some(own) => own.clone(),
            None => self.db.setting(&keys::SYNC_CONDITIONS)?,
        };
        let conditions = Conditions::from_json(&conditions).unwrap_or_default();
        let triggers = Triggers::from_json(&sync.triggers).unwrap_or_default();
        let mut sides = vec![sync.hub_location_id];
        sides.extend(
            self.db
                .pairs(sync.id)?
                .into_iter()
                .filter(|pair| pair.enabled)
                .map(|pair| pair.target_location_id),
        );
        // SPEC §8.8: which sides Tailscale being off puts out of reach.
        let tailnet: Vec<crate::backends::Tailnet> = sides
            .iter()
            .filter_map(|side| self.db.location(*side).ok())
            .filter_map(|location| self.tailscale_off_for(&location))
            .collect();
        // A side reached only over Tailscale holds the sync as an unmet
        // condition does: it is seen beforehand, and nothing is tried.
        let held = held.or_else(|| {
            tailnet
                .contains(&crate::backends::Tailnet::Only)
                .then_some(TAILSCALE_OFF)
        });
        // And so does a folder from a backup that nobody picked yet
        // (SPEC §13), before anything else: nothing else helps.
        let not_picked = sides.iter().any(|side| {
            self.db
                .location(*side)
                .is_ok_and(|location| location.waits_for.is_some())
        });
        let held = if not_picked {
            Some(FOLDER_NOT_PICKED)
        } else {
            held
        };
        let capable = sides.iter().all(|side| self.reachable_unattended(*side));
        let remote = sides.iter().any(|side| {
            self.db
                .location(*side)
                .is_ok_and(|location| location.kind == LocationKind::Remote)
        });
        Ok(Looked {
            sync,
            standing,
            conditions,
            triggers,
            held,
            tailscale_off: !tailnet.is_empty(),
            capable,
            remote,
        })
    }

    /// Whether a guard stopped the sync's last run and nobody has
    /// answered yet.
    pub(crate) fn awaits_approval(&self, sync: SyncId) -> bool {
        self.db
            .last_run(sync)
            .ok()
            .flatten()
            .is_some_and(|run| run.result == Some(ferry_db::RunResult::StoppedByGuard))
    }

    fn standing_record(&self, looked: &Looked, now: i64) -> SyncStanding {
        let standing = &looked.standing;
        let sync = &looked.sync;
        let overdue = standing.is_overdue(now);
        let owed = standing.owed.is_some();
        // What its last run waited for still says why, unless that was
        // only the time running out.
        let last_wait = standing.last_wait.clone().filter(|wait| {
            wait != OUT_OF_TIME && wait != ferry_db::INTERRUPTED && wait != "running"
        });
        // SPEC §8.8: a side that did not answer, with an address reached
        // over Tailscale and Tailscale off, is "Tailscale is off" and
        // not "the server could not be reached".
        let last_wait = last_wait.map(|wait| match wait.strip_prefix("unreachable:") {
            Some(side) if looked.tailscale_off => format!("{TAILSCALE_OFF}:{side}"),
            _ => wait,
        });
        let waiting_for = if owed || standing.unsettled > 0 {
            match (looked.held, last_wait) {
                // The run that waited says which side; keep that.
                (Some(held), Some(wait)) if said(Some(&wait), held) => Some(wait),
                (Some(held), _) => Some(held.to_owned()),
                (None, wait) => wait,
            }
        } else {
            None
        };
        let state = if !sync.enabled {
            StandingState::Off
        } else if self.is_running(sync.id.0) {
            StandingState::Running
        } else if self.awaits_approval(sync.id) {
            StandingState::NeedsApproval
        } else if owed && waiting_for.is_some() {
            StandingState::Waiting
        } else if overdue {
            StandingState::Overdue
        } else if owed {
            StandingState::Due
        } else if standing.next_by_itself().is_some() {
            StandingState::Scheduled
        } else {
            StandingState::Idle
        };
        let by_itself = fires_by_itself(&looked.triggers);
        let foreground_reason = if !by_itself {
            Some("no_trigger".to_owned())
        } else if !looked.capable {
            Some("picked_folder".to_owned())
        } else {
            None
        };
        let overdue_fire = match standing.owed {
            Some(ferry_db::RunTrigger::Scheduled) => standing.owed_since,
            _ => standing.next_fire.filter(|_| standing.overdue_at.is_some()),
        };
        SyncStanding {
            sync_id: sync.id.0,
            state,
            trigger: standing.owed.map(Into::into),
            owed_since_ms: standing.owed_since,
            overdue_at_ms: standing.overdue_at,
            overdue,
            overdue_notice: overdue_fire.map(|fire| {
                format!(
                    "{}.{}",
                    ferry_db::NoticeKind::Overdue.as_str(),
                    overdue_subject(sync.id, fire)
                )
            }),
            waiting_for,
            retry_at_ms: standing.retry_at.filter(|at| *at > now),
            next_run_ms: standing.next_by_itself(),
            runs_in_background: sync.enabled && foreground_reason.is_none(),
            foreground_reason,
        }
    }

    /// Where every sync stands, in the order of the list of syncs.
    /// Raises the overdue notice of each sync that has become overdue.
    pub(crate) fn standings(self: &Arc<Self>) -> Result<Vec<SyncStanding>, FerryError> {
        let now = now_ms();
        let mut out = Vec::new();
        for sync in self.db.syncs()? {
            let looked = self.look(sync, Happening::Tick)?;
            let record = self.standing_record(&looked, now);
            self.note_overdue(&looked, &record);
            out.push(record);
        }
        Ok(out)
    }

    fn note_overdue(&self, looked: &Looked, record: &SyncStanding) {
        // A sync that waits for approval has said so already, and Run
        // Now would only stop again.
        if !record.overdue
            || matches!(
                record.state,
                StandingState::Running | StandingState::NeedsApproval
            )
        {
            return;
        }
        let Some(fire) = looked.standing.owed_since else {
            return;
        };
        if !self.db.setting(&keys::SYNC_NOTIFY_OVERDUE).unwrap_or(true) {
            return;
        }
        let mut notice = NewNotice::new(
            ferry_db::NoticeKind::Overdue,
            overdue_subject(looked.sync.id, fire),
        )
        .of_sync(looked.sync.id);
        if let Some(reason) = &record.waiting_for {
            notice = notice.with_detail(reason.clone());
        }
        self.raise(&notice);
    }

    /// Raises a notice and tells the app that one waits.
    pub(crate) fn raise(&self, notice: &NewNotice) {
        match self.db.raise_notice(notice, now_ms()) {
            Ok(Some(_)) => {
                crate::log::info(
                    self,
                    "notice",
                    &format!("raised {} {}", notice.kind.as_str(), notice.subject),
                );
                self.bus.emit(Event::NoticesWaiting {
                    count: self.notices_waiting(),
                });
            }
            Ok(None) => {}
            Err(error) => crate::log::warn(self, "notice", &format!("not raised: {error}")),
        }
    }

    fn notices_waiting(&self) -> u32 {
        self.db.waiting_notices().map_or(0, |notices| {
            u32::try_from(notices.len()).unwrap_or(u32::MAX)
        })
    }

    /// What a run that has ended deserves to be said about (SPEC §21.4).
    /// A run a person started while looking at the app says nothing: its
    /// result is on the screen.
    pub(crate) fn after_run(&self, sync_id: i64, trigger: RunTrigger, outcome: &RunOutcome) {
        let run = &outcome.run;
        let sync = SyncId(sync_id);
        let on = |setting: &ferry_db::Setting<bool>, default: bool| {
            self.db.setting(setting).unwrap_or(default)
        };
        let day = now_ms().div_euclid(ferry_db::DAY_MS);
        let settled = matches!(
            run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        );
        if settled {
            // It ran: an overdue notice nobody has seen yet is no longer
            // true.
            let _ = self
                .db
                .withdraw_notices(ferry_db::NoticeKind::Overdue, sync);
        }
        let line = format!(
            "run {} of sync {sync_id} ({}) ended {}{}",
            run.id,
            ferry_db::RunTrigger::from(trigger).as_str(),
            run.result
                .map_or("open", |result| ferry_db::RunResult::from(result).as_str()),
            run.detail
                .as_deref()
                .or(run.error_code.as_deref())
                .map(|detail| format!(": {detail}"))
                .unwrap_or_default(),
        );
        if run.result == Some(RunResult::Failed) {
            crate::log::error(self, "sync", &line);
        } else {
            crate::log::info(self, "sync", &line);
        }
        if matches!(trigger, RunTrigger::Manual | RunTrigger::OnOpen) {
            return;
        }
        let about = |kind, subject: String| NewNotice::new(kind, subject).of_sync(sync);
        let conflicts: u64 = outcome.pairs.iter().map(|pair| pair.open_conflicts).sum();
        if conflicts > 0 && on(&keys::NOTIFY_CONFLICT, true) {
            self.raise(
                &about(ferry_db::NoticeKind::Conflict, format!("run:{}", run.id))
                    .of_run(RunId(run.id))
                    .with_count(conflicts),
            );
        }
        match run.result {
            Some(RunResult::StoppedByGuard) if on(&keys::NOTIFY_APPROVAL, true) => {
                let mut notice = about(
                    ferry_db::NoticeKind::NeedsApproval,
                    format!("run:{}", run.id),
                )
                .of_run(RunId(run.id));
                if let Some(detail) = &run.detail {
                    notice = notice.with_detail(detail.clone());
                }
                self.raise(&notice);
            }
            Some(RunResult::Failed) if on(&keys::NOTIFY_FAILED, true) => {
                let code = run
                    .error_code
                    .clone()
                    .or_else(|| run.detail.clone())
                    .unwrap_or_else(|| "failed".to_owned());
                if code == "cancelled" {
                    return;
                }
                // The same trouble every fifteen minutes is said once a
                // day.
                let auth = run.detail.as_deref().is_some_and(|d| d.starts_with("auth"));
                let mut notice = if auth {
                    let mut notice = about(
                        ferry_db::NoticeKind::NeedsSignIn,
                        format!("sync:{sync_id}:day:{day}"),
                    );
                    notice.connection_id = self
                        .connection_of(sync, run.detail.as_deref())
                        .map(ferry_db::ConnectionId);
                    notice
                } else {
                    about(
                        ferry_db::NoticeKind::RunFailed,
                        format!("sync:{sync_id}:{code}:day:{day}"),
                    )
                };
                notice = notice.of_run(RunId(run.id)).with_detail(code);
                self.raise(&notice);
            }
            Some(RunResult::Waiting)
                if run
                    .detail
                    .as_deref()
                    .is_some_and(|d| d.starts_with("locked"))
                    && on(&keys::NOTIFY_LOCKED_VAULT, true) =>
            {
                // SPEC §21.4: at most once a day.
                let mut notice = about(
                    ferry_db::NoticeKind::LockedVault,
                    format!("sync:{sync_id}:day:{day}"),
                )
                .of_run(RunId(run.id));
                notice.vault_id = self
                    .vault_of(sync, run.detail.as_deref())
                    .map(ferry_db::VaultId);
                if let Some(detail) = &run.detail {
                    notice = notice.with_detail(detail.clone());
                }
                self.raise(&notice);
            }
            Some(RunResult::Done | RunResult::DoneWithIssues)
                if on(&keys::NOTIFY_FINISHED, false) =>
            {
                let counts = &run.counts;
                self.raise(
                    &about(ferry_db::NoticeKind::RunFinished, format!("run:{}", run.id))
                        .of_run(RunId(run.id))
                        .with_count(counts.files_to_target + counts.files_to_hub + counts.trashed),
                );
            }
            _ => {}
        }
    }

    /// The location a run's detail names by its side (`auth:hub`,
    /// `locked:target`). For a target, the first enabled one that fits.
    fn side_of(&self, sync: SyncId, detail: Option<&str>) -> Vec<LocationId> {
        let Ok(row) = self.db.sync(sync) else {
            return Vec::new();
        };
        let targets = || -> Vec<LocationId> {
            self.db
                .pairs(sync)
                .unwrap_or_default()
                .into_iter()
                .filter(|pair| pair.enabled)
                .map(|pair| pair.target_location_id)
                .collect()
        };
        match detail.and_then(|detail| detail.rsplit(':').next()) {
            Some("hub") => vec![row.hub_location_id],
            Some("target") => targets(),
            _ => {
                let mut all = vec![row.hub_location_id];
                all.extend(targets());
                all
            }
        }
    }

    fn connection_of(&self, sync: SyncId, detail: Option<&str>) -> Option<i64> {
        self.side_of(sync, detail).into_iter().find_map(|side| {
            let mut next = Some(side);
            for _ in 0..8 {
                let location = self.db.location(next?).ok()?;
                if let Some(connection) = location.connection_id {
                    return Some(connection.0);
                }
                next = match location.kind {
                    LocationKind::Vault => location
                        .vault_id
                        .and_then(|vault| self.db.vault(vault).ok())
                        .map(|vault| vault.location_id),
                    _ => location.parent_location_id,
                };
            }
            None
        })
    }

    fn vault_of(&self, sync: SyncId, detail: Option<&str>) -> Option<i64> {
        self.side_of(sync, detail).into_iter().find_map(|side| {
            let mut next = Some(side);
            for _ in 0..8 {
                let location = self.db.location(next?).ok()?;
                if let Some(vault) = location.vault_id {
                    // The one that is locked, when several sides are
                    // vaults.
                    if self.registry.vault(vault.0).is_none() {
                        return Some(vault.0);
                    }
                }
                next = location.parent_location_id;
            }
            None
        })
    }

    fn repo_name(&self, id: ferry_db::RepoId) -> Option<String> {
        let repo = self.db.repo(id).ok()?;
        Some(self.db.location(repo.location_id).ok()?.name.clone())
    }

    fn notice_record(&self, notice: ferry_db::Notice) -> NoticeRecord {
        let sync_name = notice
            .sync_id
            .and_then(|sync| self.db.sync(sync).ok())
            .map(|sync| sync.spec.name.clone());
        NoticeRecord {
            id: notice.id.0,
            identifier: format!("{}.{}", notice.kind.as_str(), notice.subject),
            kind: notice.kind.into(),
            sync_id: notice.sync_id.map(|id| id.0),
            sync_name,
            run_id: notice.run_id.map(|id| id.0),
            connection_id: notice.connection_id.map(|id| id.0),
            vault_id: notice.vault_id.map(|id| id.0),
            detail: notice.detail,
            count: notice.count,
            raised_ms: notice.raised_at,
            repo_id: notice.repo_id.map(|id| id.0),
            repo_name: notice.repo_id.and_then(|id| self.repo_name(id)),
        }
    }

    // ------------------------------------------------------- what is due

    /// Sorts every enabled sync into what should start now, in order,
    /// and what is owed and must wait, with the reason.
    fn sort_due(self: &Arc<Self>, request: &DueRequest) -> Result<Sorted, FerryError> {
        let happening = match request.wake {
            WakeKind::AppOpened => Happening::AppOpened,
            _ => Happening::Tick,
        };
        let mut start: Vec<(Looked, RunTrigger)> = Vec::new();
        let mut waiting = Vec::new();
        for sync in self.db.syncs()? {
            if request.sync_id.is_some_and(|only| only != sync.id.0) {
                continue;
            }
            if !sync.enabled {
                if request.sync_id.is_some() {
                    return Err(
                        FerryError::new(ErrorKind::Unsupported, "sync.sync_disabled")
                            .with_message("the sync is switched off"),
                    );
                }
                continue;
            }
            let looked = self.look(sync, happening)?;
            let asked = request.sync_id.is_some();
            let by_automation = request.wake == WakeKind::Automation
                && (asked || looked.triggers.0.contains(&Trigger::Automation));
            let trigger: Option<RunTrigger> = if by_automation {
                Some(RunTrigger::Automation)
            } else if asked {
                Some(RunTrigger::Manual)
            } else {
                looked.standing.due.map(Into::into)
            };
            let owed: Option<RunTrigger> = trigger.or(looked.standing.owed.map(Into::into));
            let Some(owed) = owed else { continue };
            let since = looked.standing.owed_since;
            let wait = |reason: &str, retry: Option<i64>| DueWaiting {
                sync_id: looked.sync.id.0,
                trigger: owed,
                reason: reason.to_owned(),
                owed_since_ms: since,
                retry_at_ms: retry,
            };
            if self.is_running(looked.sync.id.0) {
                waiting.push(wait("running", None));
                continue;
            }
            if request.in_background && !looked.capable {
                waiting.push(wait("foreground_only", None));
                continue;
            }
            let Some(trigger) = trigger else {
                // Owed, and being left alone for a while.
                let reason = looked
                    .standing
                    .last_wait
                    .clone()
                    .unwrap_or_else(|| "retry_later".to_owned());
                waiting.push(wait(&reason, looked.standing.retry_at));
                continue;
            };
            if !asked && let Some(reason) = self.rests(looked.sync.id) {
                waiting.push(wait(reason, None));
                continue;
            }
            if !asked && self.awaits_approval(looked.sync.id) {
                // SPEC §6.9: its plan waits for a person. Running again
                // would only stop again.
                waiting.push(wait("needs_approval", None));
                continue;
            }
            // ARCHITECTURE §9.4: its files are in the system's hands. A
            // run now would take them back and start them again from
            // nothing; only a person asking is worth that.
            if !asked && let Some(until) = self.handed_over_until(looked.sync.id) {
                waiting.push(wait(crate::system_transfers::HANDED_OVER, Some(until)));
                continue;
            }
            if let Some(held) = looked.held
                && said(looked.standing.last_wait.as_deref(), held)
            {
                // The history already says so; saying it again at every
                // wake would bury what happened under what did not.
                waiting.push(wait(held, None));
                continue;
            }
            start.push((looked, trigger));
        }
        // The longest owed first; what was asked for by name or has no
        // owed time keeps the order of the list.
        start.sort_by_key(|(looked, _)| looked.standing.owed_since.unwrap_or(i64::MAX));
        Ok((start, waiting))
    }

    async fn wake(
        self: &Arc<Self>,
        request: DueRequest,
        cancelled: CancellationToken,
        expired: CancellationToken,
    ) -> Result<DueReport, FerryError> {
        let started_ms = now_ms();
        let (queue, mut waiting) = self.sort_due(&request)?;
        crate::log::info(
            self,
            "wake",
            &format!(
                "{:?}: {} to start, {} waiting, {} ms allowed",
                request.wake,
                queue.len(),
                waiting.len(),
                request
                    .deadline_ms
                    .map_or(-1, |deadline| deadline - started_ms)
            ),
        );
        // When to begin stopping: a little before the deadline, and less
        // than that of a short allowance.
        let stop_at = request.deadline_ms.map(|deadline| {
            let window = u64::try_from(deadline - started_ms).unwrap_or(0);
            let grace =
                (window / 10).clamp(500, u64::try_from(MAX_GRACE.as_millis()).unwrap_or(3000));
            deadline - i64::try_from(grace).unwrap_or(3000)
        });
        let left = |now: i64| {
            stop_at.map(|at| Duration::from_millis(u64::try_from(at - now).unwrap_or(0)))
        };

        let mut queue = queue.into_iter();
        let mut running: Vec<(Arc<SyncRun>, RunTrigger)> = Vec::new();
        let mut ran: Vec<DueRan> = Vec::new();
        let mut cut_off = false;
        let mut stopping = false;
        loop {
            // SPEC §6.12: so many runs at once, and no more.
            while !stopping && running.len() < self.max_runs {
                let Some((looked, trigger)) = queue.next() else {
                    break;
                };
                let sync_id = looked.sync.id.0;
                if left(now_ms()).is_some_and(|left| left < MIN_START) || expired.is_cancelled() {
                    cut_off = true;
                    waiting.push(DueWaiting {
                        sync_id,
                        trigger,
                        reason: OUT_OF_TIME.to_owned(),
                        owed_since_ms: looked.standing.owed_since,
                        retry_at_ms: None,
                    });
                    continue;
                }
                let options = self.run_options(trigger, Approval::Ask);
                match self.spawn_run(sync_id, options) {
                    Ok(run) => running.push((run, trigger)),
                    Err(error) => ran.push(DueRan {
                        sync_id,
                        run_id: None,
                        trigger,
                        result: None,
                        detail: None,
                        error_code: Some(error.detail().code),
                        cut_off: false,
                        needs_approval: false,
                        counts: RunCounts::default(),
                    }),
                }
            }
            if running.is_empty() {
                break;
            }
            let any_done = async {
                let waits = running.iter().map(|(run, _)| Box::pin(run.wait()));
                futures_util::future::select_all(waits).await.1
            };
            let deadline = async {
                match left(now_ms()) {
                    Some(left) if !stopping => tokio::time::sleep(left).await,
                    _ => std::future::pending().await,
                }
            };
            tokio::select! {
                index = any_done => {
                    let (run, trigger) = running.swap_remove(index);
                    ran.push(due_ran(&run, trigger).await);
                }
                () = deadline => {
                    stopping = true;
                    cut_off = true;
                    for (run, _) in &running {
                        run.expire();
                    }
                }
                () = expired.cancelled(), if !stopping => {
                    stopping = true;
                    cut_off = true;
                    for (run, _) in &running {
                        run.expire();
                    }
                }
                () = cancelled.cancelled(), if !stopping => {
                    stopping = true;
                    for (run, _) in &running {
                        run.cancel();
                    }
                }
            }
        }
        // What the deadline kept from starting.
        for (looked, trigger) in queue {
            cut_off |= !cancelled.is_cancelled();
            waiting.push(DueWaiting {
                sync_id: looked.sync.id.0,
                trigger,
                reason: if cancelled.is_cancelled() {
                    "cancelled"
                } else {
                    OUT_OF_TIME
                }
                .to_owned(),
                owed_since_ms: looked.standing.owed_since,
                retry_at_ms: None,
            });
        }
        // SPEC §11.3: then the repositories that are owed a run, for as
        // long as there is time. One is asked for by its sync's ID only
        // when that is what the wake is about.
        if request.sync_id.is_none() && !cut_off && !cancelled.is_cancelled() {
            let stop = expired.child_token();
            let work = self.run_due_repos(request.in_background, &stop);
            tokio::pin!(work);
            let time = async {
                match left(now_ms()) {
                    Some(left) => tokio::time::sleep(left).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = &mut work => {}
                () = time => {
                    stop.cancel();
                    work.await;
                    cut_off = true;
                }
                () = cancelled.cancelled() => {
                    stop.cancel();
                    work.await;
                }
            }
            cut_off |= expired.is_cancelled();
        }
        let report = self.close_wake(started_ms, ran, waiting, cut_off)?;
        crate::log::info(
            self,
            "wake",
            &format!(
                "ended: {} ran, {} waiting{}",
                report.ran.len(),
                report.waiting.len(),
                if report.cut_off { ", cut off" } else { "" }
            ),
        );
        Ok(report)
    }

    /// The part of a wake's report that is about what comes next.
    fn close_wake(
        self: &Arc<Self>,
        started_ms: i64,
        ran: Vec<DueRan>,
        waiting: Vec<DueWaiting>,
        cut_off: bool,
    ) -> Result<DueReport, FerryError> {
        let now = now_ms();
        let mut next_wake: Option<i64> = None;
        let (mut wants_power, mut wants_network) = (false, false);
        for sync in self.db.syncs()? {
            if !sync.enabled {
                continue;
            }
            let looked = self.look(sync, Happening::Tick)?;
            let record = self.standing_record(&looked, now);
            self.note_overdue(&looked, &record);
            if !fires_by_itself(&looked.triggers) {
                continue;
            }
            let owed = looked.standing.owed.is_some();
            let mut look_at = looked.standing.next_look(now);
            if owed
                && (looked.held.is_some()
                    || record.state == StandingState::NeedsApproval
                    || !looked.capable)
            {
                // Owed, and no time is known at which it can run: look
                // in again before long, and at the schedule's next time.
                let again = now + LOOK_AGAIN_MS;
                look_at = Some(
                    looked
                        .standing
                        .next_fire
                        .map_or(again, |next| next.min(again)),
                );
            }
            if let Some(at) = look_at {
                next_wake = Some(next_wake.map_or(at, |known| known.min(at)));
                wants_power |= looked.conditions.charging;
                wants_network |= looked.remote;
            }
        }
        if let Some(at) = self.next_repo_wake() {
            next_wake = Some(next_wake.map_or(at, |known| known.min(at)));
            wants_network = true;
        }
        Ok(DueReport {
            started_ms,
            ended_ms: now,
            ran,
            waiting,
            cut_off,
            next_wake_ms: next_wake,
            wants_power,
            wants_network,
            notices_waiting: self.notices_waiting(),
        })
    }

    // ---------------------------------------------------------- on change

    /// Something other than `except` changed a folder of a location:
    /// every sync with a side there has a change to carry, and those
    /// with the on-change trigger run once it has been quiet for their
    /// delay (SPEC §5.3). A hint only: every run still scans.
    pub(crate) fn note_change(&self, location_id: i64, except: Option<SyncId>) {
        self.note_sync_change(location_id, except);
        // SPEC §11.3: and for the repositories that hold it.
        if !self.root.is_cancelled() {
            self.note_repo_change(location_id);
        }
    }

    /// The same for syncs alone: what git itself wrote is no change for
    /// the repository it is in.
    pub(crate) fn note_sync_change(&self, location_id: i64, except: Option<SyncId>) {
        if self.root.is_cancelled() {
            return;
        }
        let Ok(syncs) = self.db.syncs() else { return };
        // The location, what it is a folder of, and the folders of it.
        let mut places = vec![LocationId(location_id)];
        if let Ok(location) = self.db.location(LocationId(location_id)) {
            places.extend(location.parent_location_id);
        }
        places.extend(
            self.db
                .sub_locations(LocationId(location_id))
                .unwrap_or_default()
                .into_iter()
                .map(|child| child.id),
        );
        for sync in syncs {
            if !sync.enabled || Some(sync.id) == except {
                continue;
            }
            if change_delay(&sync).is_none() {
                continue;
            }
            let touches = places.contains(&sync.hub_location_id)
                || self
                    .db
                    .pairs(sync.id)
                    .unwrap_or_default()
                    .iter()
                    .any(|pair| pair.enabled && places.contains(&pair.target_location_id));
            if !touches {
                continue;
            }
            self.changed_at(&sync, now_ms());
        }
    }

    /// Something in a folder of a sync changed at `at`: it runs once it
    /// has been quiet for its delay, if it has the on-change trigger.
    pub(crate) fn changed_at(&self, sync: &ferry_db::Sync, at: i64) {
        let Some(delay) = change_delay(sync) else {
            return;
        };
        self.background
            .changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(sync.id.0, at);
        self.settle_then_run(sync.id.0, delay);
    }

    /// Starts the task that waits for a sync's folders to go quiet and
    /// then runs it, unless one is waiting already.
    fn settle_then_run(&self, sync_id: i64, delay_secs: u32) {
        {
            let mut settling = self
                .background
                .settling
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if settling.insert(sync_id, ()).is_some() {
                return;
            }
        }
        let Ok(handle) = runtime::handle() else {
            return;
        };
        let core = self.this.clone();
        let stop = self.root.clone();
        let delay = i64::from(delay_secs) * 1000;
        // A folder that is written to all the time is never quiet. It gets
        // its run all the same, and another one after as long again.
        let enough = Duration::from_secs(u64::from(delay_secs.max(1))) * NEVER_QUIET;
        self.tasks.spawn_on(
            async move {
                let began = tokio::time::Instant::now();
                let mut never_quiet = false;
                loop {
                    let Some(shared) = core.upgrade() else { return };
                    let changed = shared
                        .background
                        .changes
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&sync_id)
                        .copied();
                    let Some(changed) = changed else { break };
                    // No longer than the delay, whatever became of the clock.
                    let wait = (changed + delay - now_ms()).min(delay);
                    // A run of the sync under way will not have seen a
                    // change made behind it: wait for it to end. And one
                    // that only waits for its turn is not running yet.
                    let busy = shared.is_running(sync_id)
                        || shared.running_runs().len() >= shared.max_runs;
                    never_quiet = wait > 0 && began.elapsed() >= enough;
                    if (wait <= 0 || never_quiet) && !busy {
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
                shared
                    .background
                    .settling
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&sync_id);
                shared.run_changed(sync_id, never_quiet);
                // A sync that is being left alone for a while was not run.
                // It is owed the run: nobody else may look when it is time.
                let Some(until) = shared.left_alone_until(sync_id) else {
                    return;
                };
                let waiting = |shared: &Self| {
                    let waiting = shared.background.left_alone.lock();
                    waiting
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(sync_id, until)
                };
                if waiting(&shared) == Some(until) {
                    return;
                }
                drop(shared);
                let pause = u64::try_from(until - now_ms()).unwrap_or(0);
                tokio::select! {
                    () = stop.cancelled() => return,
                    () = tokio::time::sleep(Duration::from_millis(pause)) => {}
                }
                if let Some(shared) = core.upgrade() {
                    shared.run_changed(sync_id, false);
                }
            },
            handle.handle(),
        );
    }

    /// Whether no change waits for its folder to become quiet.
    #[cfg(test)]
    pub(crate) fn nothing_settles(&self) -> bool {
        self.background
            .settling
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    /// Until when a sync whose folders changed is left alone, because its
    /// last runs did not get to their end.
    fn left_alone_until(self: &Arc<Self>, sync_id: i64) -> Option<i64> {
        let sync = self.db.sync(SyncId(sync_id)).ok()?;
        let standing = self.look(sync, Happening::Tick).ok()?.standing;
        standing.owed?;
        standing.retry_at.filter(|at| *at > now_ms())
    }

    /// Runs a sync whose folders changed and have gone quiet, when its
    /// standing says the change is due and nothing holds it back. With
    /// `never_quiet` they are still being written to, and have been for
    /// long enough.
    fn run_changed(self: &Arc<Self>, sync_id: i64, never_quiet: bool) {
        let Ok(sync) = self.db.sync(SyncId(sync_id)) else {
            return;
        };
        if !sync.enabled || self.is_running(sync_id) {
            return;
        }
        let Ok(looked) = self.look(sync, Happening::Tick) else {
            return;
        };
        let due = if never_quiet {
            looked.standing.retry_at.is_none_or(|at| at <= now_ms())
        } else {
            looked.standing.due == Some(ferry_db::RunTrigger::OnChange)
        };
        if !due {
            return;
        }
        if self.rests(SyncId(sync_id)).is_some()
            || self.awaits_approval(SyncId(sync_id))
            || self.handed_over_until(SyncId(sync_id)).is_some()
            || looked
                .held
                .is_some_and(|held| said(looked.standing.last_wait.as_deref(), held))
        {
            return;
        }
        let options = self.run_options(RunTrigger::OnChange, Approval::Ask);
        if let Err(error) = self.spawn_run(sync_id, options) {
            crate::log::warn(
                self,
                "sync",
                &format!("on-change run not started: {}", error.detail().code),
            );
        }
    }

    /// A run of a sync ended. When it settled, the change it has now
    /// seen is forgotten, unless something changed behind it.
    pub(crate) fn run_ended(&self, sync_id: i64, run_started_ms: i64, settled: bool) {
        if !settled {
            return;
        }
        let mut changes = self
            .background
            .changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if changes
            .get(&sync_id)
            .is_some_and(|at| *at <= run_started_ms)
        {
            changes.remove(&sync_id);
        }
    }
}

/// How long a sync's folders have to be quiet after a change, when it has
/// the on-change trigger.
pub(crate) fn change_delay(sync: &ferry_db::Sync) -> Option<u32> {
    let triggers = Triggers::from_json(&sync.triggers).unwrap_or_default();
    triggers.0.iter().find_map(|trigger| match trigger {
        Trigger::OnChange { delay_secs } => Some(*delay_secs),
        _ => None,
    })
}

fn overdue_subject(sync: SyncId, fire: i64) -> String {
    format!("sync:{}:owed:{fire}", sync.0)
}

async fn due_ran(run: &SyncRun, trigger: RunTrigger) -> DueRan {
    match run.wait().await {
        Ok(outcome) => DueRan {
            sync_id: run.sync_id(),
            run_id: Some(outcome.run.id),
            trigger,
            result: outcome.run.result,
            cut_off: outcome.run.detail.as_deref() == Some(OUT_OF_TIME),
            detail: outcome.run.detail,
            error_code: outcome.run.error_code,
            needs_approval: outcome.needs_approval,
            counts: outcome.run.counts,
        },
        Err(error) => DueRan {
            sync_id: run.sync_id(),
            run_id: run.run_id(),
            trigger,
            result: None,
            detail: None,
            error_code: Some(error.detail().code),
            cut_off: false,
            needs_approval: false,
            counts: RunCounts::default(),
        },
    }
}

#[uniffi::export]
impl Core {
    /// Runs what is due until a deadline: the one call a background
    /// task, a Shortcuts action or a timer makes (SPEC §19.4).
    ///
    /// Report the environment first ([`Core::report_environment`]): the
    /// conditions of SPEC §5.4 are judged from what was last reported.
    /// The syncs that are owed a run start in order, the longest owed
    /// first, two at a time (SPEC §6.12). A sync that a condition holds
    /// back is not started; it is listed with the reason. Nothing is
    /// started with too little time left to do anything, and a little
    /// before the deadline every run is stopped at a safe point: what it
    /// finished is in the snapshot, it ends *waiting* with the detail
    /// `out_of_time`, and the next wake carries on from there. Nothing
    /// is lost by being cut off (SPEC §7, P4).
    ///
    /// Returns at once with a handle. Call [`DueRun::expire`] from the
    /// system's expiration handler, then `wait` for the report, which
    /// says what ran, what waits and why, and when the core next wants
    /// to be woken.
    ///
    /// # Errors
    ///
    /// `Internal` when the core has stopped.
    pub fn run_due_until(&self, request: DueRequest) -> Result<Arc<DueRun>, FerryError> {
        self.shared.ensure_running()?;
        let shared = Arc::clone(&self.shared);
        let expired = CancellationToken::new();
        let token = expired.clone();
        let job = Job::spawn(
            &self.shared.tasks,
            &self.shared.root,
            move |job| async move { shared.wake(request, job.token().clone(), token).await },
        )?;
        Ok(Arc::new(DueRun { job, expired }))
    }

    /// What [`Core::run_due_until`] would do now, without doing it: an
    /// empty `ran`, and in `waiting` both what would start (reason
    /// `due`) and what must wait. For a screen, and for deciding what to
    /// ask the system for.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn due_report(&self, request: DueRequest) -> Result<DueReport, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let started = now_ms();
            let (start, mut waiting) = shared.sort_due(&request)?;
            let mut first: Vec<DueWaiting> = start
                .into_iter()
                .map(|(looked, trigger)| DueWaiting {
                    sync_id: looked.sync.id.0,
                    trigger,
                    reason: "due".to_owned(),
                    owed_since_ms: looked.standing.owed_since,
                    retry_at_ms: None,
                })
                .collect();
            first.append(&mut waiting);
            shared.close_wake(started, Vec::new(), first, false)
        })
        .await
    }

    /// Where one sync stands against its triggers and conditions now
    /// (SPEC §16.3): due, waiting for something named, overdue, or
    /// scheduled for a time. Reads the database and what was last
    /// reported of the device; touches no store.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn sync_standing(&self, sync_id: i64) -> Result<SyncStanding, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let sync = shared.db.sync(SyncId(sync_id))?;
            let looked = shared.look(sync, Happening::Tick)?;
            let record = shared.standing_record(&looked, now_ms());
            shared.note_overdue(&looked, &record);
            Ok(record)
        })
        .await
    }

    /// Where every sync stands, in the order of the list of syncs.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn sync_standings(&self) -> Result<Vec<SyncStanding>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.standings() }).await
    }

    /// Hands over the notices that wait, oldest first, at most `limit`
    /// (SPEC §21.4). Each notice is returned by exactly one call, ever,
    /// in this process or a later one: show it when it is returned.
    /// [`Event::NoticesWaiting`] says when to call.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written; nothing is taken.
    pub async fn take_notices(&self, limit: u32) -> Result<Vec<NoticeRecord>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            Ok(shared
                .db
                .take_notices(limit, now_ms())?
                .into_iter()
                .map(|notice| shared.notice_record(notice))
                .collect())
        })
        .await
    }

    /// How many notices wait for [`Core::take_notices`].
    #[must_use]
    pub fn notices_waiting(&self) -> u32 {
        self.shared.notices_waiting()
    }

    /// A file in a folder of a location changed by other means than
    /// Ferry: what the platform's folder watcher calls. Syncs with the
    /// on-change trigger and a side there run once the folder has been
    /// quiet for their delay (SPEC §5.3). Changes Ferry makes itself
    /// need no call. A watcher also reports what a sync's own run wrote;
    /// that costs one further run, which finds nothing to do and writes
    /// nothing, so it ends there. Dropping such notices would also drop
    /// what a person changed while the run was under way.
    pub fn note_changed(&self, location_id: i64) {
        self.shared.note_change(location_id, None);
    }
}

#[cfg(test)]
mod tests;
