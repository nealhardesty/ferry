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
        // Two folders with no file in common, about to be merged: that
        // is why this first run will ask (SPEC §6.10).
        assert_eq!(plan.guards.len(), 1, "{:?}", plan.guards);
        let guard = &plan.guards[0];
        assert_eq!(guard.code, "unrelated_folders");
        assert_eq!((guard.to_hub, guard.to_target), (Some(1), Some(2)));
        assert!(guard.message.contains("no file in common"));
        assert_eq!(
            crate::error_words(guard.code.clone()).as_deref(),
            crate::codes::words_for("unrelated_folders")
        );
        assert!(!made.sync.sync.needs_preview, "a new sync is not flagged");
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
        assert_eq!(stopped.run.detail.as_deref(), Some("unrelated_folders"));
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

/// Every `.c9r` file below a vault's `d/` folder: its encrypted files.
fn encrypted_files(storage: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![storage.join("d")];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                stack.push(path);
            } else if name.ends_with(".c9r") && name != "dirid.c9r" {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// SPEC §10.4. A vault holds two files that are synced to a plain folder.
/// One of them stops being readable: its encrypted name no longer
/// decrypts, as after a sync service's conflict copy. Unlocked to skip
/// what it cannot read, the vault lists one file, and a sync that ran
/// through that listing would take the other for deleted and remove the
/// good copy. So it does not run: it waits, says why, and has changed
/// nothing; and it runs by itself once the vault is unlocked the ordinary
/// way, with nothing locked in between.
#[test]
fn no_sync_runs_through_a_vault_unlocked_to_skip_unreadable_entries() {
    let (core, dir) = started();
    let plain = dir.path().join("plain");
    // Long enough to be told from every other file by its size alone.
    write(&plain, "a.txt", &[b'a'; 1000]);
    write(&plain, "b.txt", b"the second letter");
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
        let (id, inside) = (vault.vault.id, vault.vault.location_id.unwrap());
        assert!(!vault.skipping_unreadable);
        for mode in [SyncMode::TwoWay, SyncMode::Mirror] {
            // The vault is the hub of the mirror: the direction in which
            // a file missing from it is a file to remove from the copy.
            let draft = match mode {
                SyncMode::Mirror => {
                    new_sync_draft("FromVault".into(), inside, vec![hub], SyncMode::Mirror)
                }
                _ => new_sync_draft("ToVault".into(), hub, vec![inside], SyncMode::TwoWay),
            };
            let sync = core.add_sync(draft).await?.sync.sync.id;
            let done = run(&core, sync).await;
            assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
            let side = if mode == SyncMode::Mirror {
                "hub"
            } else {
                "target"
            };
            let detail = format!("locked.skipping_unreadable:{side}");

            // One encrypted name is damaged: a character of it changed.
            // (An encrypted file is its content, a header of 68 bytes and
            // 28 more for the one chunk: SPEC §10.1.)
            let files = encrypted_files(&dir.path().join("enc"));
            let victim = files
                .iter()
                .find(|path| path.metadata().unwrap().len() == 1000 + 68 + 28)
                .expect("the encrypted a.txt");
            let name = victim.file_name().unwrap().to_string_lossy().into_owned();
            let flipped = format!(
                "{}{}",
                if name.starts_with('A') { "B" } else { "A" },
                &name[1..]
            );
            let damaged = victim.with_file_name(flipped);
            std::fs::rename(victim, &damaged).unwrap();

            // Unlocked to skip it, the vault shows one file of the two.
            let status = core.unlock_vault(id, Some("pw".into()), true).await?;
            assert!(status.unlocked && status.skipping_unreadable);
            let listed = core
                .list(inside, String::new(), crate::files::ListRequest::default())
                .await?;
            let names: Vec<&str> = listed.entries.iter().map(|e| e.name.as_str()).collect();
            assert!(
                names.contains(&"b.txt") && !names.contains(&"a.txt"),
                "{names:?}"
            );

            // Neither a preview nor a run goes through it.
            let preview = core.preview_sync(sync).await?;
            assert_eq!(preview.pairs()[0].waiting.as_deref(), Some(detail.as_str()));
            let waiting = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
            assert_eq!(waiting.run.result, Some(RunResult::Waiting), "{waiting:?}");
            assert_eq!(waiting.run.detail.as_deref(), Some(detail.as_str()));
            assert_eq!(waiting.pairs[0].detail.as_deref(), Some(detail.as_str()));
            assert!(!waiting.needs_approval);
            assert!(
                crate::error_words(detail.clone()).is_some_and(|words| words.contains("vault")),
                "the reason has words"
            );
            // Both copies are where they were: nothing was taken for
            // deleted, and nothing was written into the vault.
            assert_eq!(std::fs::read(plain.join("a.txt")).unwrap(), [b'a'; 1000]);
            assert!(plain.join("b.txt").exists());
            assert!(!plain.join(".sync-trash").exists(), "nothing went to trash");
            let mut expected: Vec<_> = files
                .iter()
                .map(|path| if path == victim { &damaged } else { path })
                .cloned()
                .collect();
            expected.sort();
            assert_eq!(encrypted_files(&dir.path().join("enc")), expected);

            // A wrong password does not end the skipping, or lock anything.
            let wrong = core
                .unlock_vault(id, Some("not it".into()), false)
                .await
                .unwrap_err();
            assert_eq!(wrong.detail().code, "vault.password.wrong");
            let status = core.vault(id).await?;
            assert!(status.unlocked && status.skipping_unreadable);

            // Unlocked the ordinary way, nothing locked in between, the
            // skipping ends. The entry is still unreadable, so the run
            // says the truth, that the vault is damaged, and still
            // removes nothing.
            let status = core.unlock_vault(id, Some("pw".into()), false).await?;
            assert!(status.unlocked && !status.skipping_unreadable);
            let failed = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
            assert_eq!(failed.run.result, Some(RunResult::Failed), "{failed:?}");
            assert!(
                failed.pairs[0]
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.starts_with("corrupt")),
                "{failed:?}"
            );
            assert!(plain.join("a.txt").exists() && plain.join("b.txt").exists());

            // With the name put right, the same sync runs by itself and
            // finds nothing to do.
            std::fs::rename(&damaged, victim).unwrap();
            let after = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
            assert_eq!(after.run.result, Some(RunResult::Done), "{after:?}");
            assert_eq!(after.pairs[0].summary.changes, 0, "{after:?}");
            assert!(plain.join("a.txt").exists() && plain.join("b.txt").exists());
            core.remove_sync(sync, false).await?;
        }
        Ok(())
    })
    .unwrap();
}

/// SPEC §10.4, the rest of it. What a person can ask of a sync between
/// runs deletes on the strength of a listing as a run does: settling a
/// conflict, emptying the trash, leaving a folder out and removing its
/// copies. Through a vault unlocked to skip what it cannot read each is
/// refused with one code, nothing is changed, and the records say so
/// beforehand so that an app can disable the controls.
#[test]
fn what_deletes_between_runs_is_refused_through_a_vault_unlocked_to_skip() {
    let (core, dir) = started();
    let plain = dir.path().join("plain");
    write(&plain, "doc.txt", b"original");
    write(&plain, "gone.txt", b"to be trashed");
    write(&plain, "big/one.bin", b"one");
    crate::runtime::block_on(async {
        let hub = folder(&core, "Plain", &plain).await;
        let other = folder(&core, "Other", &dir.path().join("other")).await;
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
        let (id, inside) = (vault.vault.id, vault.vault.location_id.unwrap());
        let made = core
            .add_sync(new_sync_draft(
                "ToVault".into(),
                hub,
                vec![inside],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        let pair = made.sync.targets[0].pair_id;
        // A sync that has nothing to do with the vault, to stay untouched.
        let apart = core
            .add_sync(new_sync_draft(
                "Apart".into(),
                other,
                vec![folder(&core, "Third", &dir.path().join("third")).await],
                SyncMode::TwoWay,
            ))
            .await?
            .sync
            .sync
            .id;
        let done = run(&core, sync).await;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        // Something in the trash, and a conflict in the inbox.
        std::fs::remove_file(plain.join("gone.txt")).unwrap();
        write(&plain, "doc.txt", b"");
        let outcome = run(&core, sync).await;
        assert_eq!(outcome.pairs[0].open_conflicts, 1, "{outcome:?}");
        assert_eq!(core.sync_trash_summary(sync).await?.entries, 1);
        let conflict = core.conflicts(Some(sync), true, None, 10).await?.conflicts[0].clone();
        assert!(!conflict.skipping_unreadable);
        assert!(!core.sync(sync).await?.skipping_unreadable);
        assert!(!core.location_skips_unreadable(inside).await?);

        // Unlocked to skip what it cannot read. Nothing in it is
        // unreadable: it is the way it is open that matters.
        let status = core.unlock_vault(id, Some("pw".into()), true).await?;
        assert!(status.skipping_unreadable);
        // Said beforehand, wherever an app would look.
        assert!(core.location_skips_unreadable(inside).await?);
        assert!(!core.location_skips_unreadable(hub).await?);
        assert!(!core.location_skips_unreadable(storage).await?);
        assert!(core.sync(sync).await?.skipping_unreadable);
        let listed = core.syncs().await?;
        for overview in &listed {
            assert_eq!(overview.skipping_unreadable, overview.sync.id == sync);
        }
        assert!(core.conflict(conflict.id).await?.skipping_unreadable);
        assert!(core.conflicts(None, true, None, 10).await?.conflicts[0].skipping_unreadable);

        let before = encrypted_files(&dir.path().join("enc"));
        let refused = |error: FerryError| {
            let detail = error.detail();
            assert_eq!(error.kind(), ErrorKind::Locked, "{detail:?}");
            assert_eq!(detail.code, "sync.locked.skipping_unreadable");
            assert!(
                crate::error_words(detail.code.clone())
                    .is_some_and(|words| words.contains("vault")),
                "the refusal has words"
            );
        };
        for choice in [
            ConflictChoice::KeepHub,
            ConflictChoice::KeepTarget,
            ConflictChoice::KeepBoth,
        ] {
            refused(
                core.resolve_conflict(conflict.id, choice)
                    .await
                    .unwrap_err(),
            );
        }
        refused(core.empty_sync_trash(sync).await.unwrap_err());
        refused(core.remove_sync(sync, true).await.unwrap_err());
        for target in [Some(pair), None] {
            refused(
                core.exclude(sync, target, "big".into(), true, true)
                    .await
                    .unwrap_err(),
            );
        }
        // Nothing moved: not a file, not a row.
        assert_eq!(encrypted_files(&dir.path().join("enc")), before);
        assert_eq!(std::fs::read(plain.join("doc.txt")).unwrap(), b"");
        assert!(plain.join("big/one.bin").exists());
        assert!(core.conflict(conflict.id).await?.open);
        assert_eq!(core.sync_trash_summary(sync).await?.entries, 1);
        assert!(core.exclusions(sync).await?.is_empty());
        assert!(core.sync(sync).await.is_ok());
        // A sync with no side in the vault is not held up by it.
        assert_eq!(core.empty_sync_trash(apart).await?, 0);

        // Locked, nothing is "skipping": it is simply locked.
        core.lock_vault(id)?;
        assert!(!core.location_skips_unreadable(inside).await?);
        assert!(!core.sync(sync).await?.skipping_unreadable);
        assert_eq!(
            core.empty_sync_trash(sync).await.unwrap_err().kind(),
            ErrorKind::Locked
        );

        // Unlocked the ordinary way, each of them goes ahead.
        core.unlock_vault(id, Some("pw".into()), false).await?;
        assert!(!core.sync(sync).await?.skipping_unreadable);
        assert!(!core.conflict(conflict.id).await?.skipping_unreadable);
        assert!(
            core.resolve_conflict(conflict.id, ConflictChoice::KeepTarget)
                .await?
        );
        assert_eq!(std::fs::read(plain.join("doc.txt")).unwrap(), b"original");
        assert!(core.empty_sync_trash(sync).await? >= 1);
        let outcome = core
            .exclude(sync, Some(pair), "big".into(), true, true)
            .await?;
        assert_eq!(outcome.removed, 1, "{outcome:?}");
        core.remove_sync(sync, true).await?;
        Ok::<(), FerryError>(())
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
        // (phase2-gaps §5 asked for this by a core test.) The row names
        // where the folder is kept, and that is where it is opened:
        // nothing of it is on the target, so there is nothing below the
        // row to list there.
        let source = shown.source.clone().unwrap();
        assert_eq!(source.path, "films");
        assert!(!b.join("films").exists(), "nothing of it is on the target");
        for mode in [BrowseMode::Refresh, BrowseMode::CacheThenRefresh] {
            let page = core
                .browse(BrowseRequest {
                    location_id: target,
                    path: String::new(),
                    sort: None,
                    show_hidden: None,
                    mode,
                    offset: 0,
                    limit: 50,
                })
                .await?;
            let row = page.items.iter().find(|item| item.name == "films").unwrap();
            assert_eq!(row.source, Some(source.clone()), "{mode:?}");
            assert_eq!(row.kind, crate::ops::ItemKind::Folder);
        }
        let below = core
            .browse(BrowseRequest {
                location_id: target,
                path: "films".into(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 50,
            })
            .await;
        assert_eq!(below.unwrap_err().kind(), ErrorKind::NotFound);
        let kept = core
            .browse(BrowseRequest {
                location_id: source.location_id,
                path: source.path.clone(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 50,
            })
            .await?;
        assert_eq!(kept.items[0].name, "long.mkv");
        assert_eq!(kept.items[0].source, None, "at the source it is a file");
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
        // A first run nobody is watching follows the same rule as one
        // started by hand (SPEC §6.10): this one has nothing to ask.
        let opened = runs[0].wait().await?;
        assert!(!opened.needs_approval, "{opened:?}");
        assert_eq!(opened.run.result, Some(RunResult::Done));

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

#[test]
fn a_run_names_its_sync_and_its_run_and_every_running_run_can_be_found_and_cancelled() {
    let (core, dir) = started();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    for n in 0..400 {
        write(&a, &format!("many/{n:03}.txt"), &[7_u8; 2000]);
    }
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        // Set to review its first run, so that there is a stopped run
        // to approve and then cancel.
        let mut draft = new_sync_draft("Pair".into(), hub, vec![target], SyncMode::TwoWay);
        draft.review_first_run = true;
        let sync = core.add_sync(draft).await?.sync.sync.id;
        assert!(core.running_syncs().is_empty());

        // The handle says what it is a run of, before and after.
        let handle = core.start_sync(sync, RunTrigger::Automation)?;
        assert_eq!(handle.sync_id(), sync);
        assert_eq!(handle.trigger(), RunTrigger::Automation);
        let listed = core.running_syncs();
        assert!(
            listed.iter().any(|run| run.id() == handle.id()) || handle.is_finished(),
            "a run that has not ended is in the list"
        );
        let stopped = handle.wait().await?;
        assert_eq!(handle.run_id(), Some(stopped.run.id));
        assert!(
            core.running_syncs().is_empty(),
            "an ended run is not listed"
        );
        assert!(!core.sync(sync).await?.running);

        // A run somebody else started is found in the list and cancelled
        // through the handle found there.
        let started = core.approve_run(stopped.run.id)?;
        let found = core
            .running_syncs()
            .into_iter()
            .find(|run| run.sync_id() == sync)
            .expect("the run is listed while it runs");
        assert_eq!(found.id(), started.id());
        assert!(core.sync(sync).await?.running);
        // `run_due` leaves a sync alone while a run of it is under way.
        found.cancel();
        assert!(started.is_cancelled(), "it is the same run");
        let ended = started.wait().await;
        match ended {
            Err(error) => assert_eq!(error.kind(), ErrorKind::Cancelled),
            Ok(outcome) => assert!(outcome.run.result.is_some(), "{outcome:?}"),
        }
        assert!(found.is_finished());
        assert!(core.running_syncs().is_empty());
        let copied = std::fs::read_dir(b.join("many")).map_or(0, Iterator::count);
        assert!(copied <= 400);
        // The run it was is in the history under the ID the handle gave.
        if let Some(run_id) = found.run_id() {
            let history = core.sync_runs(sync, None, 10).await?;
            assert!(history.runs.iter().any(|run| run.id == run_id));
        }

        // A sync that is switched off gives no handle at all.
        core.set_sync_enabled(sync, false).await?;
        assert!(core.start_sync(sync, RunTrigger::Manual).is_err());
        assert!(core.running_syncs().is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_stopped_run_says_which_guards_stopped_it_with_their_numbers_and_each_target_is_remembered() {
    let (core, dir) = started();
    let (a, b, c) = (
        dir.path().join("a"),
        dir.path().join("b"),
        dir.path().join("c"),
    );
    for n in 0..12 {
        write(&a, &format!("keep/{n}.txt"), b"x");
    }
    write(&a, "stay.txt", b"s");
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let one = folder(&core, "B", &b).await;
        let two = folder(&core, "C", &c).await;
        let mut draft = new_sync_draft("M".into(), hub, vec![one, two], SyncMode::Mirror);
        draft.review_first_run = true;
        let made = core.add_sync(draft).await?;
        assert!(made.sync.sync.settings.review_first_run);
        let sync = made.sync.sync.id;
        let pairs: Vec<i64> = made.sync.targets.iter().map(|t| t.pair_id).collect();
        assert!(core.pending_approval_detail(sync).await?.is_none());

        // The first run of a sync set to review it: stopped on both
        // targets, as a first run.
        let first = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        let waiting = core.pending_approval_detail(sync).await?.unwrap();
        assert_eq!(waiting.run.id, first.run.id);
        assert_eq!(waiting.run.result, Some(RunResult::StoppedByGuard));
        assert_eq!(waiting.pairs.len(), 2);
        assert_eq!(
            waiting.pairs.iter().map(|p| p.pair_id).collect::<Vec<_>>(),
            pairs
        );
        for pair in &waiting.pairs {
            assert!(pair.guards.iter().any(|guard| guard.code == "first_run"));
            assert_eq!(pair.summary.copy_to_target, 13);
        }
        assert!(waiting.guards.iter().all(|g| !g.guard.message.is_empty()));
        assert_eq!(
            waiting
                .guards
                .iter()
                .filter(|g| g.guard.code == "first_run")
                .map(|g| (g.pair_id, g.location_id))
                .collect::<Vec<_>>(),
            [(pairs[0], Some(one)), (pairs[1], Some(two))]
        );
        // The history has the same, for that run.
        assert_eq!(core.sync_run_pairs(first.run.id).await?, first.pairs);
        let done = core.approve_run(first.run.id)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert!(core.pending_approval_detail(sync).await?.is_none());

        // Most of the hub goes: the guard, with what it counted.
        std::fs::remove_dir_all(a.join("keep")).unwrap();
        let stopped = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert!(stopped.needs_approval);
        let waiting = core.pending_approval_detail(sync).await?.unwrap();
        assert_eq!(waiting.run.id, stopped.run.id);
        assert_eq!(waiting.guards.len(), 2, "{:?}", waiting.guards);
        for found in &waiting.guards {
            let guard = &found.guard;
            assert_eq!(guard.code, "too_many_deletes");
            assert_eq!(guard.side, Some(SyncSide::Target));
            assert_eq!(
                (guard.removes, guard.files, guard.percent),
                (Some(12), Some(13), Some(25))
            );
        }
        // The plain call still answers as it did.
        assert_eq!(
            core.pending_approval(sync).await?.unwrap().id,
            stopped.run.id
        );

        // Every run keeps each target's ending, the old ones too.
        let kept = core.sync_run_pairs(done.run.id).await?;
        assert_eq!(kept, done.pairs);
        assert_eq!(
            kept.iter().map(|p| (p.result, p.done)).collect::<Vec<_>>(),
            [(RunResult::Done, 14), (RunResult::Done, 14)]
        );
        let kept = core.sync_run_pairs(stopped.run.id).await?;
        assert_eq!(kept[0].guards, stopped.pairs[0].guards);
        assert_eq!(kept[1].result, RunResult::StoppedByGuard);
        // A run nobody made has nothing, and says so with an empty list.
        assert!(core.sync_run_pairs(9_999).await?.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_next_run_is_known_for_a_schedule_and_for_nothing_else() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &dir.path().join("a")).await;
        let target = folder(&core, "B", &dir.path().join("b")).await;
        let made = core
            .add_sync(new_sync_draft(
                "S".into(),
                hub,
                vec![target],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        // By hand and on open: nobody knows when.
        assert_eq!(made.sync.next_run_ms, None);
        assert_eq!(core.next_sync_run(sync).await?, None);

        let mut draft = core.sync(sync).await?.sync.settings;
        draft.triggers = vec![
            crate::syncs::SyncTrigger::Manual,
            crate::syncs::SyncTrigger::Every { minutes: 30 },
        ];
        let before = crate::convert::now_ms();
        let edited = core.update_sync(sync, draft.clone()).await?;
        // Never run: owed now.
        let owed = edited.next_run_ms.expect("a schedule has a next run");
        assert!(
            (before..=crate::convert::now_ms()).contains(&owed),
            "{owed}"
        );

        let ran = run(&core, sync).await;
        let last = core.sync(sync).await?.last_run.unwrap().started_ms;
        assert!(last >= ran.run.started_ms);
        let next = core.next_sync_run(sync).await?;
        assert_eq!(next, Some(last + 30 * 60_000));
        assert_eq!(core.sync(sync).await?.next_run_ms, next);
        let listed = core.syncs().await?;
        assert_eq!(listed[0].next_run_ms, next);

        // A time of day is in local time, as the app last said. It is half a
        // day away: a journey east over the time itself would leave a run
        // owed at once (SPEC §5.7).
        let hour = u8::try_from((last / 3_600_000 + 12) % 24).unwrap();
        draft.triggers = vec![crate::syncs::SyncTrigger::Daily { hour, minute: 30 }];
        core.update_sync(sync, draft).await?;
        core.set_utc_offset_minutes(0);
        let utc = core.next_sync_run(sync).await?.unwrap();
        core.set_utc_offset_minutes(120);
        let east = core.next_sync_run(sync).await?.unwrap();
        assert!(utc > last && east > last);
        assert_eq!((utc - east).rem_euclid(86_400_000), 2 * 3_600_000);
        assert_eq!(
            utc.rem_euclid(86_400_000),
            (i64::from(hour) * 60 + 30) * 60_000
        );

        // Switched off, nothing fires; and there is no such sync.
        core.set_sync_enabled(sync, false).await?;
        assert_eq!(core.next_sync_run(sync).await?, None);
        assert_eq!(core.sync(sync).await?.next_run_ms, None);
        let missing = core.next_sync_run(9_999).await.unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_items_failure_carries_words_beside_its_code() {
    let item = |code: Option<&str>| ferry_db::RunItem {
        id: ferry_db::RunItemId(1),
        run_id: RunId(1),
        pair_id: PairId(1),
        seq: 0,
        path: "a.txt".into(),
        from_path: None,
        action: ferry_db::ItemAction::Copy,
        side: Some(ferry_db::Side::Target),
        state: ferry_db::ItemState::Failed,
        bytes: 1,
        bytes_done: 0,
        attempts: 3,
        error_code: code.map(str::to_owned),
        detail: None,
        temp_name: None,
        started_at: None,
        finished_at: None,
    };
    let refused = RunItemRecord::from(item(Some("permission")));
    assert_eq!(refused.error_code.as_deref(), Some("permission"));
    assert_eq!(
        refused.error_message.as_deref(),
        Some("Access was refused.")
    );
    let trash = RunItemRecord::from(item(Some("trash_failed")));
    assert!(trash.error_message.unwrap().contains("trash"));
    // No code, no words; a code from a newer build, no words either, and
    // the code is still there to show.
    assert_eq!(RunItemRecord::from(item(None)).error_message, None);
    let unknown = RunItemRecord::from(item(Some("flux_capacitor")));
    assert_eq!(unknown.error_message, None);
    assert_eq!(unknown.error_code.as_deref(), Some("flux_capacitor"));
}

/// SPEC §6.10, D-19: making a sync and starting it is the whole of
/// setting it up, unless the first run is risky.
#[test]
fn a_new_sync_runs_at_once_unless_its_first_run_is_risky_or_it_is_set_to_review_it() {
    let (core, dir) = started();
    let (a, b, c, d) = (
        dir.path().join("a"),
        dir.path().join("b"),
        dir.path().join("c"),
        dir.path().join("d"),
    );
    write(&a, "docs/one.txt", b"one");
    write(&a, "same.txt", b"same");
    write(&b, "same.txt", b"same");
    write(&c, "same.txt", b"not the same at all");
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let safe = folder(&core, "B", &b).await;
        let differs = folder(&core, "C", &c).await;
        let empty = folder(&core, "D", &d).await;

        // Plainly safe: it copies what the target lacks and notes what
        // already matches. Nobody is asked, and nothing waits.
        let draft = new_sync_draft("Safe".into(), hub, vec![safe], SyncMode::TwoWay);
        assert!(!draft.review_first_run, "off unless asked for");
        let made = core.add_sync(draft).await?;
        let sync = made.sync.sync.id;
        assert!(made.sync.targets[0].first_run && !made.sync.sync.needs_preview);
        assert!(core.preview_sync(sync).await?.pairs()[0].guards.is_empty());
        let done = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert!(!done.needs_approval && done.pairs[0].guards.is_empty());
        assert_eq!(std::fs::read(b.join("docs/one.txt")).unwrap(), b"one");
        assert!(core.pending_approval(sync).await?.is_none());
        assert!(!core.sync(sync).await?.targets[0].first_run);

        // A file that differs: the run stops, says why with the number,
        // and has changed nothing. The reason survives as a record.
        let made = core
            .add_sync(new_sync_draft(
                "Differs".into(),
                hub,
                vec![differs],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        let stopped = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert!(stopped.needs_approval);
        assert_eq!(stopped.run.detail.as_deref(), Some("first_run_conflicts"));
        let guard = &stopped.pairs[0].guards[0];
        assert_eq!(
            (guard.code.as_str(), guard.conflicts),
            ("first_run_conflicts", Some(1))
        );
        assert!(
            guard.message.contains("different versions of 1 file:"),
            "{guard:?}"
        );
        assert!(!c.join("docs/one.txt").exists(), "nothing was changed");
        let waiting = core.pending_approval_detail(sync).await?.unwrap();
        assert_eq!(waiting.guards[0].guard, *guard);
        assert!(crate::error_words("first_run_conflicts".into()).is_some());
        // Approved, both versions are kept (P1).
        let done = core.approve_run(stopped.run.id)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::DoneWithIssues), "{done:?}");
        assert_eq!(std::fs::read(c.join("same.txt")).unwrap(), b"same");
        let kept = std::fs::read_dir(&c)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("conflict"))
            .count();
        assert_eq!(kept, 1, "the target's version is beside it");

        // Set to review its first run: even a copy into an empty folder
        // waits. The setting is saved, edited and read back.
        let mut draft = new_sync_draft("Careful".into(), hub, vec![empty], SyncMode::AddOnly);
        draft.review_first_run = true;
        let made = core.add_sync(draft).await?;
        let sync = made.sync.sync.id;
        assert!(made.sync.sync.settings.review_first_run);
        let stopped = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert!(stopped.needs_approval);
        assert_eq!(stopped.pairs[0].guards.len(), 1);
        assert_eq!(stopped.pairs[0].guards[0].code, "first_run");
        assert!(!d.join("same.txt").exists());
        // Switched off before anybody answered, the next run goes ahead.
        let mut settings = core.sync(sync).await?.sync.settings;
        settings.review_first_run = false;
        let edited = core.update_sync(sync, settings).await?;
        assert!(!edited.sync.settings.review_first_run && !edited.sync.needs_preview);
        let done = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(done.run.result, Some(RunResult::Done), "{done:?}");
        assert!(d.join("same.txt").exists());
        assert!(core.pending_approval(sync).await?.is_none());
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// A record of a stopped run written by a build from before D-19 has no
/// numbers for the new guards, and still loads.
#[test]
fn a_guard_kept_by_an_older_build_still_loads() {
    let old = r#"{"code":"first_run","side":null,"removes":null,"files":null,"percent":null,
                  "needed":null,"available":null,"message":"x"}"#;
    let guard: SyncGuard = serde_json::from_str(old).unwrap();
    assert_eq!(
        (guard.conflicts, guard.to_hub, guard.to_target),
        (None, None, None)
    );
    assert_eq!(guard.to_engine(), Some(ferry_engine::plan::Guard::FirstRun));
    // And each new guard goes to the engine and back with its numbers.
    for engine in [
        ferry_engine::plan::Guard::FirstRunConflicts { conflicts: 3 },
        ferry_engine::plan::Guard::UnrelatedFolders {
            to_hub: 4,
            to_target: 5,
        },
    ] {
        let record = SyncGuard::from(&engine);
        let json = serde_json::to_string(&record).unwrap();
        let back: SyncGuard = serde_json::from_str(&json).unwrap();
        assert_eq!(back.to_engine(), Some(engine));
        assert!(!record.message.is_empty());
    }
}

/// Screens read the list of syncs again when they hear that a run ended,
/// and nothing tells them to read it later. So by then the run must be out
/// of the list, or a sync that ended in milliseconds is shown as syncing
/// for good (seen on Android, 2026-12-29).
#[test]
fn a_run_is_said_to_have_ended_only_once_the_list_says_so_too() {
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    write(&a, "one.txt", b"one");
    let (sync, subscription) = crate::runtime::block_on(async {
        let subscription = core.subscribe(recorder.clone())?;
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        let draft = new_sync_draft("Pair".into(), hub, vec![target], SyncMode::TwoWay);
        let sync = core.add_sync(draft).await?.sync.sync.id;
        run(&core, sync).await;
        Ok((sync, subscription))
    })
    .unwrap();
    let ends = || {
        recorder
            .events()
            .iter()
            .filter(|event| matches!(event, Event::SyncRunFinished { .. }))
            .count()
    };
    let until = |met: &dyn Fn() -> bool, limit: Duration| {
        let began = std::time::Instant::now();
        while !met() && began.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(5));
        }
        met()
    };
    let listed_as_running =
        || crate::runtime::block_on(async { Ok(core.sync(sync).await?.running) }).unwrap();
    assert!(until(&|| ends() > 0, Duration::from_secs(10)));
    let before = ends();

    // The run is stopped between its end in the engine and the end of its
    // task: the moment a reader used to be able to fall into.
    let pause = core.shared.syncs.hold_ended_runs.try_write().unwrap();
    let handle = core.start_sync(sync, RunTrigger::Manual).unwrap();
    assert!(
        until(&|| ends() > before, Duration::from_secs(10)),
        "the end is announced"
    );
    let running_when_told = listed_as_running();
    drop(pause);
    assert!(
        !running_when_told,
        "the end was announced while the list still said the sync was running"
    );
    crate::runtime::block_on(async {
        handle.wait().await?;
        core.stop().await;
        Ok(())
    })
    .unwrap();
    drop(subscription);
}

/// The database fails under a scheduled run that nobody waits for. A
/// screen must hear of its end all the same, or it says "Syncing" for good.
#[test]
fn a_run_the_database_fails_is_announced_noted_and_off_the_list() {
    /// Takes the sync's target away as soon as its run has started.
    #[derive(Debug)]
    struct Saboteur(Arc<crate::core::Shared>, i64);
    impl crate::events::EventListener for Saboteur {
        fn on_event(&self, event: Event) {
            if matches!(event, Event::SyncRunStarted { .. }) {
                self.0.db.remove_pair(ferry_db::PairId(self.1), 1).unwrap();
            }
        }
    }
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    for n in 0..400 {
        write(&a, &format!("many/{n:03}.txt"), &[7_u8; 2000]);
    }
    crate::runtime::block_on(async {
        let hub = folder(&core, "A", &a).await;
        let target = folder(&core, "B", &b).await;
        let draft = new_sync_draft("Pair".into(), hub, vec![target], SyncMode::TwoWay);
        let made = core.add_sync(draft).await?.sync;
        let sync = made.sync.id;
        let _heard = core.subscribe(recorder.clone())?;
        let saboteur = Saboteur(Arc::clone(&core.shared), made.targets[0].pair_id);
        let _sabotaged = core.subscribe(Arc::new(saboteur))?;

        let handle = core.start_sync(sync, RunTrigger::Scheduled)?;
        let end = tokio::time::timeout(
            Duration::from_secs(20),
            recorder.wait_for(|event| matches!(event, Event::SyncRunFinished { .. })),
        )
        .await
        .expect("the end is announced");
        let Event::SyncRunFinished { run_id, result, .. } = end else {
            unreachable!()
        };
        assert_eq!(result, RunResult::Failed);
        let overview = core.sync(sync).await?;
        assert!(!overview.running);
        let last = overview.last_run.expect("the run is in the history");
        assert_eq!((last.id, last.result), (run_id, Some(RunResult::Failed)));
        assert_eq!(last.error_code.as_deref(), Some("database"));
        assert_eq!(handle.run_id(), Some(run_id));
        assert!(handle.wait().await.is_err());
        let notices = core.shared.db.waiting_notices()?;
        assert!(
            notices
                .iter()
                .any(|notice| notice.kind == ferry_db::NoticeKind::RunFailed),
            "{notices:?}"
        );
        core.stop().await;
        Ok(())
    })
    .unwrap();
    let ends = recorder.events();
    let ends = ends
        .iter()
        .filter(|event| matches!(event, Event::SyncRunFinished { .. }));
    assert_eq!(ends.count(), 1);
}
