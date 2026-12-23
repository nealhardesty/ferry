//! Triggers and conditions as typed data, and the pure function that says
//! what is due (SPEC §5.3, §5.4).
//!
//! The scheduling itself, the part that wakes the app, belongs to each
//! platform and arrives in phase 3 (SPEC §15). What is here is everything
//! that must behave identically on both: the shapes the database stores
//! (ARCHITECTURE §8: the JSON columns belong to the crate that reads
//! them), and two pure functions over them:
//!
//! * [`unmet`]: which conditions the environment does not meet, checked
//!   for each target separately;
//! * [`due`]: whether a sync should run now, and because of which trigger.
//!
//! # The stored shapes
//!
//! Triggers are a JSON array. A trigger without settings is a string; one
//! with settings is an object with one key:
//!
//! ```json
//! ["manual", "on_open", {"on_change": {"delay_secs": 5}},
//!  {"scheduled": {"every": {"minutes": 60}}},
//!  {"scheduled": {"daily": {"hour": 2, "minute": 0}}}, "automation"]
//! ```
//!
//! Conditions are a JSON object; a key left out has its default:
//!
//! ```json
//! {"wifi_only": true, "wifi_names": ["Home"], "charging": false,
//!  "tailscale": false, "not_low_power": false}
//! ```

use ferry_db::RunTrigger;
use serde::{Deserialize, Serialize};

use crate::names::civil;

/// When a scheduled trigger fires (SPEC §5.3: every 15 minutes up to daily
/// at a set time).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Schedule {
    /// Every so many minutes. Never less than
    /// [`Schedule::MIN_INTERVAL_MINUTES`].
    Every {
        /// The interval.
        minutes: u32,
    },
    /// Once a day at a local time, such as nightly at 02:00.
    Daily {
        /// 0 to 23.
        hour: u8,
        /// 0 to 59.
        minute: u8,
    },
    /// A five-field cron expression: minute, hour, day of month, month,
    /// day of week. Not in the interface; available from the command-line
    /// build.
    Cron {
        /// The expression.
        expr: String,
    },
}

impl Schedule {
    /// The shortest interval a schedule may ask for (SPEC §5.3).
    pub const MIN_INTERVAL_MINUTES: u32 = 15;
}

/// One way a sync starts (SPEC §5.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// Pull to refresh, the Sync button, or Run Now.
    Manual,
    /// The app came to the foreground.
    OnOpen,
    /// A few seconds after a file is saved in Ferry, or a change feed
    /// reports something.
    OnChange {
        /// How long to wait after the last change.
        #[serde(default = "default_change_delay")]
        delay_secs: u32,
    },
    /// On a schedule.
    Scheduled(Schedule),
    /// A Shortcuts action, or a request from an automation app.
    Automation,
}

const fn default_change_delay() -> u32 {
    5
}

/// A sync's triggers, as the `sync.triggers` column stores them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Triggers(pub Vec<Trigger>);

impl Default for Triggers {
    /// Manual and on open: the default of SPEC §18.
    fn default() -> Self {
        Self(vec![Trigger::Manual, Trigger::OnOpen])
    }
}

impl Triggers {
    /// Reads the stored JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not a list of triggers this build knows.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(value)
    }

    /// The JSON to store.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Whether a manual run is offered.
    #[must_use]
    pub fn allows_manual(&self) -> bool {
        self.0.contains(&Trigger::Manual)
    }
}

/// Which networks a sync may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conditions {
    /// Wi-Fi (or a wired network) only. The default.
    #[serde(default = "yes")]
    pub wifi_only: bool,
    /// When not empty, only on Wi-Fi networks with one of these names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wifi_names: Vec<String>,
    /// Only while charging.
    #[serde(default)]
    pub charging: bool,
    /// Only while Tailscale is connected (SPEC §8.8).
    #[serde(default)]
    pub tailscale: bool,
    /// Not in Low Power Mode.
    #[serde(default)]
    pub not_low_power: bool,
}

const fn yes() -> bool {
    true
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            wifi_only: true,
            wifi_names: Vec::new(),
            charging: false,
            tailscale: false,
            not_low_power: false,
        }
    }
}

impl Conditions {
    /// No condition at all: what the command-line build and the tests use.
    #[must_use]
    pub fn none() -> Self {
        Self {
            wifi_only: false,
            ..Self::default()
        }
    }

    /// Reads the stored JSON.
    ///
    /// # Errors
    ///
    /// When the JSON is not a conditions object.
    pub fn from_json(value: &serde_json::Value) -> Result<Self, serde_json::Error> {
        Self::deserialize(value)
    }

    /// The JSON to store.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

/// The network the device is on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    /// None.
    Offline,
    /// Wi-Fi. The name is known only with location permission
    /// (SPEC §19.3).
    Wifi {
        /// The network's name, when the app may read it.
        name: Option<String>,
    },
    /// A wired network. Treated as Wi-Fi.
    Wired,
    /// Mobile data.
    Mobile,
    /// The app has not said. Conditions on the network count as met: the
    /// command-line build has no notion of Wi-Fi.
    #[default]
    Unknown,
}

/// What the app reports about the device, when a run is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    /// The network.
    pub network: Network,
    /// Whether the device is charging. `None` when unknown, which meets
    /// the condition.
    pub charging: Option<bool>,
    /// Whether Tailscale is connected.
    pub tailscale: Option<bool>,
    /// Whether Low Power Mode is on.
    pub low_power: Option<bool>,
}

impl Environment {
    /// Parallel transfers in a run (SPEC §5.5, §23): four on Wi-Fi, two
    /// on mobile data.
    #[must_use]
    pub fn parallel_transfers(&self) -> usize {
        match self.network {
            Network::Mobile => 2,
            _ => 4,
        }
    }

    /// Whether the smaller size limit for mobile data applies
    /// (SPEC §6.14).
    #[must_use]
    pub fn on_mobile_data(&self) -> bool {
        self.network == Network::Mobile
    }
}

/// A condition the environment does not meet (SPEC §5.4). A run held by
/// one ends as *waiting*, with the condition named (SPEC §5.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Unmet {
    /// There is no network.
    Offline,
    /// Wi-Fi only, and the device is on mobile data.
    NotOnWifi,
    /// The Wi-Fi network is not one of the named ones, or its name cannot
    /// be read.
    WrongWifi,
    /// Not charging.
    NotCharging,
    /// Tailscale is not connected.
    NoTailscale,
    /// Low Power Mode is on.
    LowPower,
    /// A side cannot be reached.
    Unreachable,
    /// A side is inside a locked vault (SPEC §6.18).
    Locked,
}

impl Unmet {
    /// A stable code, stored as the run's detail.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::NotOnWifi => "not_on_wifi",
            Self::WrongWifi => "wrong_wifi",
            Self::NotCharging => "not_charging",
            Self::NoTailscale => "no_tailscale",
            Self::LowPower => "low_power",
            Self::Unreachable => "unreachable",
            Self::Locked => "locked",
        }
    }
}

/// The conditions the environment does not meet, in a fixed order. Empty
/// means the run may proceed. Whether each side can be reached is found
/// out by trying; this covers what can be known beforehand.
///
/// `needs_network` is false for a pair between two device folders, which
/// no network condition can hold up.
#[must_use]
pub fn unmet(conditions: &Conditions, env: &Environment, needs_network: bool) -> Vec<Unmet> {
    let mut out = Vec::new();
    if needs_network {
        match &env.network {
            Network::Offline => out.push(Unmet::Offline),
            Network::Mobile => {
                if conditions.wifi_only || !conditions.wifi_names.is_empty() {
                    out.push(Unmet::NotOnWifi);
                }
            }
            Network::Wifi { name } => {
                if !conditions.wifi_names.is_empty()
                    && !name
                        .as_ref()
                        .is_some_and(|name| conditions.wifi_names.iter().any(|n| n == name))
                {
                    out.push(Unmet::WrongWifi);
                }
            }
            Network::Wired => {
                if !conditions.wifi_names.is_empty() {
                    out.push(Unmet::WrongWifi);
                }
            }
            Network::Unknown => {}
        }
        if conditions.tailscale && env.tailscale == Some(false) {
            out.push(Unmet::NoTailscale);
        }
    }
    if conditions.charging && env.charging == Some(false) {
        out.push(Unmet::NotCharging);
    }
    if conditions.not_low_power && env.low_power == Some(true) {
        out.push(Unmet::LowPower);
    }
    out
}

/// Something that just happened, offered to [`due`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Happening {
    /// Nothing: a timer tick.
    Tick,
    /// The app came to the foreground.
    AppOpened,
    /// A file in one of the sync's folders was last changed at this time.
    Changed {
        /// When, in Unix milliseconds.
        at: i64,
    },
}

/// What [`due`] needs to know about time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Now, in Unix milliseconds.
    pub now: i64,
    /// Minutes east of UTC, for daily schedules, which are in local time.
    pub utc_offset_minutes: i32,
    /// When the sync last started a run for any reason. `None` when it
    /// never has.
    pub last_run: Option<i64>,
}

/// Whether a sync should run now, and which trigger says so. Pure: the
/// same arguments give the same answer.
///
/// A manual or automation trigger is never "due": those runs are asked
/// for. A scheduled trigger is due when a firing time lies after the last
/// run and not after now, so a firing missed while the app slept is caught
/// up once, not once per missed slot.
#[must_use]
pub fn due(triggers: &Triggers, happening: Happening, moment: Moment) -> Option<RunTrigger> {
    for trigger in &triggers.0 {
        match (trigger, happening) {
            (Trigger::OnOpen, Happening::AppOpened) => return Some(RunTrigger::OnOpen),
            (Trigger::OnChange { delay_secs }, Happening::Changed { at }) => {
                let settled = at.saturating_add(i64::from(*delay_secs) * 1000) <= moment.now;
                let seen = moment.last_run.is_some_and(|last| last >= at);
                if settled && !seen {
                    return Some(RunTrigger::OnChange);
                }
            }
            _ => {}
        }
    }
    for trigger in &triggers.0 {
        if let Trigger::Scheduled(schedule) = trigger
            && schedule_due(schedule, moment)
        {
            return Some(RunTrigger::Scheduled);
        }
    }
    None
}

/// The next time a schedule fires strictly after `after`, in Unix
/// milliseconds. `None` for a cron expression that cannot be read or that
/// never fires within four years.
#[must_use]
pub fn next_fire(schedule: &Schedule, after: i64, utc_offset_minutes: i32) -> Option<i64> {
    const MINUTE: i64 = 60_000;
    const DAY: i64 = 86_400_000;
    let offset = i64::from(utc_offset_minutes) * MINUTE;
    match schedule {
        Schedule::Every { minutes } => {
            let step = i64::from((*minutes).max(Schedule::MIN_INTERVAL_MINUTES)) * MINUTE;
            Some(after.saturating_add(step))
        }
        Schedule::Daily { hour, minute } => {
            let local = after + offset;
            let midnight = local - local.rem_euclid(DAY);
            let at = midnight
                + i64::from((*hour).min(23)) * 3_600_000
                + i64::from((*minute).min(59)) * MINUTE;
            let at = if at > local { at } else { at + DAY };
            Some(at - offset)
        }
        Schedule::Cron { expr } => {
            let cron = Cron::parse(expr)?;
            // Walk minute by minute; four years covers 29 February.
            let mut at = (after + offset).div_euclid(MINUTE) * MINUTE + MINUTE;
            let end = at + 4 * 366 * DAY;
            while at < end {
                let c = civil(at, 0);
                if !cron.months.contains(c.month) {
                    at = (at - at.rem_euclid(DAY)) + DAY;
                    continue;
                }
                if !cron.day_matches(c.day, c.weekday) {
                    at = (at - at.rem_euclid(DAY)) + DAY;
                    continue;
                }
                if !cron.hours.contains(c.hour) {
                    at = (at - at.rem_euclid(3_600_000)) + 3_600_000;
                    continue;
                }
                if cron.minutes.contains(c.minute) {
                    return Some(at - offset);
                }
                at += MINUTE;
            }
            None
        }
    }
}

/// When a sync's schedule next asks for a run, in Unix milliseconds
/// (SPEC §5.3). `None` when the sync has no scheduled trigger, or only a
/// cron expression that cannot be read: its other triggers (opening the
/// app, a change, a person) fire at times nobody can know in advance.
///
/// It is the earliest firing of any schedule that [`due`] would honour,
/// so a time that is not after `moment.now` means the run is owed and
/// starts the next time the platform asks what is due. Pure, like `due`.
#[must_use]
pub fn next_scheduled(triggers: &Triggers, moment: Moment) -> Option<i64> {
    triggers
        .0
        .iter()
        .filter_map(|trigger| match trigger {
            Trigger::Scheduled(schedule) => next_of(schedule, moment),
            _ => None,
        })
        .min()
}

/// The firing of one schedule that [`schedule_due`] is waiting for.
fn next_of(schedule: &Schedule, moment: Moment) -> Option<i64> {
    match (schedule, moment.last_run) {
        (Schedule::Every { .. }, None) => Some(moment.now),
        (_, None) => {
            // A time of day that passed within the hour is still owed;
            // otherwise the next one.
            let recent = next_fire(schedule, moment.now - 86_400_000, moment.utc_offset_minutes)
                .filter(|at| *at <= moment.now && moment.now - at < 3_600_000);
            recent.or_else(|| next_fire(schedule, moment.now, moment.utc_offset_minutes))
        }
        (_, Some(last)) => next_fire(schedule, last, moment.utc_offset_minutes),
    }
}

fn schedule_due(schedule: &Schedule, moment: Moment) -> bool {
    match (schedule, moment.last_run) {
        // Never run: an interval is due at once; a time of day waits for
        // its time, which is found by looking back one day.
        (Schedule::Every { .. }, None) => true,
        (_, None) => next_fire(schedule, moment.now - 86_400_000, moment.utc_offset_minutes)
            .is_some_and(|at| at <= moment.now && moment.now - at < 3_600_000),
        (_, Some(last)) => {
            next_fire(schedule, last, moment.utc_offset_minutes).is_some_and(|at| at <= moment.now)
        }
    }
}

/// A set of small numbers, as a bit mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Field(u64);

impl Field {
    fn contains(self, value: u32) -> bool {
        value < 64 && self.0 & (1 << value) != 0
    }

    fn parse(text: &str, min: u32, max: u32) -> Option<Self> {
        let mut mask = 0_u64;
        for part in text.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((range, step)) => (range, step.parse::<u32>().ok().filter(|s| *s > 0)?),
                None => (part, 1),
            };
            let (lo, hi) = if range == "*" {
                (min, max)
            } else if let Some((lo, hi)) = range.split_once('-') {
                (lo.parse().ok()?, hi.parse().ok()?)
            } else {
                let one: u32 = range.parse().ok()?;
                // `5/15` means from 5 to the end, every 15.
                (one, if part.contains('/') { max } else { one })
            };
            if lo < min || hi > max || lo > hi {
                return None;
            }
            let mut value = lo;
            while value <= hi {
                mask |= 1 << value;
                value += step;
            }
        }
        Some(Self(mask))
    }
}

/// A five-field cron expression: minute, hour, day of month, month, day of
/// week (0 or 7 is Sunday). Numbers, `*`, lists, ranges and steps; no
/// names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cron {
    minutes: Field,
    hours: Field,
    days: Field,
    months: Field,
    weekdays: Field,
    any_day: bool,
    any_weekday: bool,
}

impl Cron {
    fn parse(expr: &str) -> Option<Self> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields.as_slice() else {
            return None;
        };
        let mut weekdays = Field::parse(weekday, 0, 7)?;
        if weekdays.contains(7) {
            weekdays = Field(weekdays.0 | 1);
        }
        Some(Self {
            minutes: Field::parse(minute, 0, 59)?,
            hours: Field::parse(hour, 0, 23)?,
            days: Field::parse(day, 1, 31)?,
            months: Field::parse(month, 1, 12)?,
            weekdays,
            any_day: *day == "*",
            any_weekday: *weekday == "*",
        })
    }

    /// Cron's rule: when both day fields are restricted, either may match.
    fn day_matches(&self, day: u32, weekday_monday0: u32) -> bool {
        // Cron counts Sunday as 0; `civil` counts Monday as 0.
        let weekday = (weekday_monday0 + 1) % 7;
        let by_day = self.days.contains(day);
        let by_weekday = self.weekdays.contains(weekday);
        match (self.any_day, self.any_weekday) {
            (true, true) => true,
            (false, true) => by_day,
            (true, false) => by_weekday,
            (false, false) => by_day || by_weekday,
        }
    }
}

/// Checks a cron expression without scheduling anything.
#[must_use]
pub fn cron_is_valid(expr: &str) -> bool {
    Cron::parse(expr).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOUR: i64 = 3_600_000;
    /// 2026-12-22 14:32:10 UTC, a Tuesday.
    const NOW: i64 = 1_797_949_930_000;

    fn moment(now: i64, last_run: Option<i64>) -> Moment {
        Moment {
            now,
            utc_offset_minutes: 0,
            last_run,
        }
    }

    #[test]
    fn spec_5_3_the_databases_placeholder_shapes_are_read() {
        // The defaults ferry-db writes (docs/handoff/db.md).
        let triggers = Triggers::from_json(&json!(["manual", "on_open"])).unwrap();
        assert_eq!(triggers, Triggers::default());
        let conditions = Conditions::from_json(&json!({ "wifi_only": true })).unwrap();
        assert_eq!(conditions, Conditions::default());
        assert_eq!(
            Conditions::from_json(&json!({})).unwrap(),
            Conditions::default()
        );
    }

    #[test]
    fn spec_5_3_every_trigger_round_trips() {
        let all = Triggers(vec![
            Trigger::Manual,
            Trigger::OnOpen,
            Trigger::OnChange { delay_secs: 5 },
            Trigger::Scheduled(Schedule::Every { minutes: 60 }),
            Trigger::Scheduled(Schedule::Daily { hour: 2, minute: 0 }),
            Trigger::Scheduled(Schedule::Cron {
                expr: "0 2 * * *".into(),
            }),
            Trigger::Automation,
        ]);
        let stored = all.to_json();
        assert_eq!(
            stored,
            json!([
                "manual",
                "on_open",
                {"on_change": {"delay_secs": 5}},
                {"scheduled": {"every": {"minutes": 60}}},
                {"scheduled": {"daily": {"hour": 2, "minute": 0}}},
                {"scheduled": {"cron": {"expr": "0 2 * * *"}}},
                "automation"
            ])
        );
        assert_eq!(Triggers::from_json(&stored).unwrap(), all);
        assert!(Triggers::from_json(&json!(["sometimes"])).is_err());
    }

    #[test]
    fn spec_5_4_conditions_round_trip() {
        let c = Conditions {
            wifi_only: true,
            wifi_names: vec!["Home".into()],
            charging: true,
            tailscale: true,
            not_low_power: true,
        };
        assert_eq!(Conditions::from_json(&c.to_json()).unwrap(), c);
    }

    #[test]
    fn spec_5_4_network_type() {
        let wifi_only = Conditions::default();
        let any = Conditions::none();
        let on = |network: Network| Environment {
            network,
            ..Environment::default()
        };
        assert_eq!(
            unmet(&wifi_only, &on(Network::Mobile), true),
            [Unmet::NotOnWifi]
        );
        assert_eq!(unmet(&any, &on(Network::Mobile), true), []);
        assert_eq!(
            unmet(&wifi_only, &on(Network::Wifi { name: None }), true),
            []
        );
        assert_eq!(unmet(&wifi_only, &on(Network::Wired), true), []);
        assert_eq!(unmet(&any, &on(Network::Offline), true), [Unmet::Offline]);
        assert_eq!(unmet(&wifi_only, &on(Network::Unknown), true), []);
        // Two device folders need no network at all.
        assert_eq!(unmet(&wifi_only, &on(Network::Offline), false), []);
    }

    #[test]
    fn spec_5_4_named_wifi_networks() {
        let named = Conditions {
            wifi_names: vec!["Home".into(), "Office".into()],
            ..Conditions::default()
        };
        let on = |name: Option<&str>| Environment {
            network: Network::Wifi {
                name: name.map(str::to_owned),
            },
            ..Environment::default()
        };
        assert_eq!(unmet(&named, &on(Some("Home")), true), []);
        assert_eq!(unmet(&named, &on(Some("Cafe")), true), [Unmet::WrongWifi]);
        // Without location permission the name is unknown: not met.
        assert_eq!(unmet(&named, &on(None), true), [Unmet::WrongWifi]);
    }

    #[test]
    fn spec_5_4_charging_tailscale_and_low_power() {
        let c = Conditions {
            wifi_only: false,
            charging: true,
            tailscale: true,
            not_low_power: true,
            ..Conditions::default()
        };
        let env = Environment {
            network: Network::Mobile,
            charging: Some(false),
            tailscale: Some(false),
            low_power: Some(true),
        };
        assert_eq!(
            unmet(&c, &env, true),
            [Unmet::NoTailscale, Unmet::NotCharging, Unmet::LowPower]
        );
        // What the app did not report cannot hold a run up.
        assert_eq!(unmet(&c, &Environment::default(), true), []);
    }

    #[test]
    fn spec_5_5_parallel_transfers() {
        let mobile = Environment {
            network: Network::Mobile,
            ..Environment::default()
        };
        assert_eq!(mobile.parallel_transfers(), 2);
        assert_eq!(Environment::default().parallel_transfers(), 4);
        assert!(mobile.on_mobile_data());
    }

    #[test]
    fn spec_5_3_on_open() {
        let t = Triggers::default();
        assert_eq!(
            due(&t, Happening::AppOpened, moment(NOW, None)),
            Some(RunTrigger::OnOpen)
        );
        assert_eq!(due(&t, Happening::Tick, moment(NOW, None)), None);
        let manual_only = Triggers(vec![Trigger::Manual]);
        assert_eq!(
            due(&manual_only, Happening::AppOpened, moment(NOW, None)),
            None
        );
    }

    #[test]
    fn spec_5_3_on_change_waits_a_few_seconds() {
        let t = Triggers(vec![Trigger::OnChange { delay_secs: 5 }]);
        let changed = Happening::Changed { at: NOW };
        assert_eq!(due(&t, changed, moment(NOW + 4_000, None)), None);
        assert_eq!(
            due(&t, changed, moment(NOW + 5_000, None)),
            Some(RunTrigger::OnChange)
        );
        // A run since the change has already seen it.
        assert_eq!(
            due(&t, changed, moment(NOW + 9_000, Some(NOW + 6_000))),
            None
        );
    }

    #[test]
    fn spec_5_3_scheduled_every() {
        let t = Triggers(vec![Trigger::Scheduled(Schedule::Every { minutes: 60 })]);
        assert_eq!(
            due(&t, Happening::Tick, moment(NOW, None)),
            Some(RunTrigger::Scheduled)
        );
        assert_eq!(
            due(&t, Happening::Tick, moment(NOW, Some(NOW - HOUR + 1))),
            None
        );
        assert_eq!(
            due(&t, Happening::Tick, moment(NOW, Some(NOW - HOUR))),
            Some(RunTrigger::Scheduled)
        );
        // Never more often than every 15 minutes.
        let eager = Triggers(vec![Trigger::Scheduled(Schedule::Every { minutes: 1 })]);
        assert_eq!(
            due(
                &eager,
                Happening::Tick,
                moment(NOW, Some(NOW - 14 * 60_000))
            ),
            None
        );
        assert!(
            due(
                &eager,
                Happening::Tick,
                moment(NOW, Some(NOW - 15 * 60_000))
            )
            .is_some()
        );
    }

    #[test]
    fn spec_5_3_scheduled_daily_at_a_set_time() {
        let nightly = Schedule::Daily { hour: 2, minute: 0 };
        let t = Triggers(vec![Trigger::Scheduled(nightly.clone())]);
        // 02:00 on the 23rd, UTC.
        let two = NOW - (14 * HOUR + 32 * 60_000 + 10_000) + 24 * HOUR + 2 * HOUR;
        assert_eq!(next_fire(&nightly, NOW, 0), Some(two));
        assert_eq!(due(&t, Happening::Tick, moment(two - 1, Some(NOW))), None);
        assert_eq!(
            due(&t, Happening::Tick, moment(two, Some(NOW))),
            Some(RunTrigger::Scheduled)
        );
        // Missed for three days: due once, and after running, not again
        // until the next 02:00.
        let late = two + 3 * 24 * HOUR + HOUR;
        assert!(due(&t, Happening::Tick, moment(late, Some(NOW))).is_some());
        assert_eq!(due(&t, Happening::Tick, moment(late + 1, Some(late))), None);
        // In local time: 02:00 at UTC+10 is 16:00 UTC the day before.
        assert_eq!(
            next_fire(&nightly, NOW, 600),
            Some(two - 24 * HOUR + 14 * HOUR)
        );
        // Never run: due only around its time.
        assert_eq!(due(&t, Happening::Tick, moment(NOW, None)), None);
        assert!(due(&t, Happening::Tick, moment(two + 60_000, None)).is_some());
    }

    #[test]
    fn spec_5_3_the_next_scheduled_run_is_known_and_nothing_else_is() {
        let every = Trigger::Scheduled(Schedule::Every { minutes: 60 });
        let nightly = Trigger::Scheduled(Schedule::Daily { hour: 2, minute: 0 });
        // 02:00 on the 23rd, UTC.
        let two = NOW - (14 * HOUR + 32 * 60_000 + 10_000) + 24 * HOUR + 2 * HOUR;

        // Opening the app, a change, a person: nobody knows when.
        let unknowable = Triggers(vec![
            Trigger::Manual,
            Trigger::OnOpen,
            Trigger::OnChange { delay_secs: 5 },
            Trigger::Automation,
        ]);
        assert_eq!(next_scheduled(&unknowable, moment(NOW, Some(NOW))), None);
        assert_eq!(
            next_scheduled(&Triggers(Vec::new()), moment(NOW, None)),
            None
        );

        // An interval counts from the last run; never run, it is owed now.
        let hourly = Triggers(vec![Trigger::Manual, every.clone()]);
        assert_eq!(
            next_scheduled(&hourly, moment(NOW, Some(NOW - 10 * 60_000))),
            Some(NOW + 50 * 60_000)
        );
        assert_eq!(next_scheduled(&hourly, moment(NOW, None)), Some(NOW));
        // Overdue: the time is in the past, which is how "owed" reads.
        let owed = next_scheduled(&hourly, moment(NOW, Some(NOW - 3 * HOUR))).unwrap();
        assert_eq!(owed, NOW - 2 * HOUR);

        // A time of day, in local time.
        let night = Triggers(vec![nightly.clone()]);
        assert_eq!(next_scheduled(&night, moment(NOW, Some(NOW))), Some(two));
        assert_eq!(next_scheduled(&night, moment(NOW, None)), Some(two));
        let east = Moment {
            now: NOW,
            utc_offset_minutes: 600,
            last_run: Some(NOW),
        };
        assert_eq!(next_scheduled(&night, east), Some(two - 10 * HOUR));
        // Never run and its time passed a minute ago: that firing is owed.
        assert_eq!(
            next_scheduled(&night, moment(two + 60_000, None)),
            Some(two)
        );

        // Several schedules: the earliest.
        let both = Triggers(vec![nightly, every]);
        assert_eq!(
            next_scheduled(&both, moment(NOW, Some(NOW))),
            Some(NOW + HOUR)
        );

        // Whatever `due` honours, this names no later than now, and what
        // it does not, this puts in the future.
        for last in [None, Some(NOW - 5 * HOUR), Some(NOW - 60_000), Some(NOW)] {
            for triggers in [&hourly, &night, &both] {
                let m = moment(NOW, last);
                let next = next_scheduled(triggers, m).unwrap();
                assert_eq!(
                    due(triggers, Happening::Tick, m).is_some(),
                    next <= NOW,
                    "{triggers:?} {last:?}"
                );
            }
        }

        // A cron expression nobody can read never fires.
        let broken = Triggers(vec![Trigger::Scheduled(Schedule::Cron {
            expr: "not cron".into(),
        })]);
        assert_eq!(next_scheduled(&broken, moment(NOW, Some(NOW))), None);
    }

    #[test]
    fn spec_5_3_cron_from_the_command_line() {
        let cron = |expr: &str| Schedule::Cron { expr: expr.into() };
        let start_of_minute = NOW - 10_000;
        assert_eq!(
            next_fire(&cron("* * * * *"), NOW, 0),
            Some(start_of_minute + 60_000)
        );
        assert_eq!(
            next_fire(&cron("*/15 * * * *"), NOW, 0),
            Some(start_of_minute + 13 * 60_000)
        );
        assert_eq!(
            next_fire(&cron("0 2 * * *"), NOW, 0),
            next_fire(&Schedule::Daily { hour: 2, minute: 0 }, NOW, 0)
        );
        // Sunday (0 or 7) at noon: the 27th.
        let sunday = next_fire(&cron("0 12 * * 0"), NOW, 0).unwrap();
        assert_eq!(crate::names::date_stamp(sunday, 0), "2026-12-27");
        assert_eq!(next_fire(&cron("0 12 * * 7"), NOW, 0), Some(sunday));
        // 29 February.
        let leap = next_fire(&cron("0 0 29 2 *"), NOW, 0).unwrap();
        assert_eq!(crate::names::date_stamp(leap, 0), "2028-02-29");
        // Day of month OR day of week when both are given.
        let either = next_fire(&cron("0 0 25 * 3"), NOW, 0).unwrap();
        assert_eq!(crate::names::date_stamp(either, 0), "2026-12-23");
        assert_eq!(next_fire(&cron("61 * * * *"), NOW, 0), None);
        assert_eq!(next_fire(&cron("0 0 31 2 *"), NOW, 0), None);
        assert!(cron_is_valid("5/20 1-3,7 * * 1-5"));
        assert!(!cron_is_valid("* * * *"));
        assert!(!cron_is_valid("a b c d e"));
    }
}
