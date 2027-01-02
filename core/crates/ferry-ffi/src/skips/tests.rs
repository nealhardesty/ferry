//! Skipping a folder with a file in it, through the boundary: a device
//! folder synced with a folder of a vault.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::core::Core;
use crate::core::testing::{device_draft, started};
use crate::error::FerryError;
use crate::events::Event;
use crate::events::testing::Recorder;
use crate::ops::{BrowseMode, BrowsePage, BrowseRequest, ItemMark};
use crate::sync_runs::{RunOutcome, RunResult, RunTrigger};
use crate::syncs::{SyncDraft, SyncMode, SyncSide, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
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

async fn browse(core: &Core, location_id: i64, path: &str) -> BrowsePage {
    core.browse(BrowseRequest {
        location_id,
        path: path.to_owned(),
        sort: None,
        show_hidden: Some(true),
        mode: BrowseMode::Refresh,
        offset: 0,
        limit: 200,
    })
    .await
    .unwrap()
}

fn names(page: &BrowsePage) -> Vec<&str> {
    page.items.iter().map(|item| item.name.as_str()).collect()
}

fn mark(page: &BrowsePage, name: &str) -> Option<ItemMark> {
    page.items
        .iter()
        .find(|item| item.name == name)
        .unwrap()
        .mark
}

/// A folder of the phone, and a folder in a vault to sync it with.
struct World {
    core: Arc<Core>,
    _dir: tempfile::TempDir,
    root: PathBuf,
    hub: i64,
    vault: i64,
}

async fn world((core, dir): (Arc<Core>, tempfile::TempDir)) -> World {
    let root = dir.path().join("phone");
    write(&root, "Films/a.mkv", b"film");
    write(&root, "Films/Old/b.mkv", b"old film");
    write(&root, "Notes/n.txt", b"note");
    let hub = core
        .add_location(device_draft("Phone", &root, false))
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
        .unwrap()
        .vault
        .location_id
        .unwrap();
    World {
        core,
        _dir: dir,
        root,
        hub,
        vault,
    }
}

fn draft(w: &World) -> SyncDraft {
    new_sync_draft("S".into(), w.hub, vec![w.vault], SyncMode::TwoWay)
}

fn code(result: Result<impl Sized, FerryError>) -> String {
    match result {
        Ok(_) => "allowed".to_owned(),
        Err(error) => error.detail().code,
    }
}

#[test]
fn spec_6_15_a_folder_is_skipped_and_synced_again_on_either_side() {
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        let created = core.add_sync(draft(&w)).await.unwrap();
        let sync = created.sync.sync.id;
        let pair = created.sync.targets[0].pair_id;
        assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
        // On the phone, by the hub's file; in the vault, by its own.
        for on in [None, Some(pair)] {
            let recorder = Arc::new(Recorder::default());
            let subscription = core.subscribe(recorder.clone()).unwrap();
            core.skip_folder(sync, on, "Films".into()).await.unwrap();
            let (side, here, there) = match on {
                None => (SyncSide::Hub, w.hub, w.vault),
                Some(_) => (SyncSide::Target, w.vault, w.hub),
            };
            let known = core.skipped_folders(sync).await.unwrap();
            assert_eq!(known.len(), 1);
            assert_eq!((known[0].side, known[0].location_id), (side, here));
            assert_eq!((known[0].path.as_str(), known[0].is_gone), ("Films", false));
            let inside = browse(core, here, "Films").await;
            assert!(names(&inside).contains(&".syncignore"), "seen at once");
            // The folder above is told too: it shows the folder's mark.
            let told = Event::FolderChanged {
                location_id: here,
                path: String::new(),
            };
            for _ in 0..200 {
                if recorder.events().contains(&told) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert!(recorder.events().contains(&told), "{:?}", recorder.events());
            drop(subscription);
            // Said where the file is, without waiting for a run.
            assert_eq!(
                mark(&browse(core, here, "").await, "Films"),
                Some(ItemMark::KeptNotSyncing)
            );

            write(&w.root, "Films/new.mkv", b"new");
            assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
            let films = browse(core, w.vault, "Films").await;
            assert!(
                films
                    .items
                    .iter()
                    .all(|item| item.name != "new.mkv" || item.source.is_some())
            );
            let other = browse(core, there, "Films").await;
            assert!(
                other
                    .items
                    .iter()
                    .all(|item| item.name != ".syncignore" || item.source.is_some()),
                "the file does not travel"
            );

            let back = core.unskip_folder(sync, on, "Films".into()).await.unwrap();
            assert_eq!((back.files, back.still_inside), (1, None));
            assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
            assert!(names(&browse(core, w.vault, "Films").await).contains(&"new.mkv"));
            assert!(core.skipped_folders(sync).await.unwrap().is_empty());
            std::fs::remove_file(w.root.join("Films/new.mkv")).unwrap();
            assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
        }
        assert_eq!(
            code(core.skip_folder(sync, None, String::new()).await),
            "sync.skip.top"
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

/// A folder's screen reads again whenever it is told of the folder, at
/// once and never later. What it ends up with must be how things are.
#[test]
fn a_screen_that_reads_when_told_ends_with_the_right_mark() {
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        let other = tempfile::tempdir().unwrap();
        let second = core
            .add_location(device_draft("Second", other.path(), true))
            .await
            .unwrap()
            .id;
        let mut two = draft(&w);
        two.target_location_ids = vec![second];
        let sync = core.add_sync(two).await.unwrap().sync;
        let (id, pair) = (sync.sync.id, sync.targets[0].pair_id);
        assert_eq!(run(core, id).await.run.result, Some(RunResult::Done));

        let shown = Arc::new(std::sync::Mutex::new(None));
        let mut events = core.shared.bus.receiver().unwrap();
        let reader = {
            let (core, shown) = (Arc::clone(core), Arc::clone(&shown));
            tokio::spawn(async move {
                while let Ok(event) = events.recv().await {
                    let mode = match event {
                        Event::FolderChanged { location_id, path }
                            if location_id == second && path.is_empty() =>
                        {
                            BrowseMode::CacheThenRefresh
                        }
                        Event::ListingRefreshed {
                            location_id,
                            path,
                            changed: true,
                        } if location_id == second && path.is_empty() => BrowseMode::CacheOnly,
                        _ => continue,
                    };
                    let page = core
                        .browse(BrowseRequest {
                            location_id: second,
                            path: String::new(),
                            sort: None,
                            show_hidden: None,
                            mode,
                            offset: 0,
                            limit: 200,
                        })
                        .await
                        .unwrap();
                    *shown.lock().unwrap() = mark(&page, "Films");
                }
            })
        };
        // However long the reading takes, it ends with the right mark, and
        // stays there.
        let ends_with = async |right: &dyn Fn(Option<ItemMark>) -> bool, what: String| {
            let now = || *shown.lock().unwrap();
            for _ in 0..1200 {
                if right(now()) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            assert!(right(now()), "{what}: {:?}", now());
        };
        for round in 0..5 {
            core.skip_folder(id, Some(pair), "Films".into())
                .await
                .unwrap();
            ends_with(
                &|mark| mark == Some(ItemMark::KeptNotSyncing),
                format!("skipped, round {round}"),
            )
            .await;
            core.unskip_folder(id, Some(pair), "Films".into())
                .await
                .unwrap();
            ends_with(
                &|mark| mark != Some(ItemMark::KeptNotSyncing),
                format!("synced again, round {round}"),
            )
            .await;
        }
        reader.abort();
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

/// The marks worked out for a target's folder are kept for a moment. They
/// are gone before anyone is told of a change: a screen that asks at once
/// was given "not syncing" for a folder that is synced again, for good.
#[test]
fn a_change_is_told_after_the_kept_marks_are_gone() {
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        let other = tempfile::tempdir().unwrap();
        let second = core
            .add_location(device_draft("Second", other.path(), true))
            .await
            .unwrap()
            .id;
        let mut two = draft(&w);
        two.target_location_ids = vec![second];
        let sync = core.add_sync(two).await.unwrap().sync;
        let (id, pair) = (sync.sync.id, sync.targets[0].pair_id);
        assert_eq!(run(core, id).await.run.result, Some(RunResult::Done));
        let look = || {
            core.browse(BrowseRequest {
                location_id: second,
                path: String::new(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::CacheThenRefresh,
                offset: 0,
                limit: 200,
            })
        };
        core.skip_folder(id, Some(pair), "Films".into())
            .await
            .unwrap();
        let skipped = look().await.unwrap();
        assert_eq!(mark(&skipped, "Films"), Some(ItemMark::KeptNotSyncing));

        // Undo, as far as the moment the folder is told of.
        let engine = core.shared.engine().unwrap();
        engine
            .unskip_folder(ferry_db::SyncId(id), Some(ferry_db::PairId(pair)), "Films")
            .await
            .unwrap();
        core.shared.skip_changed(second, "Films");
        let again = look().await.unwrap();
        assert_ne!(mark(&again, "Films"), Some(ItemMark::KeptNotSyncing));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn spec_6_15_the_copies_of_a_skipped_folder_can_go() {
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        let sync = core.add_sync(draft(&w)).await.unwrap().sync.sync.id;
        assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
        assert_eq!(
            code(core.remove_skipped_copies(sync, None, "Films".into()).await),
            "sync.skip.not-skipped"
        );
        core.skip_folder(sync, None, "Films".into()).await.unwrap();
        let gone = core
            .remove_skipped_copies(sync, None, "Films".into())
            .await
            .unwrap();
        assert_eq!((gone.removed, gone.freed, gone.kept.len()), (2, 12, 0));
        assert!(w.root.join("Films/Old/b.mkv").exists());
        assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
        // A placeholder says it is on the phone and not here.
        let top = browse(core, w.vault, "").await;
        assert_eq!(mark(&top, "Films"), Some(ItemMark::NotOnThisDevice));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn spec_6_15_a_sync_is_made_with_folders_skipped() {
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        // Not made: nothing is left behind.
        let failed = core
            .add_sync_skipping(draft(&w), vec!["Films".into(), "Nowhere".into()])
            .await;
        assert!(failed.is_err());
        assert!(!w.root.join("Films/.syncignore").exists());

        let made = core
            .add_sync_skipping(draft(&w), vec!["Films/Old".into()])
            .await
            .unwrap();
        assert_eq!(made.by_file, ["Films/Old"]);
        assert!(made.by_exclusion.is_empty());
        let sync = made.created.sync.sync.id;
        assert_eq!(run(core, sync).await.run.result, Some(RunResult::Done));
        let films = browse(core, w.vault, "Films").await;
        assert_eq!(mark(&films, "Old"), Some(ItemMark::NotOnThisDevice));
        assert_eq!(mark(&films, "a.mkv"), Some(ItemMark::Synced));
        let among = core
            .already_skipped(
                w.hub,
                vec!["Films".into(), "Films/Old".into(), "Notes".into()],
            )
            .await
            .unwrap();
        assert_eq!(among, ["Films/Old"]);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn spec_6_15_a_folder_that_cannot_be_written_to_is_refused_by_a_code() {
    use std::os::unix::fs::PermissionsExt as _;
    let new = started();
    crate::runtime::block_on(async {
        let w = world(new).await;
        let core = &w.core;
        let films = w.root.join("Films");
        std::fs::set_permissions(&films, std::fs::Permissions::from_mode(0o555)).unwrap();
        let made = core
            .add_sync_skipping(draft(&w), vec!["Films".into()])
            .await
            .unwrap();
        assert_eq!(made.by_exclusion, ["Films"]);
        let sync = made.created.sync.sync.id;
        assert_eq!(
            code(core.skip_folder(sync, None, "Films".into()).await),
            "sync.skip.read-only"
        );
        assert!(crate::codes::words_for("sync.skip.read-only").is_some());
        std::fs::set_permissions(&films, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Synced again takes the exclusion back.
        let back = core
            .unskip_folder(sync, None, "Films".into())
            .await
            .unwrap();
        assert_eq!((back.files, back.exclusions), (0, 1));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}
