//! What a sync's run says about folders, and Ferry's own files in a
//! synced folder, through the boundary: device folders and a vault.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::core::Core;
use crate::core::testing::{device_draft, started};
use crate::error::FerryError;
use crate::events::Event;
use crate::events::testing::Recorder;
use crate::ops::{BrowseMode, BrowsePage, BrowseRequest, ClashPolicy};
use crate::sync_runs::{RunOutcome, RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};
use crate::working::SaveMode;

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

/// A folder as an open screen asks for it: from what the core keeps.
fn kept(location_id: i64, path: &str) -> BrowseRequest {
    BrowseRequest {
        location_id,
        path: path.to_owned(),
        sort: None,
        show_hidden: Some(true),
        mode: BrowseMode::CacheThenRefresh,
        offset: 0,
        limit: 200,
    }
}

fn names(page: &BrowsePage) -> Vec<&str> {
    page.items.iter().map(|item| item.name.as_str()).collect()
}

/// The names of a page that are marked as Ferry's own.
fn own(page: &BrowsePage) -> Vec<&str> {
    let mut own: Vec<&str> = page
        .items
        .iter()
        .filter(|item| item.is_ferry_internal)
        .map(|item| item.name.as_str())
        .collect();
    own.sort_unstable();
    own
}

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

/// Where in what was heard a folder was said to have changed.
fn told_at(events: &[Event], location_id: i64, path: &str) -> Option<usize> {
    events.iter().position(|event| {
        matches!(event, Event::FolderChanged { location_id: at, path: folder }
            if *at == location_id && folder == path)
    })
}

/// Waits for a folder to be said to have changed.
async fn told_of(recorder: &Recorder, location_id: i64, path: &str) {
    for _ in 0..500 {
        if told_at(&recorder.events(), location_id, path).is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nothing said that {path:?} of {location_id} changed");
}

fn code(result: Result<impl Sized, FerryError>) -> String {
    match result {
        Ok(_) => "allowed".to_owned(),
        Err(error) => error.detail().code,
    }
}

/// A phone folder synced into a folder of a vault, both sides folders
/// inside their places, so both are hidden locations (SPEC §6.21).
struct World {
    core: Arc<Core>,
    _dir: tempfile::TempDir,
    recorder: Arc<Recorder>,
    phone_root: std::path::PathBuf,
    phone: i64,
    inside: i64,
    hub: i64,
    target: i64,
    sync: i64,
}

async fn world(core: Arc<Core>, dir: tempfile::TempDir, mode: SyncMode) -> World {
    let recorder = Arc::new(Recorder::default());
    let phone_root = dir.path().join("phone");
    write(&phone_root, "Photos/2026/a.jpg", b"a");
    write(&phone_root, "Photos/2026/b.jpg", b"b");
    write(&phone_root, "Photos/top.txt", b"top");
    write(&phone_root, "Other/untouched.txt", b"u");
    let phone = core
        .add_location(device_draft("Phone", &phone_root, false))
        .await
        .unwrap()
        .id;
    let storage = core
        .add_location(device_draft("Enc", &dir.path().join("enc"), true))
        .await
        .unwrap()
        .id;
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
        .await
        .unwrap();
    let inside = vault.vault.location_id.unwrap();
    let hub = core
        .add_sync_folder(phone, "Photos".into(), false)
        .await
        .unwrap();
    let target = core
        .add_sync_folder(inside, "Backups/Photos".into(), true)
        .await
        .unwrap();
    assert!(hub.hidden && target.hidden);
    let sync = core
        .add_sync(new_sync_draft(
            "Photos".into(),
            hub.id,
            vec![target.id],
            mode,
        ))
        .await
        .unwrap()
        .sync
        .sync
        .id;
    World {
        core,
        _dir: dir,
        recorder,
        phone_root,
        phone,
        inside,
        hub: hub.id,
        target: target.id,
        sync,
    }
}

#[test]
fn a_run_says_which_folders_it_wrote_into_by_every_place_each_is_known_by() {
    // Found by the iOS integration pass (2026-12-23): a run sent
    // `folder_changed` for nothing, so every open folder of a place a sync
    // touched had to be listed again after every run.
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let w = world(core, dir, SyncMode::TwoWay).await;
        let core = &w.core;
        let _subscription = core.subscribe(w.recorder.clone())?;

        // An open screen on the folder in the vault, by the place a person
        // reaches it through, and one on the phone's.
        let before = core.browse(kept(w.inside, "Backups/Photos")).await?;
        // Nothing is there yet but placeholders for what the hub has.
        assert!(
            before.items.iter().all(|item| item.source.is_some()),
            "{:?}",
            names(&before)
        );
        assert_eq!(
            names(&core.browse(kept(w.phone, "Other")).await?),
            ["untouched.txt"]
        );

        let outcome = run(core, w.sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");

        // The target's folders, as the hidden location and as the vault.
        for (location, path) in [
            (w.target, ""),
            (w.target, "2026"),
            (w.inside, "Backups/Photos"),
            (w.inside, "Backups/Photos/2026"),
        ] {
            told_of(&w.recorder, location, path).await;
        }
        // Once the run is said to be over, and from what the core keeps,
        // the folder is as the run left it. (A run's `wait` and its events
        // travel separately; a screen goes by the events.)
        let first_run = outcome.run.id;
        w.recorder
            .wait_for(|event| {
                matches!(event, Event::SyncRunFinished { run_id, .. } if *run_id == first_run)
            })
            .await;
        let after = core.browse(kept(w.inside, "Backups/Photos")).await?;
        assert_eq!(names(&after), ["2026", ".ferry-id", "top.txt"]);
        assert!(after.items.iter().all(|item| item.source.is_none()));
        let events = w.recorder.events();
        // Said before the run is said to be over, so a screen that lists
        // again on "finished" is not what makes this work.
        let finished = events
            .iter()
            .position(|event| {
                matches!(event, Event::SyncRunFinished { run_id, .. } if *run_id == first_run)
            })
            .expect("the run was said to finish");
        assert!(told_at(&events, w.inside, "Backups/Photos/2026").unwrap() < finished);
        // Folder by folder, not file by file: two files went into 2026.
        let times = events
            .iter()
            .filter(|event| {
                matches!(event, Event::FolderChanged { location_id, path }
                    if *location_id == w.inside && path == "Backups/Photos/2026")
            })
            .count();
        assert_eq!(times, 1, "once for a folder, however many files");
        // What the run did not write into is not said to have changed:
        // the hub was only marked, at its top.
        assert!(told_at(&events, w.phone, "Other").is_none());
        assert!(told_at(&events, w.phone, "Photos/2026").is_none());
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, Event::Missed { .. })),
            "nothing was missed"
        );

        // The other way: a file made in the vault arrives on the phone,
        // and the phone's folder is said to have changed, by both names.
        assert_eq!(
            names(&core.browse(kept(w.phone, "Photos/2026")).await?).len(),
            2
        );
        core.new_file(
            w.inside,
            "Backups/Photos/2026".into(),
            "c.jpg".into(),
            b"c".to_vec(),
        )
        .await?;
        let outcome = run(core, w.sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
        let second_run = outcome.run.id;
        w.recorder
            .wait_for(|event| {
                matches!(event, Event::SyncRunFinished { run_id, .. } if *run_id == second_run)
            })
            .await;
        told_of(&w.recorder, w.hub, "2026").await;
        told_of(&w.recorder, w.phone, "Photos/2026").await;
        assert_eq!(
            names(&core.browse(kept(w.phone, "Photos/2026")).await?),
            ["a.jpg", "b.jpg", "c.jpg"]
        );
        assert_eq!(
            std::fs::read(w.phone_root.join("Photos/2026/c.jpg")).unwrap(),
            b"c"
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn ferrys_own_files_in_a_synced_folder_are_marked_and_are_not_changed_by_file_calls() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let w = world(core, dir, SyncMode::Mirror).await;
        let core = &w.core;
        let outcome = run(core, w.sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
        // Something for the target's trash to hold.
        std::fs::remove_file(w.phone_root.join("Photos/top.txt")).unwrap();
        let outcome = run(core, w.sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");

        // Marked wherever the folder is reached from, and nothing else is:
        // the user's own ignore file is theirs.
        core.new_file(
            w.phone,
            "Photos".into(),
            ".ferryignore".into(),
            b"*.tmp\n".to_vec(),
        )
        .await?;
        let hub_top = core.browse(kept(w.phone, "Photos")).await?;
        assert!(names(&hub_top).contains(&".ferryignore"));
        assert_eq!(own(&hub_top), [".ferry-id"]);
        assert_eq!(own(&core.browse(kept(w.hub, "")).await?), [".ferry-id"]);
        let target_top = core.browse(kept(w.inside, "Backups/Photos")).await?;
        assert_eq!(own(&target_top), [".ferry-id", ".ferry-trash"]);
        assert_eq!(
            own(&core.browse(kept(w.target, "")).await?),
            [".ferry-id", ".ferry-trash"]
        );
        // Everything in the trash is the sync's.
        let trash = core
            .browse(kept(w.inside, "Backups/Photos/.ferry-trash"))
            .await?;
        assert!(!trash.items.is_empty());
        assert_eq!(own(&trash).len(), trash.items.len());
        // A folder that is not a side's top has none, whatever its files
        // are called.
        core.new_file(
            w.phone,
            "Other".into(),
            ".ferry-id".into(),
            b"mine".to_vec(),
        )
        .await?;
        assert!(own(&core.browse(kept(w.phone, "Other")).await?).is_empty());
        assert!(own(&core.browse(kept(w.phone, "Photos/2026")).await?).is_empty());

        // Every file call that would change one is refused, by either
        // name of the folder, before anything is done.
        let marker = "Backups/Photos/.ferry-id";
        let trash_dir = "Backups/Photos/.ferry-trash";
        let refusals = [
            code(core.delete(w.inside, marker.into(), false)),
            code(core.delete(w.target, ".ferry-id".into(), false)),
            code(core.delete(w.inside, trash_dir.into(), true)),
            code(core.queue_delete(w.inside, vec!["Backups/x".into(), marker.into()])),
            code(core.queue_delete(w.phone, vec!["Photos/.ferry-id".into()])),
            code(core.queue_move(
                w.inside,
                vec![trash_dir.into()],
                w.inside,
                String::new(),
                ClashPolicy::Ask,
            )),
            code(core.queue_copy(
                w.phone,
                vec!["Other/untouched.txt".into()],
                w.inside,
                trash_dir.into(),
                ClashPolicy::Ask,
            )),
            code(core.queue_copy(
                w.phone,
                vec!["Other/.ferry-id".into()],
                w.inside,
                "Backups/Photos".into(),
                ClashPolicy::Replace,
            )),
            code(
                core.rename(w.inside, marker.into(), "Backups/Photos/id.txt".into())
                    .await,
            ),
            code(
                core.rename(w.inside, "elsewhere".into(), marker.into())
                    .await,
            ),
            code(
                core.write_small(w.inside, marker.into(), b"x".to_vec(), true)
                    .await,
            ),
            code(
                core.create_folder(w.inside, format!("{trash_dir}/new"))
                    .await,
            ),
            code(
                core.new_file(w.target, ".ferry-trash".into(), "n.txt".into(), Vec::new())
                    .await,
            ),
            code(
                core.begin_save(w.inside, marker.into(), None, SaveMode::Overwrite, None)
                    .await,
            ),
            code(core.copy(
                w.phone,
                "Other/untouched.txt".into(),
                w.inside,
                marker.into(),
                true,
            )),
            code(core.upload("/nowhere".into(), w.target, ".ferry-id".into(), true)),
        ];
        for (index, refusal) in refusals.iter().enumerate() {
            assert_eq!(refusal, "files.ferry-own", "call {index}");
        }
        let refused = core.delete(w.inside, marker.into(), false).unwrap_err();
        assert_eq!(refused.kind(), crate::error::ErrorKind::Conflict);
        assert!(!refused.detail().retryable);
        // Reading is not changing.
        assert!(
            !core
                .read_small(w.inside, marker.into())
                .await?
                .bytes
                .is_empty()
        );
        // The same names where no sync is are files like any others.
        core.delete(w.phone, "Other/.ferry-id".into(), false)?
            .wait()
            .await?;

        // The sync still knows its folders: nothing above disturbed it.
        let outcome = run(core, w.sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");

        // Without the sync they are what they look like: listed unmarked,
        // and deleted like anything else.
        core.remove_sync(w.sync, false).await?;
        let after = core.browse(kept(w.inside, "Backups/Photos")).await?;
        assert!(own(&after).is_empty(), "{:?}", own(&after));
        for name in names(&after) {
            if name.starts_with(".ferry-") {
                core.delete(w.inside, format!("Backups/Photos/{name}"), true)?
                    .wait()
                    .await?;
            }
        }
        let cleaned = core.browse(kept(w.inside, "Backups/Photos")).await?;
        assert!(
            !names(&cleaned)
                .iter()
                .any(|name| name.starts_with(".ferry-")),
            "{:?}",
            names(&cleaned)
        );
        assert!(names(&cleaned).contains(&"2026"));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_folder_ferry_keeps_for_a_sync_is_not_renamed_or_removed_as_a_place() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
        let w = world(core, dir, SyncMode::Mirror).await;
        let core = &w.core;
        for side in [w.hub, w.target] {
            let renamed = core.rename_location(side, "Mine".into()).await.unwrap_err();
            assert_eq!(renamed.detail().code, "location.hidden");
            assert_eq!(renamed.kind(), crate::error::ErrorKind::Conflict);
            let removed = core.remove_location(side).await.unwrap_err();
            assert_eq!(removed.detail().code, "location.hidden");
        }
        // Nor when no sync uses it any more, in the moment before it is
        // swept: it was never a place.
        let spare = core.add_sync_folder(w.phone, "Other".into(), false).await?;
        assert_eq!(
            code(core.remove_location(spare.id).await),
            "location.hidden"
        );
        assert_eq!(
            code(core.rename_location(spare.id, "x".into()).await),
            "location.hidden"
        );
        let all = core.locations().await?;
        let side = all.iter().find(|l| l.id == w.target).unwrap();
        assert_ne!(side.name, "Mine");
        // A real place is renamed as ever.
        assert_eq!(
            core.rename_location(w.phone, "My phone".into()).await?.name,
            "My phone"
        );

        // What owns them still removes them: the sync going, and the sweep.
        core.remove_sync(w.sync, false).await?;
        core.shared.sweep_sync_folders(true);
        let left = core.locations().await?;
        assert!(left.iter().all(|l| !l.hidden), "{left:?}");
        // And the place they were folders of goes as a place does.
        core.remove_location(w.phone).await?;
        Ok::<(), FerryError>(())
    })
    .unwrap();
}
