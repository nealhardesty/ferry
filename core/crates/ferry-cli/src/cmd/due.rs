//! `ferry due`: what a background wake would do, and doing it (SPEC
//! §5.7, §15.4). The device's state, which an app reports and a terminal
//! has none of, is stated with flags.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ferry_ffi::{
    Core, DeviceEnvironment, DueReport, DueRequest, NetworkKind, NoticeRecord, RunResult,
    StandingState, SyncStanding, WakeKind,
};
use serde::Serialize;

use crate::app::App;
use crate::args::{Args, Flag};
use crate::fail::{
    EXIT_SYNC_FAILED, EXIT_SYNC_ISSUES, EXIT_SYNC_STOPPED, EXIT_SYNC_WAITING, Failure,
};
use crate::{Command, action, out};

const DEVICE: &[Flag] = &[
    Flag::value(
        "network",
        "<kind>",
        "the network the device is on: wifi (the default), cellular, wired, other, offline",
    ),
    Flag::value("wifi", "<name>", "the Wi-Fi network's name"),
    Flag::switch("battery", "on battery; without it the device is on power"),
    Flag::switch("low-power", "in Low Power Mode"),
    Flag::value(
        "tailscale",
        "<address>",
        "Tailscale is connected, with this address",
    ),
];

const WAKE: &[Flag] = &[
    Flag::value(
        "network",
        "<kind>",
        "the network the device is on: wifi (the default), cellular, wired, other, offline",
    ),
    Flag::value("wifi", "<name>", "the Wi-Fi network's name"),
    Flag::switch("battery", "on battery; without it the device is on power"),
    Flag::switch("low-power", "in Low Power Mode"),
    Flag::value(
        "tailscale",
        "<address>",
        "Tailscale is connected, with this address",
    ),
    Flag::switch("opened", "as if the app had just been opened"),
    Flag::switch("automation", "as a Shortcuts action would"),
    Flag::switch(
        "background",
        "as a background task: leave syncs that need the app open",
    ),
    Flag::value("sync", "<sync>", "only this sync, due or not"),
    Flag::value(
        "deadline",
        "<seconds>",
        "stop cleanly within this many seconds, as a background task must",
    ),
];

pub(crate) const COMMAND: Command = Command {
    name: "due",
    summary: "see which syncs are due, and run them as a background sync would",
    about: "A sync with a schedule is due when its time has come, and overdue until it has\n\
            run. 'ferry due list' shows the status of every sync; 'ferry due run' does what the\n\
            app does in a background sync: runs what is due, longest overdue first, until a\n\
            deadline, and reports what ran, what waits and why, and when to look again.\n\n\
            A terminal has no battery and no Wi-Fi name, so the device's state is whatever the\n\
            flags say: on power and on Wi-Fi unless told otherwise. That makes the conditions of\n\
            a sync testable: 'ferry due list --battery' shows a sync that wants power as waiting for\n\
            it. Run from cron or launchd, 'ferry due run' is background sync on a computer.\n\n\
            'ferry due notices' prints what the app would have notified about, once: a notice\n\
            that has been printed is not printed again.",
    actions: &[
        action!(
            "list",
            "",
            "the status of every sync, and what a background sync would run",
            WAKE,
            list
        ),
        action!("run", "", "run what is due, until the deadline", WAKE, run),
        action!(
            "notices",
            "",
            "take the notices that wait, and print them",
            DEVICE,
            notices
        ),
    ],
};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The device the flags describe.
fn device(args: &Args) -> Result<DeviceEnvironment, Failure> {
    let network = match args.value("network").unwrap_or("wifi") {
        "wifi" => NetworkKind::Wifi,
        "cellular" | "mobile" => NetworkKind::Cellular,
        "wired" | "ethernet" => NetworkKind::Wired,
        "other" => NetworkKind::Other,
        "offline" | "none" => NetworkKind::Offline,
        other => {
            return Err(Failure::usage(format!(
                "--network {other}: wifi, cellular, wired, other or offline"
            )));
        }
    };
    Ok(DeviceEnvironment {
        network,
        wifi_name: args.value("wifi").map(str::to_owned),
        on_power: !args.has("battery"),
        low_power_mode: args.has("low-power"),
        tailscale_addresses: args
            .value("tailscale")
            .map(|address| vec![address.to_owned()])
            .unwrap_or_default(),
        ..DeviceEnvironment::default()
    })
}

/// The wake the flags describe.
async fn request(app: &App, args: &Args) -> Result<DueRequest, Failure> {
    let wake = if args.has("automation") {
        WakeKind::Automation
    } else if args.has("opened") {
        WakeKind::AppOpened
    } else if args.has("background") {
        WakeKind::BackgroundProcessing
    } else {
        WakeKind::Timer
    };
    let sync_id = match args.value("sync") {
        Some(name) => Some(app.sync(name).await?.sync.id),
        None => None,
    };
    let deadline_ms = args
        .number::<u32>("deadline")?
        .map(|seconds| now_ms() + i64::from(seconds) * 1000);
    Ok(DueRequest {
        wake,
        deadline_ms,
        sync_id,
        in_background: args.has("background"),
    })
}

const fn state_word(state: StandingState) -> &'static str {
    match state {
        StandingState::Off => "off",
        StandingState::Running => "running",
        StandingState::NeedsApproval => "needs approval",
        StandingState::Waiting => "waiting",
        StandingState::Overdue => "overdue",
        StandingState::Due => "due",
        StandingState::Scheduled => "scheduled",
        StandingState::Idle => "idle",
    }
}

const fn result_word(result: Option<RunResult>) -> &'static str {
    match result {
        None => "did not end",
        Some(RunResult::Done) => "done",
        Some(RunResult::DoneWithIssues) => "done with problems",
        Some(RunResult::Waiting) => "waiting",
        Some(RunResult::StoppedByGuard) => "needs approval",
        Some(RunResult::Failed) => "failed",
    }
}

const fn exit_of(result: Option<RunResult>) -> u8 {
    match result {
        Some(RunResult::Done) => 0,
        Some(RunResult::DoneWithIssues) => EXIT_SYNC_ISSUES,
        Some(RunResult::StoppedByGuard) => EXIT_SYNC_STOPPED,
        Some(RunResult::Waiting) => EXIT_SYNC_WAITING,
        Some(RunResult::Failed) | None => EXIT_SYNC_FAILED,
    }
}

fn when(ms: Option<i64>) -> String {
    match ms {
        None => "-".to_owned(),
        Some(ms) if ms <= now_ms() => "now".to_owned(),
        Some(ms) => out::time(ms),
    }
}

/// What `ferry due list` prints.
#[derive(Serialize)]
struct Listed {
    standings: Vec<Named>,
    wake: DueReport,
}

#[derive(Serialize)]
struct Named {
    name: String,
    #[serde(flatten)]
    standing: SyncStanding,
}

async fn names(core: &Core) -> Result<std::collections::HashMap<i64, String>, Failure> {
    Ok(core
        .syncs()
        .await?
        .into_iter()
        .map(|sync| (sync.sync.id, sync.sync.settings.name))
        .collect())
}

fn name_of(names: &std::collections::HashMap<i64, String>, id: i64) -> String {
    names.get(&id).cloned().unwrap_or_else(|| format!("#{id}"))
}

fn describe_wake(
    report: &DueReport,
    names: &std::collections::HashMap<i64, String>,
    dry: bool,
) -> String {
    let mut text = String::new();
    for ran in &report.ran {
        text.push_str(&format!(
            "{}: {}{}\n",
            name_of(names, ran.sync_id),
            result_word(ran.result),
            ran.detail
                .as_deref()
                .or(ran.error_code.as_deref())
                .map(|detail| format!(" ({detail})"))
                .unwrap_or_default(),
        ));
    }
    for waits in &report.waiting {
        let name = name_of(names, waits.sync_id);
        if dry && waits.reason == "due" {
            text.push_str(&format!("{name}: would run\n"));
        } else {
            text.push_str(&format!("{name}: not run, {}\n", waits.reason));
        }
    }
    if report.ran.is_empty() && report.waiting.is_empty() {
        text.push_str("Nothing is due.\n");
    }
    if report.cut_off {
        text.push_str("Stopped at the deadline; the rest continues at the next background sync.\n");
    }
    text.push_str(&format!("Look again: {}", when(report.next_wake_ms)));
    if report.next_wake_ms.is_none() {
        text.push_str(" (nothing is scheduled)");
    }
    if report.notices_waiting > 0 {
        text.push_str(&format!(
            "\n{} to tell you about: 'ferry due notices'",
            report.notices_waiting
        ));
    }
    text
}

async fn list(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    app.state_device(device(&args)?).await?;
    let wake = core.due_report(request(&app, &args).await?).await?;
    let names = names(&core).await?;
    let standings = core
        .sync_standings()
        .await?
        .into_iter()
        .map(|standing| Named {
            name: name_of(&names, standing.sync_id),
            standing,
        })
        .collect();
    let listed = Listed { standings, wake };
    app.out.result(&listed, |listed| {
        let rows: Vec<Vec<String>> = listed
            .standings
            .iter()
            .map(|named| {
                let standing = &named.standing;
                let mut state = state_word(standing.state).to_owned();
                if standing.overdue && standing.state != StandingState::Overdue {
                    state.push_str(", overdue");
                }
                vec![
                    named.name.clone(),
                    state,
                    standing.waiting_for.clone().unwrap_or_default(),
                    when(standing.next_run_ms),
                    if standing.runs_in_background {
                        "yes".to_owned()
                    } else {
                        standing.foreground_reason.clone().unwrap_or_default()
                    },
                ]
            })
            .collect();
        let mut text = if rows.is_empty() {
            "No syncs.\n".to_owned()
        } else {
            out::table(
                &["SYNC", "STATUS", "WAITS FOR", "NEXT", "IN BACKGROUND"],
                &rows,
            )
        };
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&describe_wake(&listed.wake, &names, true));
        text
    });
    Ok(())
}

async fn run(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    app.state_device(device(&args)?).await?;
    let request = request(&app, &args).await?;
    // Nothing stays unlocked between commands, so a sync through a vault
    // waits for it unless its password is kept ('ferry vault unlock
    // --keep'); nobody is asked for one here, as nobody would be at night.
    app.goes_on();
    let report = app.ended(core.run_due_until(request)?).await?;
    let names = names(&core).await?;
    app.out
        .result(&report, |report| describe_wake(report, &names, false));
    let worst = report
        .ran
        .iter()
        .map(|ran| exit_of(ran.result))
        .max()
        .unwrap_or(0);
    if worst == 0 {
        Ok(())
    } else {
        Err(Failure::Quiet(worst))
    }
}

fn describe_notice(notice: &NoticeRecord) -> String {
    let sync = notice
        .sync_name
        .clone()
        .unwrap_or_else(|| "Ferry".to_owned());
    let detail = notice
        .detail
        .as_deref()
        .map(|detail| format!(" ({detail})"))
        .unwrap_or_default();
    let what = match notice.kind {
        ferry_ffi::NoticeKind::Overdue => "is overdue".to_owned(),
        ferry_ffi::NoticeKind::NeedsApproval => "needs approval".to_owned(),
        ferry_ffi::NoticeKind::Conflict => format!("raised {} conflicts", notice.count),
        ferry_ffi::NoticeKind::RunFailed => "failed".to_owned(),
        ferry_ffi::NoticeKind::NeedsSignIn => "needs a sign-in".to_owned(),
        ferry_ffi::NoticeKind::LockedVault => "is waiting for a locked vault".to_owned(),
        ferry_ffi::NoticeKind::RepoAttention => "needs attention".to_owned(),
        ferry_ffi::NoticeKind::RunFinished => format!("finished, {} files", notice.count),
    };
    format!("{}  {sync} {what}{detail}", out::time(notice.raised_ms))
}

async fn notices(app: Arc<App>, args: Args) -> Result<(), Failure> {
    args.done()?;
    let core = app.core().await?;
    app.state_device(device(&args)?).await?;
    // Standing is what notices that a sync has become overdue.
    core.sync_standings().await?;
    let taken = core.take_notices(100).await?;
    app.out.result(&taken, |taken| {
        if taken.is_empty() {
            "Nothing to tell you about.".to_owned()
        } else {
            taken
                .iter()
                .map(describe_notice)
                .collect::<Vec<_>>()
                .join("\n")
        }
    });
    Ok(())
}
