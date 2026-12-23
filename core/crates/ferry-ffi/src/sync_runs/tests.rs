//! Syncs through the boundary: device folders, and a vault as a target.

use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;
use crate::ops::{BrowseMode, BrowseRequest, ItemMark};
use crate::syncs::{SyncMode, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};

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

/// Runs a sync to its end, approving once if a guard asks.
async fn run(core: &Core, sync: i64) -> RunOutcome {
    let first = core
        .start_sync(sync, RunTrigger::Manual)
        .unwrap()
        .wait()
        .await
        .unwrap();
    if !first.needs_approval {
        return first;
    }
    core.approve_run(first.run.id)
        .unwrap()
        .wait()
        .await
        .unwrap()
}

#[test]
fn a_two_way_sync_shows_its_first_plan_waits_for_approval_and_then_converges() {
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    write(&a, "docs/one.txt", b"one");
    write(&a, "two.txt", b"two");
    write(&b, "three.txt", b"three");
    crate::runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;

        // The same folder twice is refused before anything is saved.
        let same = core
            .add_sync(new_sync_draft(
                "Bad".into(),
                hub,
                vec![hub],
                SyncMode::TwoWay,
            ))
            .await
            .unwrap_err();
        assert_eq!(same.detail().code, "sync.overlap");

        let made = core
            .add_sync(new_sync_draft(
                "Pair".into(),
                hub,
                vec![target],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        assert!(made.sync.targets[0].first_run);
        let pair = made.sync.targets[0].pair_id;

        // The preview changes nothing and says what would happen and why.
        let preview = core.preview_sync(sync).await?;
        let plan = &preview.pairs()[0];
        assert_eq!(
            (plan.summary.copy_to_target, plan.summary.copy_to_hub),
            (2, 1)
        );
        assert_eq!(plan.guards[0].code, "first_run");
        let page = preview.items(pair, 0, 2, true);
        assert_eq!(
            (page.items.len(), page.total, page.next_offset),
            (2, plan.changes, Some(2))
        );
        assert!(!page.items[0].reason.is_empty());
        assert!(!b.join("two.txt").exists());

        // The first run stops and asks; approved, it does the plan.
        let stopped = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
        assert!(stopped.needs_approval);
        assert!(!b.join("two.txt").exists(), "a stopped run changed nothing");
        assert_eq!(
            core.pending_approval(sync).await?.unwrap().id,
            stopped.run.id
        );
        let done = core.approve_run(stopped.run.id)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert_eq!(std::fs::read(b.join("docs/one.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(a.join("three.txt")).unwrap(), b"three");
        assert!(core.pending_approval(sync).await?.is_none());
        let again = core.approve_run(stopped.run.id).unwrap_err();
        assert_eq!(again.detail().code, "sync.not_stopped");

        // Nothing to do the second time; a change flows on the third.
        let idle = run(&core, sync).await;
        assert_eq!(idle.pairs[0].summary.changes, 0);
        write(&b, "docs/one.txt", b"one, edited on b at a later time");
        std::fs::remove_file(a.join("two.txt")).unwrap();
        let third = run(&core, sync).await;
        assert_eq!(third.run.result, Some(RunResult::Done), "{third:?}");
        assert!(!b.join("two.txt").exists());
        assert!(
            std::fs::read(a.join("docs/one.txt"))
                .unwrap()
                .ends_with(b"later time")
        );

        // History, the run's items, and trash that can be put back.
        let history = core.sync_runs(sync, None, 10).await?;
        assert_eq!(history.runs.len(), 4);
        let items = core
            .sync_run_items(third.run.id, Some(SyncItemState::Done), None, None, 50)
            .await?;
        assert!(
            items
                .items
                .iter()
                .any(|item| item.action == SyncAction::Trash)
        );
        let trash = core.sync_trash(pair, None, 50).await?;
        let two = trash
            .entries
            .iter()
            .find(|entry| entry.original_path == "two.txt")
            .expect("the deleted file is in trash");
        assert_eq!(two.side, SyncSide::Target);
        core.restore_trash(pair, two.id).await?;
        assert_eq!(std::fs::read(b.join("two.txt")).unwrap(), b"two");
        assert!(core.sync_trash_summary(sync).await?.entries >= 1);
        core.empty_sync_trash(sync).await?;
        assert_eq!(core.sync_trash_summary(sync).await?.entries, 0);

        let overview = core.sync(sync).await?;
        assert!(!overview.targets[0].first_run && !overview.running);
        core.remove_sync(sync, false).await?;
        assert!(core.syncs().await?.is_empty());
        assert!(
            a.join("three.txt").exists(),
            "deleting a sync deletes no file"
        );
        core.stop().await;
        Ok(())
    })
    .unwrap();
    let events = recorder.events();
    for wanted in [
        "SyncsChanged",
        "SyncRunStarted",
        "SyncPairPlanned",
        "SyncItemFinished",
        "SyncRunFinished",
    ] {
        assert!(
            events
                .iter()
                .any(|event| format!("{event:?}").starts_with(wanted)),
            "no {wanted} event"
        );
    }
}

#[test]
fn a_sync_into_a_vault_writes_what_the_vault_reads_back_and_waits_when_it_is_locked() {
    let (core, dir) = started();
    let plain = dir.path().join("plain");
    write(
        &plain,
        "letters/a.txt",
        b"a letter, in the clear at the hub",
    );
    write(&plain, "big.bin", &vec![7_u8; 100_000]);
    crate::runtime::block_on(async {
        let hub = folder(&core, "Plain", &plain).await;
        let storage = folder(&core, "Enc", &dir.path().join("enc")).await;
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: storage,
                    name: "V".into(),
                    password: "pw".into(),
                    cipher: VaultCipher::AesGcm,
                    keep_password: false,
                    unattended: false,
                    lock_after_secs: None,
                },
                16,
            )
            .await?;
        let inside = vault.vault.location_id.unwrap();
        let made = core
            .add_sync(new_sync_draft(
                "ToVault".into(),
                hub,
                vec![inside],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;

        let done = run(&core, sync).await;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert_eq!(done.pairs[0].failed, 0);
        // Decrypted through the vault, it is what the hub holds.
        assert_eq!(
            core.read_range(inside, "letters/a.txt".into(), 0, 100)
                .await?,
            b"a letter, in the clear at the hub"
        );
        assert_eq!(
            core.stat(inside, "big.bin".into()).await?.size,
            Some(100_000)
        );
        // And nothing of it is in the clear where the vault is stored.
        let mut stack = vec![dir.path().join("enc")];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    assert!(!path.to_string_lossy().contains("letters"));
                    let bytes = std::fs::read(&path).unwrap();
                    assert!(!bytes.windows(8).any(|w| w == b"a letter"));
                }
            }
        }

        // A second run finds the two sides the same: what the engine
        // wrote through the vault reads back as it wrote it.
        let idle = run(&core, sync).await;
        assert_eq!(idle.run.result, Some(RunResult::Done));
        assert_eq!(idle.pairs[0].summary.changes, 0, "{idle:?}");

        // Back: a file made inside the vault, and an edit there.
        core.write_small(
            inside,
            "letters/b.txt".into(),
            b"written in the vault".to_vec(),
            false,
        )
        .await?;
        core.write_small(
            inside,
            "letters/a.txt".into(),
            b"edited inside the vault, and longer than before".to_vec(),
            true,
        )
        .await?;
        let back = run(&core, sync).await;
        assert_eq!(back.run.result, Some(RunResult::Done), "{back:?}");
        assert_eq!(
            std::fs::read(plain.join("letters/b.txt")).unwrap(),
            b"written in the vault"
        );
        assert!(
            std::fs::read(plain.join("letters/a.txt"))
                .unwrap()
                .starts_with(b"edited inside")
        );

        // Locked, the sync waits. It has not failed.
        core.lock_vault(vault.vault.id)?;
        write(&plain, "later.txt", b"later");
        let waiting = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(waiting.run.result, Some(RunResult::Waiting), "{waiting:?}");
        assert_eq!(waiting.pairs[0].detail.as_deref(), Some("locked:target"));
        let preview = core.preview_sync(sync).await?;
        assert!(
            preview.pairs()[0]
                .waiting
                .as_deref()
                .is_some_and(|code| code.starts_with("locked")),
            "{:?}",
            preview.pairs()[0].waiting
        );
        // Unlocked again, it carries on.
        core.unlock_vault(vault.vault.id, Some("pw".into()), false)
            .await?;
        let after = run(&core, sync).await;
        assert_eq!(after.run.result, Some(RunResult::Done), "{after:?}");
        assert_eq!(
            core.read_range(inside, "later.txt".into(), 0, 10).await?,
            b"later"
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_mirror_that_would_delete_too_much_stops_and_an_excluded_folder_shows_as_a_placeholder() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    for n in 0..12 {
        write(&a, &format!("keep/{n}.txt"), b"x");
    }
    write(&a, "films/long.mkv", &[1_u8; 5000]);
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        let made = core
            .add_sync(new_sync_draft(
                "M".into(),
                hub,
                vec![target],
                SyncMode::Mirror,
            ))
            .await?;
        let (sync, pair) = (made.sync.sync.id, made.sync.targets[0].pair_id);
        assert_eq!(run(&core, sync).await.run.result, Some(RunResult::Done));

        // Most of the hub goes: the run stops before deleting anything.
        std::fs::remove_dir_all(a.join("keep")).unwrap();
        let stopped = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(stopped.run.result, Some(RunResult::StoppedByGuard));
        let guard = &stopped.pairs[0].guards[0];
        assert_eq!(
            (guard.code.as_str(), guard.removes),
            ("too_many_deletes", Some(12))
        );
        assert!(b.join("keep/3.txt").exists());
        let done = core.approve_run(stopped.run.id)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert!(!b.join("keep/3.txt").exists());

        // Leave the films out and remove the target's copy.
        let out = core.exclude(sync, None, "films".into(), true, true).await?;
        assert_eq!((out.exclusions.len(), out.removed), (1, 1));
        assert!(!b.join("films/long.mkv").exists());
        assert!(
            a.join("films/long.mkv").exists(),
            "the hub is never touched"
        );
        assert_eq!(core.exclusions(sync).await?[0].path, "films");
        let merged = core.merged_listing(pair, String::new()).await?;
        assert!(merged.hub_reached);
        let films = merged.rows.iter().find(|row| row.name == "films").unwrap();
        assert_eq!(films.presence, SyncPresence::Excluded);
        // Browse shows it in its place, pointing at the hub.
        let page = core
            .browse(BrowseRequest {
                location_id: target,
                path: String::new(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 50,
            })
            .await?;
        let shown = page.items.iter().find(|item| item.name == "films").unwrap();
        assert_eq!(shown.mark, Some(ItemMark::NotOnThisDevice));
        assert_eq!(shown.source.as_ref().unwrap().location_id, hub);
        // A run leaves it out; taken back in, the next run brings it.
        assert_eq!(run(&core, sync).await.pairs[0].summary.changes, 0);
        core.include(out.exclusions[0].id).await?;
        run(&core, sync).await;
        assert!(b.join("films/long.mkv").exists());
        Ok(())
    })
    .unwrap();
}

#[test]
fn syncs_that_run_on_open_are_due_when_the_app_opens_and_a_disabled_one_never_is() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &dir.path().join("a")).await;
        let target = folder(&core, "B", &dir.path().join("b")).await;
        let other = folder(&core, "C", &dir.path().join("c")).await;
        let on_open = core
            .add_sync(new_sync_draft(
                "Open".into(),
                hub,
                vec![target],
                SyncMode::AddOnly,
            ))
            .await?
            .sync
            .sync
            .id;
        let mut manual = new_sync_draft("Manual".into(), hub, vec![other], SyncMode::AddOnly);
        manual.triggers = vec![crate::syncs::SyncTrigger::Manual];
        let manual = core.add_sync(manual).await?.sync.sync.id;

        core.set_utc_offset_minutes(60);
        let due = core.due_syncs(true).await?;
        assert_eq!(due.len(), 1);
        assert_eq!(
            (due[0].sync_id, due[0].trigger),
            (on_open, RunTrigger::OnOpen)
        );
        assert!(core.due_syncs(false).await?.is_empty());
        let runs = core.run_due(true)?;
        assert_eq!(runs.len(), 1);
        // A first run by itself stops for approval like any other.
        assert!(runs[0].wait().await?.needs_approval);

        core.set_sync_enabled(on_open, false).await?;
        assert!(core.due_syncs(true).await?.is_empty());
        let refused = core.start_sync(on_open, RunTrigger::Manual).unwrap_err();
        assert_eq!(refused.detail().code, "sync.sync_disabled");

        // Editing: a schedule under fifteen minutes is refused.
        let mut draft = core.sync(manual).await?.sync.settings;
        draft.triggers = vec![crate::syncs::SyncTrigger::Every { minutes: 5 }];
        let too_often = core.update_sync(manual, draft.clone()).await.unwrap_err();
        assert_eq!(too_often.detail().code, "sync.schedule.too-often");
        draft.triggers = vec![crate::syncs::SyncTrigger::Daily {
            hour: 3,
            minute: 30,
        }];
        draft.name = "Nightly".into();
        let edited = core.update_sync(manual, draft).await?;
        assert_eq!(edited.sync.settings.name, "Nightly");
        Ok(())
    })
    .unwrap();
}
