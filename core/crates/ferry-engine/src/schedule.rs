//! Where a sync stands against its triggers: what is owed, since when,
//! whether it is overdue, and when to try again (SPEC §5.3, §15.1,
//! §16.3).
//!
//! [`crate::trigger`] says when a schedule fires. This module says what
//! that means for one sync at one moment, given how its last runs ended.
//! It is pure: the database is read by [`crate::Engine::standing`], the
//! clock is an argument, and the platform decides when to ask.
//!
//! # The rules
//!
//! * **A run settles a firing or it does not.** A run that ended *done*,
//!   *done with issues*, *stopped by a guard* or *failed* settles the
//!   schedule: the next run is the schedule's next firing. A run that
//!   ended *waiting* (a condition was unmet, a server did not answer, the
//!   system's time ran out), one that is still open, and one the process
//!   died under (`interrupted`) settle nothing: the run is still owed.
//! * **An unfinished run is owed to the on-change trigger too.** The
//!   change that started it is only known to the process that saw it, and
//!   the run's own record outlives that process: a run that settled nothing
//!   is owed again whether or not the change is still known.
//! * **What is owed is tried again, with patience.** After a run that
//!   settled nothing the next attempt waits [`retry_delay`]: not at all
//!   when the reason can be seen beforehand or the time simply ran out,
//!   five minutes doubling to an hour when a side did not answer.
//! * **Files left over are tried again, and never soon for ever.** A run
//!   that ended with items that failed has settled what it was asked for,
//!   so nothing is owed; but a file that somebody had open will not say
//!   that it is free. The on-change trigger looks again after
//!   [`left_over_delay`]: five minutes, doubling to four hours. A sync
//!   with a schedule alone has its next time for that.
//! * **Overdue** is a scheduled run still owed [`overdue_margin`] after
//!   its time: a quarter of the schedule's period, at least an hour and
//!   at most six. A nightly run missed at 02:00 is overdue at 08:00.

use ferry_db::{Run, RunResult, RunTrigger};

use crate::trigger::{Happening, Moment, Schedule, Trigger, Triggers, next_fire};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

/// The detail of a run that the system's deadline cut off (SPEC §16.3).
pub const OUT_OF_TIME: &str = "out_of_time";

/// How one earlier run of a sync went: what [`standing`] needs of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    /// When it started, in Unix milliseconds.
    pub started: i64,
    /// When it ended. `None` while it is open.
    pub ended: Option<i64>,
    /// What started it.
    pub trigger: RunTrigger,
    /// How it ended. `None` while it is open.
    pub result: Option<RunResult>,
    /// The unmet condition or the guard, as a code.
    pub detail: Option<String>,
    /// The error code, when it failed.
    pub code: Option<String>,
    /// It got to its end, and items of it failed in a way that another try
    /// may mend. A conflict, a file left out by a rule and a name the other
    /// side cannot hold are no such items.
    pub left_over: bool,
}

impl From<&Run> for Attempt {
    fn from(run: &Run) -> Self {
        Self {
            started: run.started_at,
            ended: run.ended_at,
            trigger: run.trigger,
            result: run.result,
            detail: run.detail.clone(),
            code: run.error_code.clone(),
            left_over: run.result == Some(RunResult::DoneWithIssues) && run.counts.failed > 0,
        }
    }
}

impl Attempt {
    /// Whether this run settles what its trigger asked for, so that the
    /// schedule moves on to its next firing.
    #[must_use]
    pub fn settles(&self) -> bool {
        match self.result {
            None | Some(RunResult::Waiting) => false,
            Some(RunResult::Failed) => self.code.as_deref() != Some(ferry_db::INTERRUPTED),
            Some(RunResult::Done | RunResult::DoneWithIssues | RunResult::StoppedByGuard) => true,
        }
    }

    /// The first part of the detail: `unreachable` of `unreachable:hub`.
    fn reason(&self) -> &str {
        let detail = self
            .detail
            .as_deref()
            .or(self.code.as_deref())
            .unwrap_or("");
        detail.split(':').next().unwrap_or(detail)
    }
}

/// How long to leave a sync alone after a run that settled nothing, by
/// the reason it gave and how many such runs there have been in a row.
///
/// A condition that can be seen beforehand needs no delay: the run is
/// not started while it is unmet, and should start the moment it is met.
/// Nor does a run the system cut off. A side that does not answer is
/// asked again after 5, 10, 20, 40 and then every 60 minutes; a locked
/// vault after 15 minutes, since only a person can change that; a run
/// the process died under after 5, so that a crash cannot loop.
#[must_use]
pub fn retry_delay(reason: &str, in_a_row: u32) -> i64 {
    match reason {
        "offline" | "not_on_wifi" | "wrong_wifi" | "not_charging" | "no_tailscale"
        | "tailscale_off" | "low_power" | OUT_OF_TIME => 0,
        "locked" => 15 * MINUTE,
        "interrupted" => 5 * MINUTE,
        _ => {
            let doublings = in_a_row.saturating_sub(1).min(4);
            ((5 * MINUTE) << doublings).min(HOUR)
        }
    }
}

/// How long after a run that left files over the next one looks at them,
/// by how many such runs there have been in a row: 5, 10, 20, 40, 80 and
/// 160 minutes, then every four hours. Each is a comparison of everything,
/// and a file that cannot be read stays that way until a person acts.
#[must_use]
pub fn left_over_delay(in_a_row: u32) -> i64 {
    let doublings = in_a_row.saturating_sub(1).min(6);
    ((5 * MINUTE) << doublings).min(4 * HOUR)
}

/// How long after its time a scheduled run may still be owed before the
/// sync is overdue: a quarter of the gap to the schedule's next firing,
/// at least an hour and at most six.
#[must_use]
pub fn overdue_margin(schedule: &Schedule, fired: i64, utc_offset_minutes: i32) -> i64 {
    let period =
        next_fire(schedule, fired, utc_offset_minutes).map_or(24 * HOUR, |next| next - fired);
    (period / 4).clamp(HOUR, 6 * HOUR)
}

/// Where one sync stands at one moment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// The trigger that says the sync should start now, when one does
    /// and the time to try again has come. Conditions are not looked at
    /// here: the caller holds the run back when one is unmet.
    pub due: Option<RunTrigger>,
    /// The trigger that is owed, whether or not it is time to try.
    pub owed: Option<RunTrigger>,
    /// Since when a run has been owed: the scheduled time that passed,
    /// or the moment a change had settled. `None` when nothing is owed.
    pub owed_since: Option<i64>,
    /// When the sync becomes overdue, or became so, if no run settles
    /// its schedule first: the owed firing plus the margin, or when no
    /// run is owed yet, the next firing plus the margin. What a platform
    /// sets a notification for in advance, since it may be given no time
    /// to say so when the moment comes (SPEC §15.1). `None` without a
    /// schedule.
    pub overdue_at: Option<i64>,
    /// Not before this: the wait after a run that settled nothing.
    pub retry_at: Option<i64>,
    /// The schedule's next firing after now. `None` without a schedule.
    pub next_fire: Option<i64>,
    /// When files that the last run left over are looked at again. Nothing
    /// is owed until then.
    pub left_over_at: Option<i64>,
    /// How many runs in a row settled nothing.
    pub unsettled: u32,
    /// Why the newest of them did not, as the run's detail.
    pub last_wait: Option<String>,
}

impl Standing {
    /// Whether the owed scheduled run is overdue at `now`.
    #[must_use]
    pub fn is_overdue(&self, now: i64) -> bool {
        self.owed == Some(RunTrigger::Scheduled) && self.overdue_at.is_some_and(|at| at <= now)
    }

    /// When the core next wants to look at this sync: now when a run is
    /// due, the retry time when one is owed, otherwise the schedule's
    /// next firing.
    #[must_use]
    pub fn next_look(&self, now: i64) -> Option<i64> {
        if self.due.is_some() {
            return Some(now);
        }
        match (self.owed.is_some(), self.retry_at, self.next_fire) {
            (true, Some(retry), _) => Some(retry.max(now)),
            _ => self.next_by_itself(),
        }
    }

    /// The next time at which something will be owed, as far as is known:
    /// the schedule's, or another look at the files left over.
    #[must_use]
    pub fn next_by_itself(&self) -> Option<i64> {
        self.next_fire.into_iter().chain(self.left_over_at).min()
    }
}

/// The local time of this device: how far it is from UTC, and how far it
/// was before that last changed, for daylight saving or for a journey.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    /// Minutes east of UTC now.
    pub utc_offset_minutes: i32,
    /// When it changed, in Unix milliseconds, and what it was before, where
    /// that was seen.
    pub before: Option<(i64, i32)>,
}

impl From<i32> for LocalTime {
    fn from(utc_offset_minutes: i32) -> Self {
        Self {
            utc_offset_minutes,
            before: None,
        }
    }
}

impl LocalTime {
    /// A moment, moved so that today's distance from UTC gives the time
    /// that the clock on the wall showed then. A daily run at 01:30 stays
    /// one at 01:30 when the clocks go back at 03:00, and is not owed a
    /// second time.
    #[must_use]
    pub fn as_shown(&self, at: i64) -> i64 {
        match self.before {
            Some((changed, was)) if at < changed => {
                at.saturating_add(i64::from(was - self.utc_offset_minutes) * MINUTE)
            }
            _ => at,
        }
    }
}

/// Where a sync stands. `history` is its runs, newest first; a handful
/// is enough, since only the unbroken row of unsettled runs at the front
/// and the newest settled run are read.
///
/// `changed_at` is when a file in one of the sync's folders last changed
/// by something other than the sync itself, when that is known.
#[must_use]
pub fn standing(
    triggers: &Triggers,
    history: &[Attempt],
    happening: Happening,
    changed_at: Option<i64>,
    now: i64,
    local: impl Into<LocalTime>,
) -> Standing {
    let local = local.into();
    let utc_offset_minutes = local.utc_offset_minutes;
    // A run from the future was noted before the clock was set back. Taken
    // at its word it would settle everything until that time comes again.
    let history: Vec<&Attempt> = history
        .iter()
        .filter(|run| run.started <= now.saturating_add(MINUTE))
        .collect();
    let unsettled = history.iter().take_while(|run| !run.settles()).count();
    let settled = history.iter().find(|run| run.settles());
    let moment = Moment {
        now,
        utc_offset_minutes,
        last_run: settled.map(|run| run.started),
    };
    let mut out = Standing {
        unsettled: u32::try_from(unsettled).unwrap_or(u32::MAX),
        ..Standing::default()
    };
    if let Some(newest) = history.first().filter(|run| !run.settles()) {
        out.last_wait = newest
            .detail
            .clone()
            .or_else(|| newest.code.clone())
            .or_else(|| newest.result.is_none().then(|| "running".to_owned()));
        // An open run is either under way or about to be closed as
        // interrupted; either way it is not for this function to rush.
        let from = newest.ended.unwrap_or(newest.started);
        let reason = if newest.result.is_none() {
            "interrupted"
        } else {
            newest.reason()
        };
        let delay = retry_delay(reason, out.unsettled);
        if delay > 0 {
            out.retry_at = Some(from.saturating_add(delay));
        }
    }

    // The schedules: the earliest firing that is owed, and the next one.
    let mut next_overdue: Option<i64> = None;
    for trigger in &triggers.0 {
        let Trigger::Scheduled(schedule) = trigger else {
            continue;
        };
        let (owed, next) = owed_and_next(schedule, moment, local);
        if let Some(fired) = owed
            && out.owed_since.is_none_or(|since| fired < since)
        {
            out.owed_since = Some(fired);
            out.owed = Some(RunTrigger::Scheduled);
            out.overdue_at = Some(fired + overdue_margin(schedule, fired, utc_offset_minutes));
        }
        if let Some(next) = next {
            if out.next_fire.is_none_or(|at| next < at) {
                out.next_fire = Some(next);
            }
            let late = next + overdue_margin(schedule, next, utc_offset_minutes);
            if next_overdue.is_none_or(|at| late < at) {
                next_overdue = Some(late);
            }
        }
    }
    if out.owed.is_none() {
        out.overdue_at = next_overdue;
    }

    // A change that has settled and that no settled run has seen.
    let change = match happening {
        Happening::Changed { at } => Some(changed_at.map_or(at, |known| known.max(at))),
        _ => changed_at,
    };
    // A run that was to carry a change and did not get to its end. What
    // changed is forgotten when the process ends; the run is not.
    let on_change = |trigger: &Trigger| matches!(trigger, Trigger::OnChange { .. });
    if out.owed.is_none()
        && triggers.0.iter().any(on_change)
        && history
            .first()
            .is_some_and(|newest| newest.result.is_some())
        && let Some(first) = unsettled.checked_sub(1).and_then(|at| history.get(at))
    {
        out.owed = Some(RunTrigger::OnChange);
        out.owed_since = Some(first.started);
    }

    // Files that a run left over, when nothing else asks for a run.
    if out.owed.is_none()
        && triggers.0.iter().any(on_change)
        && let Some(newest) = history.first().filter(|run| run.left_over)
    {
        let row = history.iter().filter(|run| run.settles());
        let row = row.take_while(|run| run.left_over).count();
        let delay = left_over_delay(u32::try_from(row).unwrap_or(u32::MAX));
        let at = newest.ended.unwrap_or(newest.started).saturating_add(delay);
        if at <= now {
            out.owed = Some(RunTrigger::OnChange);
            out.owed_since = Some(at);
        } else {
            out.left_over_at = Some(at);
        }
    }
    if out.owed.is_none()
        && let Some(at) = change
    {
        for trigger in &triggers.0 {
            let Trigger::OnChange { delay_secs } = trigger else {
                continue;
            };
            let quiet = at.saturating_add(i64::from(*delay_secs) * 1000);
            let seen = moment.last_run.is_some_and(|last| last >= at);
            if !seen {
                if quiet <= now {
                    out.owed = Some(RunTrigger::OnChange);
                    out.owed_since = Some(quiet);
                } else if out.next_fire.is_none_or(|next| quiet < next) {
                    out.next_fire = Some(quiet);
                }
            }
        }
    }

    let may_try = out.retry_at.is_none_or(|at| at <= now);
    if may_try {
        out.due = out.owed;
    }
    // Opening the app asks at once, whatever went before.
    if happening == Happening::AppOpened && triggers.0.contains(&Trigger::OnOpen) {
        out.due = Some(RunTrigger::OnOpen);
        if out.owed.is_none() {
            out.owed = Some(RunTrigger::OnOpen);
            out.owed_since = Some(now);
        }
    }
    out
}

/// For one schedule: the firing that is owed, if one is, and the first
/// firing after now.
fn owed_and_next(
    schedule: &Schedule,
    moment: Moment,
    local: LocalTime,
) -> (Option<i64>, Option<i64>) {
    let offset = moment.utc_offset_minutes;
    let first = match (schedule, moment.last_run) {
        // Never run: an interval is owed at once (SPEC §5.3).
        (Schedule::Every { .. }, None) => Some(moment.now),
        // Never run: a time of day that passed within the hour is still
        // owed; an older one was never this sync's to keep.
        (_, None) => next_fire(schedule, moment.now - 24 * HOUR, offset)
            .filter(|at| *at <= moment.now && moment.now - at < HOUR),
        (Schedule::Every { .. }, Some(last)) => next_fire(schedule, last, offset),
        (_, Some(last)) => next_fire(schedule, local.as_shown(last), offset),
    };
    let owed = first.filter(|at| *at <= moment.now);
    let next = match (schedule, owed) {
        // An interval counts from the last run, so its next firing is
        // not known until the owed run has started.
        (Schedule::Every { .. }, Some(_)) => None,
        (Schedule::Every { .. }, None) => first,
        _ => next_fire(schedule, moment.now, offset),
    };
    (owed, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000_000; // 2027-01-15 08:00:00 UTC

    fn every(minutes: u32) -> Triggers {
        Triggers(vec![Trigger::Scheduled(Schedule::Every { minutes })])
    }

    fn nightly() -> Triggers {
        Triggers(vec![Trigger::Scheduled(Schedule::Daily {
            hour: 2,
            minute: 0,
        })])
    }

    fn ran(started: i64, result: RunResult, detail: Option<&str>) -> Attempt {
        Attempt {
            started,
            ended: Some(started + 1000),
            trigger: RunTrigger::Scheduled,
            result: Some(result),
            detail: detail.map(str::to_owned),
            code: (result == RunResult::Failed).then(|| detail.unwrap_or("x").to_owned()),
            left_over: false,
        }
    }

    fn at(triggers: &Triggers, history: &[Attempt], now: i64) -> Standing {
        standing(triggers, history, Happening::Tick, None, now, 0)
    }

    #[test]
    fn an_interval_never_run_is_due_at_once_and_then_counts_from_the_last_settled_run() {
        let hourly = every(60);
        let first = at(&hourly, &[], T0);
        assert_eq!(first.due, Some(RunTrigger::Scheduled));
        assert_eq!(first.owed_since, Some(T0));

        let done = [ran(T0, RunResult::Done, None)];
        let soon = at(&hourly, &done, T0 + 30 * MINUTE);
        assert_eq!(soon.due, None);
        assert_eq!(soon.owed_since, None);
        assert_eq!(soon.next_fire, Some(T0 + HOUR));
        assert_eq!(soon.next_look(T0 + 30 * MINUTE), Some(T0 + HOUR));

        let later = at(&hourly, &done, T0 + HOUR);
        assert_eq!(later.due, Some(RunTrigger::Scheduled));
        assert_eq!(later.owed_since, Some(T0 + HOUR));
    }

    #[test]
    fn a_clock_that_was_set_back_or_jumped_ahead_costs_one_run() {
        let hourly = every(60);
        // Noted a year ahead, and then the clock was put right.
        let wrong = T0 + 365 * 24 * HOUR;
        let ahead = ran(wrong, RunResult::Done, None);
        let s = at(&hourly, std::slice::from_ref(&ahead), T0);
        assert_eq!(s.due, Some(RunTrigger::Scheduled), "not in a year");
        let history = [ran(T0, RunResult::Done, None), ahead];
        let s = at(&hourly, &history, T0 + 2000);
        assert_eq!(s.due, None, "one run, and then as ever");
        assert_eq!(s.next_fire, Some(T0 + HOUR));
        // The other way: a week in one step is one run.
        let history = [ran(T0, RunResult::Done, None)];
        let now = T0 + 7 * 24 * HOUR;
        assert_eq!(at(&hourly, &history, now).due, Some(RunTrigger::Scheduled));
        let history = [ran(now, RunResult::Done, None), history[0].clone()];
        assert_eq!(at(&hourly, &history, now + 2000).due, None);
    }

    /// Central Europe in 2027: 02:00 becomes 03:00 on 28 March, and 03:00
    /// becomes 02:00 on 31 October. Every minute of both nights.
    #[test]
    fn a_time_of_day_is_kept_on_the_nights_the_clocks_change() {
        let night = |change: i64, before: i32, after: i32, hour: u8, minute: u8| {
            let times = Triggers(vec![Trigger::Scheduled(Schedule::Daily { hour, minute })]);
            // Yesterday's run, at its time.
            let day = change - change.rem_euclid(24 * HOUR);
            let local = i64::from(hour) * HOUR + i64::from(minute) * MINUTE;
            let first = day - 24 * HOUR + local - i64::from(before) * MINUTE;
            let mut history = vec![ran(first, RunResult::Done, None)];
            let mut ran_at = Vec::new();
            let mut now = change - 3 * HOUR;
            while now < change + 12 * HOUR {
                let local = LocalTime {
                    utc_offset_minutes: if now < change { before } else { after },
                    before: (now >= change).then_some((change, before)),
                };
                if standing(&times, &history, Happening::Tick, None, now, local)
                    .due
                    .is_some()
                {
                    history.insert(0, ran(now, RunResult::Done, None));
                    let shown = now + i64::from(local.utc_offset_minutes) * MINUTE;
                    ran_at.push(shown.rem_euclid(24 * HOUR) / MINUTE);
                }
                now += MINUTE;
            }
            ran_at
        };
        const SPRING: i64 = 1_806_195_600_000; // 2027-03-28 01:00 UTC
        const AUTUMN: i64 = 1_824_944_400_000; // 2027-10-31 01:00 UTC
        // A time that is skipped comes when the clock has passed it.
        assert_eq!(night(SPRING, 60, 120, 2, 30), [180]);
        assert_eq!(night(SPRING, 60, 120, 1, 30), [90]);
        assert_eq!(night(SPRING, 60, 120, 4, 0), [240]);
        // A time that comes twice is kept once.
        assert_eq!(night(AUTUMN, 120, 60, 2, 30), [150]);
        assert_eq!(night(AUTUMN, 120, 60, 1, 30), [90]);
        assert_eq!(night(AUTUMN, 120, 60, 4, 0), [240]);
    }

    #[test]
    fn a_run_that_waited_leaves_the_firing_owed() {
        let hourly = every(60);
        let history = [
            ran(T0 + HOUR, RunResult::Waiting, Some("not_on_wifi")),
            ran(T0, RunResult::Done, None),
        ];
        let now = T0 + HOUR + 10 * MINUTE;
        let s = at(&hourly, &history, now);
        assert_eq!(s.owed_since, Some(T0 + HOUR), "still the same firing");
        assert_eq!(
            s.due,
            Some(RunTrigger::Scheduled),
            "no delay for a condition"
        );
        assert_eq!(s.unsettled, 1);
        assert_eq!(s.last_wait.as_deref(), Some("not_on_wifi"));
    }

    #[test]
    fn a_server_that_does_not_answer_is_asked_again_with_growing_patience() {
        let hourly = every(60);
        let mut history = vec![ran(T0, RunResult::Done, None)];
        let mut now = T0 + HOUR;
        let mut waits = Vec::new();
        for _ in 0..6 {
            history.insert(0, ran(now, RunResult::Waiting, Some("unreachable:target")));
            let s = at(&hourly, &history, now + 2000);
            assert_eq!(s.due, None, "not at once");
            assert_eq!(s.owed, Some(RunTrigger::Scheduled));
            let retry = s.retry_at.unwrap();
            waits.push((retry - now - 1000) / MINUTE);
            assert_eq!(s.next_look(now + 2000), Some(retry));
            now = retry;
            assert_eq!(at(&hourly, &history, now).due, Some(RunTrigger::Scheduled));
        }
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
    }

    #[test]
    fn a_cut_off_run_is_due_again_at_once_and_an_interrupted_one_after_a_pause() {
        let hourly = every(60);
        let cut = [ran(T0, RunResult::Waiting, Some(OUT_OF_TIME))];
        assert_eq!(
            at(&hourly, &cut, T0 + 2000).due,
            Some(RunTrigger::Scheduled)
        );

        let mut died = ran(T0, RunResult::Failed, Some("interrupted"));
        died.code = Some("interrupted".into());
        let s = at(&hourly, &[died.clone()], T0 + 2000);
        assert_eq!(s.due, None);
        assert_eq!(s.retry_at, Some(T0 + 1000 + 5 * MINUTE));

        // A run that failed for a reason of its own settles the firing.
        let failed = [ran(T0, RunResult::Failed, Some("auth"))];
        assert_eq!(at(&hourly, &failed, T0 + 2000).owed, None);
    }

    #[test]
    fn a_nightly_run_is_overdue_six_hours_after_its_time() {
        let two = T0 - 6 * HOUR + 24 * HOUR; // 02:00 the next day
        let history = [ran(T0, RunResult::Done, None)];
        let before = at(&nightly(), &history, two - MINUTE);
        assert_eq!(before.owed, None);
        assert_eq!(before.next_fire, Some(two));
        assert_eq!(before.overdue_at, Some(two + 6 * HOUR), "known in advance");
        assert!(!before.is_overdue(two + 7 * HOUR), "nothing is owed yet");

        let owed = at(&nightly(), &history, two + HOUR);
        assert_eq!(owed.owed_since, Some(two));
        assert_eq!(owed.overdue_at, Some(two + 6 * HOUR));
        assert!(!owed.is_overdue(two + HOUR));
        assert!(owed.is_overdue(two + 6 * HOUR));
        assert_eq!(owed.next_fire, Some(two + 24 * HOUR));
    }

    #[test]
    fn the_margin_is_a_quarter_of_the_period_between_one_hour_and_six() {
        let m = |minutes| overdue_margin(&Schedule::Every { minutes }, T0, 0) / MINUTE;
        assert_eq!(m(15), 60);
        assert_eq!(m(60), 60);
        assert_eq!(m(8 * 60), 120);
        assert_eq!(m(24 * 60), 360);
        let weekly = Schedule::Cron {
            expr: "0 3 * * 1".into(),
        };
        assert_eq!(overdue_margin(&weekly, T0, 0), 6 * HOUR);
    }

    #[test]
    fn a_nightly_sync_never_run_owes_only_a_time_within_the_hour() {
        let two = T0 - 6 * HOUR;
        assert_eq!(
            at(&nightly(), &[], T0).owed,
            None,
            "six hours ago is not owed"
        );
        let just = at(&nightly(), &[], two + 10 * MINUTE);
        assert_eq!(just.due, Some(RunTrigger::Scheduled));
        assert_eq!(just.owed_since, Some(two));
    }

    #[test]
    fn a_change_is_owed_once_it_is_quiet_and_until_a_settled_run_has_seen_it() {
        let on_change = Triggers(vec![Trigger::OnChange { delay_secs: 5 }]);
        let changed = Some(T0);
        let early = standing(&on_change, &[], Happening::Tick, changed, T0 + 1000, 0);
        assert_eq!(early.due, None);
        assert_eq!(early.next_fire, Some(T0 + 5000));
        let quiet = standing(&on_change, &[], Happening::Tick, changed, T0 + 5000, 0);
        assert_eq!(quiet.due, Some(RunTrigger::OnChange));
        assert_eq!(quiet.overdue_at, None, "only a schedule can be overdue");

        let seen = [ran(T0 + 6000, RunResult::Done, None)];
        let after = standing(&on_change, &seen, Happening::Tick, changed, T0 + 9000, 0);
        assert_eq!(after.owed, None);
        let waited = [ran(T0 + 6000, RunResult::Waiting, Some("not_on_wifi"))];
        let still = standing(&on_change, &waited, Happening::Tick, changed, T0 + 9000, 0);
        assert_eq!(still.due, Some(RunTrigger::OnChange));
    }

    #[test]
    fn a_run_that_did_not_get_to_its_end_is_owed_to_the_on_change_trigger_without_a_known_change() {
        let on_change = Triggers(vec![Trigger::OnChange { delay_secs: 5 }]);
        let at = |triggers: &Triggers, history: &[Attempt], now| {
            standing(triggers, history, Happening::Tick, None, now, 0)
        };
        let mut died = ran(T0, RunResult::Failed, None);
        died.code = Some("interrupted".into());
        let ended = died.ended.unwrap();
        let early = at(&on_change, std::slice::from_ref(&died), ended + MINUTE);
        assert_eq!(early.due, None);
        assert_eq!(early.owed, Some(RunTrigger::OnChange));
        assert_eq!(early.owed_since, Some(T0));
        assert_eq!(early.retry_at, Some(ended + 5 * MINUTE));
        assert_eq!(
            early.next_look(ended + MINUTE),
            Some(ended + 5 * MINUTE),
            "somebody has to know when to look again"
        );
        let later = at(&on_change, std::slice::from_ref(&died), ended + 5 * MINUTE);
        assert_eq!(later.due, Some(RunTrigger::OnChange));

        // The same for one that waited, since the first of the row.
        let row = [
            ran(T0 + HOUR, RunResult::Waiting, Some("unreachable:hub")),
            died.clone(),
            ran(T0 - HOUR, RunResult::Done, None),
        ];
        let waits = at(&on_change, &row, T0 + 2 * HOUR);
        assert_eq!(waits.owed_since, Some(T0));
        assert_eq!(waits.due, Some(RunTrigger::OnChange));

        // Once a run got to its end, or was stopped for somebody to look
        // at, nothing is owed; nor to a sync that is only run by hand.
        for result in [RunResult::Done, RunResult::StoppedByGuard] {
            let row = [ran(T0 + HOUR, result, None), died.clone()];
            assert_eq!(at(&on_change, &row, T0 + 9 * HOUR).owed, None);
        }
        let by_hand = Triggers(vec![Trigger::Manual, Trigger::OnOpen]);
        let died = std::slice::from_ref(&died);
        assert_eq!(at(&by_hand, died, T0 + HOUR).owed, None);
    }

    #[test]
    fn files_left_over_are_looked_at_again_ever_more_rarely() {
        let on_change = Triggers(vec![Trigger::OnChange { delay_secs: 5 }]);
        let left = |started: i64| Attempt {
            left_over: true,
            ..ran(started, RunResult::DoneWithIssues, None)
        };
        let mut history = Vec::new();
        let mut now = T0;
        let mut waits = Vec::new();
        for _ in 0..9 {
            let newest = left(now);
            let ended = newest.ended.unwrap();
            history.insert(0, newest);
            let after = standing(&on_change, &history, Happening::Tick, None, ended, 0);
            assert_eq!((after.owed, after.due, after.retry_at), (None, None, None));
            let again = after.left_over_at.unwrap();
            assert_eq!(after.next_look(ended), Some(again));
            let then = standing(&on_change, &history, Happening::Tick, None, again, 0);
            assert_eq!(then.due, Some(RunTrigger::OnChange));
            waits.push((again - ended) / MINUTE);
            now = again;
        }
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 240, 240, 240]);

        // A change is not held up by it, and nor is a schedule.
        let changed = Some(now + MINUTE);
        let soon = now + 2 * MINUTE;
        let seen = standing(&on_change, &history, Happening::Tick, changed, soon, 0);
        assert_eq!(seen.due, Some(RunTrigger::OnChange));
        let mut both = every(15);
        both.0.extend(on_change.0.clone());
        let thrice = [left(T0), left(T0 - HOUR), left(T0 - 2 * HOUR)];
        let ended = thrice[0].ended.unwrap();
        let timed = standing(&both, &thrice, Happening::Tick, None, ended, 0);
        assert_eq!(timed.left_over_at, Some(ended + 20 * MINUTE));
        assert!(timed.next_fire < timed.left_over_at);
        assert_eq!(timed.next_look(ended), timed.next_fire);

        // One good run ends the row, and so does a guard.
        for result in [RunResult::Done, RunResult::StoppedByGuard] {
            let mut ended = history.clone();
            ended.insert(0, ran(now, result, None));
            let after = standing(
                &on_change,
                &ended,
                Happening::Tick,
                None,
                now + 99 * HOUR,
                0,
            );
            assert_eq!((after.owed, after.left_over_at), (None, None));
        }
        // Problems that no run can mend, and syncs that are not for this.
        let conflicts = [ran(T0, RunResult::DoneWithIssues, None)];
        let after = standing(&on_change, &conflicts, Happening::Tick, None, soon, 0);
        assert_eq!((after.owed, after.left_over_at), (None, None));
        let by_hand = Triggers(vec![Trigger::Manual]);
        let after = standing(&by_hand, &history, Happening::Tick, None, now + 9 * HOUR, 0);
        assert_eq!((after.owed, after.left_over_at), (None, None));
    }

    #[test]
    fn opening_the_app_asks_at_once_whatever_went_before() {
        let triggers = Triggers(vec![Trigger::OnOpen, Trigger::Manual]);
        let history = [ran(T0, RunResult::Waiting, Some("unreachable:hub"))];
        let tick = standing(&triggers, &history, Happening::Tick, None, T0 + 2000, 0);
        assert_eq!(tick.due, None);
        let open = standing(
            &triggers,
            &history,
            Happening::AppOpened,
            None,
            T0 + 2000,
            0,
        );
        assert_eq!(open.due, Some(RunTrigger::OnOpen));
        // Manual and automation alone are never due.
        let manual = Triggers(vec![Trigger::Manual, Trigger::Automation]);
        assert_eq!(
            standing(&manual, &[], Happening::AppOpened, None, T0, 0),
            Standing::default()
        );
    }
}
