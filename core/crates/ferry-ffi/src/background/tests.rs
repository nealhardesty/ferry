//! Unattended sync through the boundary: what is due, the deadline,
//! standing, notices and the on-change trigger, between device folders.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferry_db::{RunResult as DbResult, RunTrigger as DbTrigger, SyncId};

use super::*;
use crate::core::testing::{config, device_draft, started};
use crate::core::{DeviceEnvironment, NetworkKind, Tuning};
use crate::events::testing::Recorder;
use crate::services::Services;
use crate::syncs::{SyncConditions, SyncDraft, SyncMode, SyncTrigger, new_sync_draft};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

async fn folder(core: &Core, name: &str, path: &Path) -> i64 {
    core.add_location(device_draft(name, path, true))
        .await
        .unwrap()
        .id
}

fn no_conditions() -> SyncConditions {
    SyncConditions {
        wifi_only: false,
        wifi_names: Vec::new(),
        charging: false,
        tailscale: false,
        not_low_power: false,
    }
}

/// A two-way sync between two new folders under `dir`, with these
/// triggers and conditions. Returns the sync and the two folders' IDs.
async fn sync_of(
    core: &Core,
    dir: &Path,
    name: &str,
    triggers: Vec<SyncTrigger>,
    conditions: SyncConditions,
) -> (i64, i64, i64) {
    let hub = folder(core, &format!("{name} hub"), &dir.join(format!("{name}-a"))).await;
    let target = folder(
        core,
        &format!("{name} target"),
        &dir.join(format!("{name}-b")),
    )
    .await;
    let draft = SyncDraft {
        triggers,
        conditions: Some(conditions),
        ..new_sync_draft(name.into(), hub, vec![target], SyncMode::TwoWay)
    };
    let sync = core.add_sync(draft).await.unwrap().sync.sync.id;
    (sync, hub, target)
}

/// Sets a sync to review its first run (SPEC §6.10), so that its first
/// run stops to ask whatever it would do.
async fn review_first_run(core: &Core, sync: i64) {
    let mut settings = core.sync(sync).await.unwrap().sync.settings;
    settings.review_first_run = true;
    core.update_sync(sync, settings).await.unwrap();
}

/// Runs a sync by hand to its end, approving its first plan.
async fn settle(core: &Core, sync: i64) {
    let first = core
        .start_sync(sync, RunTrigger::Manual)
        .unwrap()
        .wait()
        .await
        .unwrap();
    if first.needs_approval {
        let done = core
            .approve_run(first.run.id)
            .unwrap()
            .wait()
            .await
            .unwrap();
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
    }
}

/// Writes a run into the history as if it had happened `ago` before now.
fn past_run(core: &Core, sync: i64, ago: i64, result: DbResult, detail: Option<&str>) {
    let db = core.database();
    let at = now_ms() - ago;
    let run = db
        .start_run(SyncId(sync), DbTrigger::Scheduled, at)
        .unwrap();
    db.finish_run(run.id, result, detail, None, at + 1000)
        .unwrap();
}

fn wake(kind: WakeKind) -> DueRequest {
    DueRequest {
        wake: kind,
        deadline_ms: None,
        sync_id: None,
        in_background: true,
    }
}

async fn run_wake(core: &Core, request: DueRequest) -> DueReport {
    core.run_due_until(request).unwrap().wait().await.unwrap()
}

fn environment(on_power: bool, network: NetworkKind) -> DeviceEnvironment {
    DeviceEnvironment {
        network,
        on_power,
        ..DeviceEnvironment::default()
    }
}

/// SPEC §6.10, D-19: a wake in the background follows the same rule as a
/// person. A new sync whose first run only copies is run by the first
/// wake, to its end, and nobody is asked or told to come and look; one
/// whose first run is risky waits, and says why.
#[test]
fn a_new_scheduled_sync_is_run_by_the_first_wake_unless_its_first_run_is_risky() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (safe, _, _) = sync_of(
            &core,
            dir.path(),
            "Safe",
            vec![SyncTrigger::Every { minutes: 30 }],
            no_conditions(),
        )
        .await;
        let (risky, _, _) = sync_of(
            &core,
            dir.path(),
            "Risky",
            vec![SyncTrigger::Every { minutes: 30 }],
            no_conditions(),
        )
        .await;
        write(&dir.path().join("Safe-a"), "one.txt", b"one");
        write(&dir.path().join("Risky-a"), "one.txt", b"one");
        write(
            &dir.path().join("Risky-b"),
            "one.txt",
            b"another one entirely",
        );

        let first = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(first.ran.len(), 2, "{first:?}");
        let of = |sync: i64| first.ran.iter().find(|ran| ran.sync_id == sync).unwrap();
        assert_eq!(of(safe).result, Some(RunResult::Done), "{first:?}");
        assert!(!of(safe).needs_approval);
        assert!(dir.path().join("Safe-b/one.txt").exists());
        assert_eq!(of(risky).result, Some(RunResult::StoppedByGuard));
        assert!(of(risky).needs_approval);
        assert_eq!(
            std::fs::read(dir.path().join("Risky-b/one.txt")).unwrap(),
            b"another one entirely"
        );

        // One notice, for the one that waits, with the reason as a code
        // the core has words for.
        let notices = core.take_notices(10).await?;
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].kind, NoticeKind::NeedsApproval);
        assert_eq!(notices[0].sync_id, Some(risky));
        assert_eq!(notices[0].detail.as_deref(), Some("first_run_conflicts"));
        assert!(crate::error_words("first_run_conflicts".into()).is_some());
        assert_eq!(
            core.sync_standing(risky).await?.state,
            StandingState::NeedsApproval
        );
        assert_ne!(
            core.sync_standing(safe).await?.state,
            StandingState::NeedsApproval
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_new_scheduled_sync_stops_to_ask_once_says_so_once_and_then_keeps_its_schedule() {
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    crate::runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Nightly",
            vec![SyncTrigger::Every { minutes: 30 }],
            no_conditions(),
        )
        .await;
        review_first_run(&core, sync).await;
        write(&dir.path().join("Nightly-a"), "one.txt", b"one");

        // Never run, an interval is owed at once (SPEC §5.3).
        let before = core.sync_standing(sync).await?;
        assert_eq!(before.state, StandingState::Due);
        assert_eq!(before.trigger, Some(RunTrigger::Scheduled));
        assert!(before.runs_in_background);
        let dry = core
            .due_report(wake(WakeKind::BackgroundProcessing))
            .await?;
        assert!(dry.ran.is_empty());
        assert_eq!(dry.waiting[0].reason, "due");
        assert!(dry.next_wake_ms.is_some_and(|at| at <= now_ms()));

        // The first wake runs it; the sync reviews its first run, so its
        // first plan stops to ask, and a notice says so, since nobody is
        // looking.
        let first = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(first.ran.len(), 1, "{first:?}");
        assert_eq!(first.ran[0].result, Some(RunResult::StoppedByGuard));
        assert!(first.ran[0].needs_approval && !first.cut_off);
        assert_eq!(first.notices_waiting, 1);
        assert!(!dir.path().join("Nightly-b/one.txt").exists());
        recorder
            .wait_for(|event| matches!(event, Event::NoticesWaiting { count: 1 }))
            .await;

        // Stopping to ask settled that firing. When the next one comes
        // and nobody has answered, it is not run again to stop again.
        let second = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
        assert!(
            second.ran.is_empty() && second.waiting.is_empty(),
            "{second:?}"
        );
        past_run(
            &core,
            sync,
            2 * HOUR,
            DbResult::StoppedByGuard,
            Some("first_run"),
        );
        let third = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
        assert!(third.ran.is_empty(), "{third:?}");
        assert_eq!(third.waiting[0].reason, "needs_approval");
        assert_eq!(core.sync_runs(sync, None, 10).await?.runs.len(), 2);
        assert_eq!(
            core.sync_standing(sync).await?.state,
            StandingState::NeedsApproval
        );

        // The notice is handed over once.
        let notices = core.take_notices(10).await?;
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].kind, NoticeKind::NeedsApproval);
        assert_eq!(notices[0].sync_name.as_deref(), Some("Nightly"));
        assert_eq!(notices[0].run_id, first.ran[0].run_id);
        assert_eq!(notices[0].detail.as_deref(), Some("first_run"));
        assert!(core.take_notices(10).await?.is_empty());
        assert_eq!(core.notices_waiting(), 0);

        // Approved, it is done, and the schedule says when it runs next.
        let run_id = first.ran[0].run_id.unwrap();
        let done = core.approve_run(run_id)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done));
        assert!(dir.path().join("Nightly-b/one.txt").exists());
        let after = core.sync_standing(sync).await?;
        assert_eq!(after.state, StandingState::Scheduled);
        let next = done.run.started_ms + 30 * MINUTE;
        assert_eq!(after.next_run_ms, Some(next));
        assert_eq!(after.overdue_at_ms, Some(next + HOUR), "known in advance");
        assert!(after.overdue_notice.is_some());
        let idle = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
        assert!(idle.ran.is_empty() && idle.waiting.is_empty());
        assert_eq!(idle.next_wake_ms, Some(next));
        assert!(!idle.wants_power && !idle.wants_network);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_condition_holds_a_run_back_by_name_and_the_wait_is_recorded_once() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let conditions = SyncConditions {
            charging: true,
            ..no_conditions()
        };
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Power",
            vec![SyncTrigger::Every { minutes: 60 }],
            conditions,
        )
        .await;
        core.report_environment(environment(true, NetworkKind::Wifi));
        settle(&core, sync).await;
        // Its last settled run was two hours ago: a run has been owed
        // for one, and became overdue just now.
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);
        write(&dir.path().join("Power-a"), "new.txt", b"new");

        core.report_environment(environment(false, NetworkKind::Wifi));
        let first = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(first.ran.len(), 1, "{first:?}");
        assert_eq!(first.ran[0].result, Some(RunResult::Waiting));
        assert_eq!(first.ran[0].detail.as_deref(), Some("not_charging"));
        assert!(first.wants_power);
        let runs = core.sync_runs(sync, None, 20).await?.runs.len();

        // Woken again and again on battery, the history does not fill
        // with waits: the sync is listed with its reason and left alone.
        for _ in 0..3 {
            let again = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
            assert!(again.ran.is_empty(), "{again:?}");
            assert_eq!(again.waiting.len(), 1);
            assert_eq!(again.waiting[0].reason, "not_charging");
            assert_eq!(again.waiting[0].sync_id, sync);
            assert!(again.next_wake_ms.is_some());
        }
        assert_eq!(core.sync_runs(sync, None, 20).await?.runs.len(), runs);
        assert!(core.due_syncs(false).await?.is_empty());
        assert!(core.run_due(false)?.is_empty());

        // Waiting, with the condition named, and overdue as well: the
        // notice says so once, with the reason.
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Waiting);
        assert_eq!(standing.waiting_for.as_deref(), Some("not_charging"));
        assert!(standing.overdue);
        core.sync_standings().await?;
        let notices = core.take_notices(10).await?;
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].kind, NoticeKind::Overdue);
        assert_eq!(notices[0].detail.as_deref(), Some("not_charging"));
        assert_eq!(
            Some(&notices[0].identifier),
            standing.overdue_notice.as_ref()
        );
        core.sync_standings().await?;
        assert!(core.take_notices(10).await?.is_empty(), "said once");

        // On power, the next wake runs it.
        core.report_environment(environment(true, NetworkKind::Wifi));
        assert_eq!(
            core.due_syncs(false).await?,
            [DueSync {
                sync_id: sync,
                trigger: RunTrigger::Scheduled
            }]
        );
        let ran = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(ran.ran[0].result, Some(RunResult::Done), "{ran:?}");
        assert!(dir.path().join("Power-b/new.txt").exists());
        assert_eq!(
            core.sync_standing(sync).await?.state,
            StandingState::Scheduled
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

use crate::sync_runs::DueSync;

#[test]
fn a_sync_given_no_time_is_overdue_and_an_unseen_notice_is_withdrawn_when_it_runs() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Late",
            vec![SyncTrigger::Every { minutes: 60 }],
            no_conditions(),
        )
        .await;
        settle(&core, sync).await;
        past_run(&core, sync, 3 * HOUR, DbResult::Done, None);
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Overdue);
        assert!(standing.overdue && standing.waiting_for.is_none());
        assert!(
            standing
                .owed_since_ms
                .is_some_and(|at| now_ms() - at > HOUR)
        );
        assert_eq!(core.notices_waiting(), 1);

        // The setting switches the notice off, not the status.
        core.take_notices(10).await?;
        core.set_setting_bool("sync.notify_overdue".into(), false)
            .await?;
        past_run(&core, sync, 4 * HOUR, DbResult::Done, None);
        assert!(core.sync_standing(sync).await?.overdue);
        assert_eq!(core.notices_waiting(), 0);
        core.set_setting_bool("sync.notify_overdue".into(), true)
            .await?;
        past_run(&core, sync, 5 * HOUR, DbResult::Done, None);
        core.sync_standing(sync).await?;
        assert_eq!(core.notices_waiting(), 1);

        // It runs before anybody saw the notice: there is nothing left
        // to say.
        let ran = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(ran.ran[0].result, Some(RunResult::Done), "{ran:?}");
        assert_eq!(ran.notices_waiting, 0);
        assert!(core.take_notices(10).await?.is_empty());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn nothing_starts_without_the_time_to_stop_and_what_waits_says_out_of_time() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Short",
            vec![SyncTrigger::Every { minutes: 60 }],
            no_conditions(),
        )
        .await;
        settle(&core, sync).await;
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);
        let runs = core.sync_runs(sync, None, 20).await?.runs.len();
        let report = run_wake(
            &core,
            DueRequest {
                deadline_ms: Some(now_ms() + 1500),
                ..wake(WakeKind::BackgroundRefresh)
            },
        )
        .await;
        assert!(report.ran.is_empty(), "{report:?}");
        assert!(report.cut_off);
        assert_eq!(report.waiting[0].reason, "out_of_time");
        assert!(report.next_wake_ms.is_some_and(|at| at <= now_ms()));
        assert_eq!(core.sync_runs(sync, None, 20).await?.runs.len(), runs);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_run_the_system_expires_is_waiting_loses_nothing_and_the_next_wake_finishes_it() {
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let (a, b) = (dir.path().join("Big-a"), dir.path().join("Big-b"));
    crate::runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Big",
            vec![SyncTrigger::Every { minutes: 60 }],
            no_conditions(),
        )
        .await;
        settle(&core, sync).await;
        let files = 1500;
        for i in 0..files {
            write(
                &a,
                &format!("d{}/f{i:04}.txt", i % 7),
                format!("file {i}").as_bytes(),
            );
        }
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);

        // The system takes the time away as the first file lands.
        let due = core.run_due_until(wake(WakeKind::BackgroundProcessing))?;
        recorder
            .wait_for(|event| matches!(event, Event::SyncItemFinished { .. }))
            .await;
        due.expire();
        let report = due.wait().await?;
        assert!(report.cut_off, "{report:?}");
        assert_eq!(report.ran.len(), 1);
        let ran = &report.ran[0];
        assert_eq!(ran.result, Some(RunResult::Waiting), "{ran:?}");
        assert_eq!(ran.detail.as_deref(), Some("out_of_time"));
        assert!(ran.cut_off && ran.error_code.is_none());
        let there = walk(&b);
        assert!(
            there < files,
            "the run was cut off, {there} of {files} arrived"
        );
        assert!(
            !names(&b).iter().any(|name| name.contains(".~tmp-")),
            "no temporary file is left"
        );
        // Still owed, at once, and not held to be anybody's fault.
        assert!(report.next_wake_ms.is_some_and(|at| at <= now_ms()));
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.trigger, Some(RunTrigger::Scheduled));
        assert_eq!(standing.waiting_for, None);
        assert!(
            core.take_notices(10)
                .await?
                .iter()
                .all(|n| n.kind == NoticeKind::Overdue)
        );

        // The next wake carries on and finishes: nothing was lost.
        let next = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(next.ran[0].result, Some(RunResult::Done), "{next:?}");
        assert!(!next.cut_off);
        assert_eq!(walk(&b), files);
        assert_eq!(walk(&a), files);
        for i in [0, 700, files - 1] {
            let path = format!("d{}/f{i:04}.txt", i % 7);
            assert_eq!(
                std::fs::read(b.join(&path)).unwrap(),
                std::fs::read(a.join(&path)).unwrap()
            );
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// The files below a folder that are not Ferry's own.
fn names(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_dir() {
                if name != ".sync-trash" {
                    stack.push(entry.path());
                }
            } else {
                out.push(name);
            }
        }
    }
    out
}

fn walk(root: &Path) -> usize {
    names(root).len()
}

#[test]
fn the_longest_owed_runs_first_and_a_named_sync_runs_whether_due_or_not() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let hourly = vec![SyncTrigger::Every { minutes: 60 }];
        let (one, _, _) = sync_of(&core, dir.path(), "One", hourly.clone(), no_conditions()).await;
        let (two, _, _) = sync_of(&core, dir.path(), "Two", hourly.clone(), no_conditions()).await;
        let (three, _, _) = sync_of(&core, dir.path(), "Three", hourly, no_conditions()).await;
        for sync in [one, two, three] {
            settle(&core, sync).await;
        }
        past_run(&core, one, 2 * HOUR, DbResult::Done, None);
        past_run(&core, two, 5 * HOUR, DbResult::Done, None);
        // Three is not due.
        let dry = core.due_report(wake(WakeKind::Timer)).await?;
        let order: Vec<i64> = dry.waiting.iter().map(|w| w.sync_id).collect();
        assert_eq!(order, [two, one], "the longest owed first");
        let report = run_wake(&core, wake(WakeKind::Timer)).await;
        let mut ran: Vec<i64> = report.ran.iter().map(|r| r.sync_id).collect();
        ran.sort_unstable();
        assert_eq!(ran, [one, two]);
        assert!(report.ran.iter().all(|r| r.result == Some(RunResult::Done)));

        // Run Now, and a Shortcuts action that names a sync.
        let named = run_wake(
            &core,
            DueRequest {
                sync_id: Some(three),
                ..wake(WakeKind::Timer)
            },
        )
        .await;
        assert_eq!(named.ran.len(), 1);
        assert_eq!(named.ran[0].trigger, RunTrigger::Manual);
        let shortcut = run_wake(
            &core,
            DueRequest {
                sync_id: Some(three),
                ..wake(WakeKind::Automation)
            },
        )
        .await;
        assert_eq!(shortcut.ran[0].trigger, RunTrigger::Automation);
        assert_eq!(shortcut.ran[0].result, Some(RunResult::Done));

        // Switched off, a named sync is refused; unnamed, it is left out.
        core.set_sync_enabled(three, false).await?;
        let refused = core
            .run_due_until(DueRequest {
                sync_id: Some(three),
                ..wake(WakeKind::Automation)
            })?
            .wait()
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "sync.sync_disabled");
        assert_eq!(core.sync_standing(three).await?.state, StandingState::Off);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_shortcut_runs_the_syncs_that_wait_for_automation() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (auto, _, _) = sync_of(
            &core,
            dir.path(),
            "Auto",
            vec![SyncTrigger::Automation],
            no_conditions(),
        )
        .await;
        let (manual, _, _) = sync_of(
            &core,
            dir.path(),
            "Hand",
            vec![SyncTrigger::Manual],
            no_conditions(),
        )
        .await;
        settle(&core, auto).await;
        settle(&core, manual).await;
        assert!(
            run_wake(&core, wake(WakeKind::BackgroundProcessing))
                .await
                .ran
                .is_empty()
        );
        let report = run_wake(&core, wake(WakeKind::Automation)).await;
        assert_eq!(report.ran.len(), 1);
        assert_eq!(
            (report.ran[0].sync_id, report.ran[0].trigger),
            (auto, RunTrigger::Automation)
        );
        // Its label: one fires by itself, the other never does.
        assert!(core.sync_standing(auto).await?.runs_in_background);
        let by_hand = core.sync_standing(manual).await?;
        assert!(!by_hand.runs_in_background);
        assert_eq!(by_hand.foreground_reason.as_deref(), Some("no_trigger"));
        assert_eq!(by_hand.state, StandingState::Idle);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_sync_with_a_side_in_a_picked_folder_is_left_for_the_foreground() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let hub = folder(&core, "Hub", &dir.path().join("p-a")).await;
        let picked = core
            .add_location(crate::locations::LocationDraft {
                bookmark: Some(vec![1, 2, 3]),
                ..device_draft("Picked", &dir.path().join("p-b"), true)
            })
            .await?
            .id;
        let draft = SyncDraft {
            triggers: vec![SyncTrigger::Every { minutes: 60 }],
            conditions: Some(no_conditions()),
            ..new_sync_draft("Picked".into(), hub, vec![picked], SyncMode::TwoWay)
        };
        let sync = core.add_sync(draft).await?.sync.sync.id;
        settle(&core, sync).await;
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);

        let standing = core.sync_standing(sync).await?;
        assert!(!standing.runs_in_background);
        assert_eq!(standing.foreground_reason.as_deref(), Some("picked_folder"));
        let background = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert!(background.ran.is_empty());
        assert_eq!(background.waiting[0].reason, "foreground_only");
        // With the app open it runs.
        let open = run_wake(
            &core,
            DueRequest {
                in_background: false,
                ..wake(WakeKind::Timer)
            },
        )
        .await;
        assert_eq!(open.ran[0].result, Some(RunResult::Done), "{open:?}");
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_server_that_does_not_answer_is_left_alone_for_a_while_and_named() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Far",
            vec![SyncTrigger::Every { minutes: 60 }],
            no_conditions(),
        )
        .await;
        settle(&core, sync).await;
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);
        // Its last attempt, a minute ago, found the target not answering.
        past_run(
            &core,
            sync,
            MINUTE,
            DbResult::Waiting,
            Some("unreachable:target"),
        );
        let report = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
        assert!(report.ran.is_empty(), "{report:?}");
        assert_eq!(report.waiting[0].reason, "unreachable:target");
        let retry = report.waiting[0].retry_at_ms.unwrap();
        assert!(retry > now_ms() && retry < now_ms() + 5 * MINUTE);
        assert_eq!(report.next_wake_ms, Some(retry));
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Waiting);
        assert_eq!(standing.waiting_for.as_deref(), Some("unreachable:target"));
        assert_eq!(standing.retry_at_ms, Some(retry));
        // Opening the app does not wait: but this sync is not "on open".
        assert!(core.due_syncs(true).await?.is_empty());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_change_runs_an_on_change_sync_once_it_is_quiet_and_its_own_writes_do_not() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("Live-a"), dir.path().join("Live-b"));
    crate::runtime::block_on(async {
        let (sync, hub, _) = sync_of(
            &core,
            dir.path(),
            "Live",
            vec![SyncTrigger::OnChange { delay_secs: 0 }],
            no_conditions(),
        )
        .await;
        settle(&core, sync).await;
        let runs = core.sync_runs(sync, None, 50).await?.runs.len();
        assert_eq!(core.sync_standing(sync).await?.state, StandingState::Idle);

        // A file saved through Ferry is a change with no call from the
        // app.
        core.write_small(hub, "note.txt".into(), b"hello".to_vec(), false)
            .await?;
        wait_until(|| b.join("note.txt").exists()).await;

        // A file written behind Ferry's back needs the watcher's call.
        write(&a, "other.txt", b"other");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!b.join("other.txt").exists(), "nobody said so yet");
        core.note_changed(hub);
        wait_until(|| b.join("other.txt").exists()).await;

        // The sync's own writes are not a change to itself: it settles.
        wait_until(|| core.running_syncs().is_empty()).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        assert!(core.running_syncs().is_empty());
        let after = core.sync_runs(sync, None, 50).await?.runs;
        assert_eq!(after.len(), runs + 2, "one run for each change");
        assert!(
            after
                .iter()
                .take(2)
                .all(|run| run.trigger == RunTrigger::OnChange)
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// A run that the process died under, `ago` before now.
fn died(core: &Core, sync: i64, ago: i64) {
    let db = core.database();
    let at = now_ms() - ago;
    let run = db
        .start_run(SyncId(sync), DbTrigger::OnChange, at - 1000)
        .unwrap();
    let code = Some(ferry_db::INTERRUPTED);
    db.finish_run(run.id, DbResult::Failed, None, code, at)
        .unwrap();
}

/// SPEC §5.7: the app was closed under a run of a sync that only runs on
/// change. What had changed is not known any more, and the run is owed all
/// the same, after its pause.
#[test]
fn a_run_cut_off_goes_on_by_itself_though_nobody_knows_what_changed() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("Cut-a"), dir.path().join("Cut-b"));
    crate::runtime::block_on(async {
        let on_change = vec![SyncTrigger::OnChange { delay_secs: 0 }];
        let (sync, hub, _) = sync_of(&core, dir.path(), "Cut", on_change, no_conditions()).await;
        settle(&core, sync).await;
        write(&a, "rest.txt", b"rest");
        died(&core, sync, 3 * MINUTE);

        let early = run_wake(&core, wake(WakeKind::Timer)).await;
        assert!(early.ran.is_empty(), "{early:?}");
        let retry = early.waiting[0].retry_at_ms.expect("a time");
        assert_eq!(early.next_wake_ms, Some(retry));
        assert!(retry > now_ms() + MINUTE && retry <= now_ms() + 2 * MINUTE);

        died(&core, sync, 5 * MINUTE);
        let report = run_wake(&core, wake(WakeKind::Timer)).await;
        assert_eq!(report.ran[0].result, Some(RunResult::Done), "{report:?}");
        assert!(b.join("rest.txt").exists());
        assert!(run_wake(&core, wake(WakeKind::Timer)).await.ran.is_empty());

        // A change that arrives in the pause is carried when it is over,
        // with nobody asking.
        died(&core, sync, 5 * MINUTE - 2000);
        write(&a, "later.txt", b"later");
        core.note_changed(hub);
        wait_until(|| b.join("later.txt").exists()).await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

async fn wait_until(done: impl Fn() -> bool) {
    for _ in 0..400 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("it did not happen within ten seconds");
}

#[test]
fn a_notice_nobody_took_survives_a_restart_and_one_taken_is_never_given_again() {
    let (config, dir) = config();
    let tuning = Tuning::default();
    crate::runtime::block_on(async {
        let core = Core::start_with(config.clone(), Services::in_memory(), tuning).await?;
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Keep",
            vec![SyncTrigger::Every { minutes: 60 }],
            no_conditions(),
        )
        .await;
        review_first_run(&core, sync).await;
        let first = run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert!(first.ran[0].needs_approval);
        assert_eq!(core.notices_waiting(), 1);
        core.stop().await;
        drop(core);

        let core = Core::start_with(config.clone(), Services::in_memory(), tuning).await?;
        assert_eq!(core.notices_waiting(), 1, "kept across the restart");
        let taken = core.take_notices(10).await?;
        assert_eq!(taken.len(), 1);
        assert_eq!(
            (taken[0].kind, taken[0].sync_id),
            (NoticeKind::NeedsApproval, Some(sync))
        );
        core.stop().await;
        drop(core);

        let core = Core::start_with(config, Services::in_memory(), tuning).await?;
        assert!(core.take_notices(10).await?.is_empty(), "taken once, ever");
        core.stop().await;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_run_someone_is_watching_raises_no_notice_and_a_finished_one_only_when_asked() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, _, _) = sync_of(
            &core,
            dir.path(),
            "Seen",
            vec![SyncTrigger::Every { minutes: 60 }, SyncTrigger::Manual],
            no_conditions(),
        )
        .await;
        // By hand: its first plan stops to ask, on the screen.
        review_first_run(&core, sync).await;
        let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert!(first.needs_approval);
        assert_eq!(core.notices_waiting(), 0);
        core.approve_run(first.run.id)?.wait().await?;

        // A scheduled run that finishes says nothing by default.
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);
        write(&dir.path().join("Seen-a"), "a.txt", b"a");
        run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        assert_eq!(core.notices_waiting(), 0);

        // Asked to, it does, with how much it moved and no file name.
        core.set_setting_bool("notify.run_finished".into(), true)
            .await?;
        past_run(&core, sync, 2 * HOUR, DbResult::Done, None);
        write(&dir.path().join("Seen-a"), "b.txt", b"b");
        run_wake(&core, wake(WakeKind::BackgroundProcessing)).await;
        let notices = core.take_notices(10).await?;
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(
            (notices[0].kind, notices[0].count),
            (NoticeKind::RunFinished, 1)
        );
        assert!(!format!("{:?}", notices[0]).contains("b.txt"));
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// A sync from a device folder to a share on an SMB server with these
/// addresses, made in the database: nothing is connected to.
async fn sync_to_server(core: &Core, dir: &Path, host: &str, away: Option<&str>) -> (i64, i64) {
    use crate::connections::{ConnectionSettings, SmbSettings, SmbSignIn};
    let settings = ConnectionSettings::Smb {
        smb: SmbSettings {
            host: host.into(),
            away_host: away.map(Into::into),
            port: 1,
            share: "media".into(),
            user: None,
            domain: None,
            sign_in: SmbSignIn::Guest,
        },
    };
    let (kind, json) = crate::backends::settings_json(&settings);
    let db = core.database();
    let mut spec = ferry_db::ConnectionSpec::new(kind, "Server");
    spec.settings = json;
    let connection = db.create_connection(&spec, now_ms()).unwrap();
    let remote = db
        .create_location(
            &ferry_db::LocationSpec::remote("Server", connection.id, ""),
            now_ms(),
        )
        .unwrap();
    let hub = folder(core, "Here", &dir.join("here")).await;
    let draft = SyncDraft {
        triggers: vec![SyncTrigger::Every { minutes: 60 }],
        conditions: Some(no_conditions()),
        ..new_sync_draft("Away".into(), hub, vec![remote.id.0], SyncMode::TwoWay)
    };
    let sync = core.add_sync(draft).await.unwrap().sync.sync.id;
    (sync, remote.id.0)
}

fn tailscale(addresses: &[&str]) -> DeviceEnvironment {
    DeviceEnvironment {
        network: NetworkKind::Wifi,
        on_power: true,
        tailscale_addresses: addresses.iter().map(|a| (*a).to_owned()).collect(),
        ..DeviceEnvironment::default()
    }
}

/// SPEC §8.8: a server reached only over Tailscale, with Tailscale off,
/// is not tried. The sync waits for Tailscale by name, the wait is
/// recorded once, and nothing times out.
#[test]
fn a_server_reached_only_over_tailscale_waits_for_tailscale_and_is_not_tried() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, remote) =
            sync_to_server(&core, dir.path(), "nas.tailnet-name.ts.net", None).await;

        // Tailscale is off. An address that is not Tailscale's does not
        // make it on, whatever interface it was read from.
        core.report_environment(tailscale(&["192.168.1.20", "fe80::1"]));
        let began = std::time::Instant::now();
        let Err(error) = core.shared.store(remote).await else {
            panic!("a server reached only over Tailscale was opened with Tailscale off");
        };
        assert_eq!(error.detail().code, "store.unreachable.tailscale_off");
        assert_eq!(error.kind(), crate::error::ErrorKind::Unreachable);
        assert_eq!(
            crate::codes::words_for(&error.detail().code),
            Some("Tailscale is off.")
        );

        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Waiting);
        assert_eq!(standing.waiting_for.as_deref(), Some("tailscale_off"));

        // The first wake records the wait, with the side.
        let first = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
        assert_eq!(first.ran.len(), 1, "{first:?}");
        assert_eq!(first.ran[0].result, Some(RunResult::Waiting));
        assert_eq!(first.ran[0].detail.as_deref(), Some("tailscale_off:target"));
        let runs = core.sync_runs(sync, None, 20).await?.runs.len();
        // Later wakes do not: the sync is listed with its reason.
        for _ in 0..3 {
            let again = run_wake(&core, wake(WakeKind::BackgroundRefresh)).await;
            assert!(again.ran.is_empty(), "{again:?}");
            assert_eq!(again.waiting[0].reason, "tailscale_off");
        }
        assert_eq!(core.sync_runs(sync, None, 20).await?.runs.len(), runs);
        assert!(core.due_syncs(false).await?.is_empty());
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Waiting);
        assert_eq!(
            standing.waiting_for.as_deref(),
            Some("tailscale_off:target")
        );
        assert_eq!(
            crate::codes::words_for("tailscale_off:target"),
            Some("Tailscale is off.")
        );
        assert_eq!(
            standing.retry_at_ms, None,
            "no timer: it waits for Tailscale"
        );
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "nothing was connected to, so nothing timed out"
        );

        // Tailscale comes up: the sync is due at once, and the server is
        // opened like any other.
        core.report_environment(tailscale(&["100.101.102.103"]));
        assert_eq!(
            core.due_syncs(false).await?,
            [DueSync {
                sync_id: sync,
                trigger: RunTrigger::Scheduled
            }]
        );
        assert!(
            core.shared
                .tailscale_off_for(&core.database().location(ferry_db::LocationId(remote))?)
                .is_none()
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// SPEC §8.8: with a home address as well, the server may still answer,
/// so it is tried; when it does not, the reason shown is Tailscale.
#[test]
fn a_server_with_a_home_address_is_tried_and_its_silence_is_laid_to_tailscale() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let (sync, remote) =
            sync_to_server(&core, dir.path(), "192.168.1.9", Some("100.64.0.9")).await;
        let location = core.database().location(ferry_db::LocationId(remote))?;

        // Nothing reported (the command line): nothing is assumed.
        assert_eq!(core.shared.tailscale_off_for(&location), None);
        core.report_environment(tailscale(&[]));
        assert_eq!(
            core.shared.tailscale_off_for(&location),
            Some(crate::backends::Tailnet::Away)
        );
        // Not held beforehand: the home address is worth a try.
        assert_eq!(core.sync_standing(sync).await?.state, StandingState::Due);

        // Its last attempt found the server not answering.
        past_run(
            &core,
            sync,
            MINUTE,
            DbResult::Waiting,
            Some("unreachable:target"),
        );
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.state, StandingState::Waiting);
        assert_eq!(
            standing.waiting_for.as_deref(),
            Some("tailscale_off:target")
        );
        // It is still tried again on the usual timer: the home address
        // may come back.
        assert!(standing.retry_at_ms.is_some());

        // With Tailscale up it is the server that does not answer.
        core.report_environment(tailscale(&["fd7a:115c:a1e0::7"]));
        let standing = core.sync_standing(sync).await?;
        assert_eq!(standing.waiting_for.as_deref(), Some("unreachable:target"));
        Ok::<_, FerryError>(())
    })
    .unwrap();
}
