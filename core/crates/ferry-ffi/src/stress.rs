//! Many calls at once on one vault (SPEC §10.5): every one is answered.
//!
//! The iOS integration pass found that several listings of one vault,
//! asked for just after it was unlocked, were sometimes none of them
//! answered, and that the vault then answered nothing. These tests ask the
//! same of the core alone, on its real runtime, over real folders.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;
use crate::ops::{BrowseMode, BrowsePage, BrowseRequest, ClashPolicy, TransferState};
use crate::vaults::{VaultCipher, VaultCreateRequest};
use crate::{Core, FerryError, runtime};

const PASSWORD: &str = "tide-pool-lantern-42";
/// Longer than anything here takes, and short enough to fail in.
const PATIENCE: Duration = Duration::from_secs(20);

fn rounds(default: usize) -> usize {
    std::env::var("FERRY_STRESS_ROUNDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}

/// `work`, or a panic naming what was never answered.
async fn answered<T>(what: &str, work: impl Future<Output = T>) -> T {
    match tokio::time::timeout(PATIENCE, work).await {
        Ok(out) => out,
        Err(_) => panic!("{what} was never answered"),
    }
}

fn ask(location_id: i64, path: &str, mode: BrowseMode) -> BrowseRequest {
    BrowseRequest {
        location_id,
        path: path.to_owned(),
        sort: None,
        show_hidden: None,
        mode,
        offset: 0,
        limit: 100,
    }
}

struct Made {
    core: Arc<Core>,
    outer: i64,
    vault: i64,
    inside: i64,
    dir: tempfile::TempDir,
}

/// A device folder, a vault in a folder of it, and in the vault a file
/// and a folder: what the app's test makes.
fn made() -> Made {
    let (core, dir) = started();
    let root = dir.path().join("outer");
    std::fs::create_dir_all(&root).unwrap();
    let (outer, vault, inside) = runtime::block_on(async {
        let outer = core
            .add_location(device_draft("Outer", &root, false))
            .await?
            .id;
        let storage = core
            .add_location(device_draft("Enc", &root.join("vault"), true))
            .await?
            .id;
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: storage,
                    name: "V".into(),
                    password: PASSWORD.into(),
                    cipher: VaultCipher::AesGcm,
                    keep_password: false,
                    unattended: false,
                    lock_after_secs: None,
                },
                16,
            )
            .await?;
        let inside = vault.vault.location_id.unwrap();
        core.write_small(inside, "Diary.txt".into(), b"d".to_vec(), false)
            .await?;
        core.create_folder(inside, "Inbox".into()).await?;
        Ok((outer, vault.vault.id, inside))
    })
    .unwrap();
    Made {
        core,
        outer,
        vault,
        inside,
        dir,
    }
}

async fn settled(core: &Core, id: i64) -> TransferState {
    for _ in 0..1500 {
        let job = core.transfer(id).await.unwrap();
        if matches!(
            job.state,
            TransferState::Done | TransferState::Failed | TransferState::Cancelled
        ) {
            return job.state;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("job {id} never finished");
}

/// Six screens ask at once: four for the top folder, two for a folder in
/// it, in the three modes Browse uses.
async fn six_screens(core: &Arc<Core>, inside: i64) -> Vec<Result<BrowsePage, FerryError>> {
    let mut asked = Vec::new();
    for index in 0..6 {
        let core = Arc::clone(core);
        let path = if index < 4 { "" } else { "Inbox" };
        let mode = match index % 3 {
            0 => BrowseMode::CacheThenRefresh,
            1 => BrowseMode::Refresh,
            _ => BrowseMode::CacheOnly,
        };
        asked.push(tokio::spawn(async move {
            answered("a listing of a vault just unlocked", async {
                core.browse(ask(inside, path, mode)).await
            })
            .await
        }));
    }
    let mut pages = Vec::new();
    for handle in asked {
        pages.push(handle.await.expect("a listing panicked"));
    }
    pages
}

#[test]
fn several_listings_of_a_vault_just_unlocked_are_all_answered() {
    let made = made();
    let core = Arc::clone(&made.core);
    let recorder = Arc::new(Recorder::default());
    let outer_root = made.dir.path().join("outer");
    runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        for round in 0..rounds(300) {
            // The queue writes into the vault and deletes from it.
            std::fs::write(outer_root.join("Outside.txt"), b"o").unwrap();
            let copy = core.queue_copy(
                made.outer,
                vec!["Outside.txt".into()],
                made.inside,
                String::new(),
                ClashPolicy::Ask,
            )?;
            assert_eq!(settled(&core, copy.id).await, TransferState::Done);
            let delete = core.queue_delete(made.inside, vec!["Outside.txt".into()])?;
            assert_eq!(settled(&core, delete.id).await, TransferState::Done);

            assert!(core.lock_vault(made.vault)?, "round {round}: it locks");
            let wrong = core.unlock_vault(made.vault, Some("not-it".into()), false);
            assert!(answered("a wrong password", wrong).await.is_err());
            answered(
                "the unlock",
                core.unlock_vault(made.vault, Some(PASSWORD.into()), false),
            )
            .await?;
            for (index, page) in six_screens(&core, made.inside)
                .await
                .into_iter()
                .enumerate()
            {
                let page =
                    page.unwrap_or_else(|error| panic!("round {round}, screen {index}: {error:?}"));
                let names: Vec<&str> = page.items.iter().map(|item| item.name.as_str()).collect();
                if index < 4 {
                    assert_eq!(
                        names,
                        ["Inbox", "Diary.txt"],
                        "round {round}, screen {index}"
                    );
                } else {
                    assert!(names.is_empty(), "round {round}, screen {index}: {names:?}");
                }
            }
        }
        Ok(())
    })
    .unwrap();
}

/// Whether a failure is one a call may meet while the vault is being
/// locked under it: it is told so, or it is told its file went.
fn met_the_lock(error: &FerryError) -> bool {
    matches!(
        error.kind(),
        crate::ErrorKind::Locked | crate::ErrorKind::NotFound | crate::ErrorKind::Conflict
    )
}

/// Every file under a folder on disk, by path.
fn on_disk(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// What a vault's writes leave beside its entries while they are under
/// way (SPEC §10.4, "Write a file"), and must not leave afterwards.
fn scratch(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    on_disk(root)
        .into_iter()
        .filter(|path| path.to_string_lossy().contains(".ferry-"))
        .collect()
}

#[test]
fn listings_writes_and_the_lock_race_and_every_call_is_answered() {
    let made = made();
    let core = Arc::clone(&made.core);
    let outer_root = made.dir.path().join("outer");
    for index in 0..8 {
        std::fs::write(
            outer_root.join(format!("in-{index}.txt")),
            vec![7_u8; 40_000],
        )
        .unwrap();
    }
    runtime::block_on(async {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopped = |stop: &Arc<std::sync::atomic::AtomicBool>| {
            stop.load(std::sync::atomic::Ordering::Acquire)
        };
        let mut tasks = Vec::new();
        // Eight screens that never stop asking, in every mode.
        for index in 0..8 {
            let (core, stop) = (Arc::clone(&core), Arc::clone(&stop));
            let inside = made.inside;
            tasks.push(tokio::spawn(async move {
                let mut asked = 0_u32;
                while !stopped(&stop) {
                    let path = if index % 2 == 0 { "" } else { "Inbox" };
                    let mode = match (index + asked) % 3 {
                        0 => BrowseMode::CacheThenRefresh,
                        1 => BrowseMode::Refresh,
                        _ => BrowseMode::CacheOnly,
                    };
                    let page = answered("a listing", core.browse(ask(inside, path, mode))).await;
                    // A file being written in the folder, or one whose
                    // write the lock cut short, is never the listing's
                    // trouble: a vault's file is under its name only
                    // when it is whole (SPEC §10.4).
                    match page {
                        Err(error) => assert!(met_the_lock(&error), "a listing: {error:?}"),
                        Ok(page) => {
                            let damaged = page.items.iter().find(|item| item.is_damaged);
                            assert!(damaged.is_none(), "a listing: {damaged:?}");
                        }
                    }
                    asked += 1;
                    tokio::task::yield_now().await;
                }
                asked
            }));
        }
        // Two writers: files made, read, renamed and deleted at once.
        for writer in 0..2 {
            let (core, stop) = (Arc::clone(&core), Arc::clone(&stop));
            let inside = made.inside;
            tasks.push(tokio::spawn(async move {
                let mut done = 0_u32;
                while !stopped(&stop) {
                    let name = format!("Inbox/w{writer}-{done}.txt");
                    let moved = format!("w{writer}-{done}.moved");
                    let work = async {
                        core.write_small(inside, name.clone(), vec![1_u8; 3000], true)
                            .await?;
                        core.read_range(inside, name.clone(), 10, 100).await?;
                        core.rename(inside, name.clone(), moved.clone()).await?;
                        core.delete(inside, moved.clone(), false)?.wait().await?;
                        Ok::<(), FerryError>(())
                    };
                    if let Err(error) = answered("a write", work).await {
                        assert!(met_the_lock(&error), "a write: {error:?}");
                    }
                    done += 1;
                }
                done
            }));
        }
        // The queue copies in and deletes, as fast as it is let.
        {
            let (core, stop) = (Arc::clone(&core), Arc::clone(&stop));
            let (outer, inside) = (made.outer, made.inside);
            tasks.push(tokio::spawn(async move {
                let mut jobs = 0_u32;
                while !stopped(&stop) {
                    let paths: Vec<String> =
                        (0..8).map(|index| format!("in-{index}.txt")).collect();
                    let copy = core
                        .queue_copy(outer, paths, inside, "Queued".into(), ClashPolicy::Replace)
                        .unwrap();
                    // A job on a locked vault waits; it is not waited for.
                    for _ in 0..200 {
                        let job = core.transfer(copy.id).await;
                        if job.map_or(true, |job| {
                            job.state != TransferState::Running
                                && job.state != TransferState::Queued
                        }) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    let _ = core.cancel_transfer(copy.id);
                    jobs += 1;
                }
                jobs
            }));
        }
        // The lock, by hand and by a wrong password, all the while.
        let rounds = rounds(150);
        for round in 0..rounds {
            tokio::time::sleep(Duration::from_millis(3 + (round % 7) as u64)).await;
            core.lock_vault(made.vault)?;
            if round % 3 == 0 {
                let wrong = core.unlock_vault(made.vault, Some("not-it".into()), false);
                assert!(answered("a wrong password", wrong).await.is_err());
            }
            tokio::time::sleep(Duration::from_millis((round % 5) as u64)).await;
            answered(
                "the unlock",
                core.unlock_vault(made.vault, Some(PASSWORD.into()), false),
            )
            .await?;
        }
        stop.store(true, std::sync::atomic::Ordering::Release);
        let mut answers = 0_u32;
        for task in tasks {
            answers += answered("a task that was to stop", task)
                .await
                .expect("a task panicked");
        }
        assert!(answers > rounds as u32, "only {answers} calls were made");
        // And afterwards the vault answers, and what it says is true:
        // every folder lists, with no file in it that a cut-short write
        // left damaged, and nothing of those writes is left on disk.
        for page in six_screens(&core, made.inside).await {
            let page = page.unwrap_or_else(|error| panic!("afterwards: {error:?}"));
            let damaged = page.items.iter().find(|item| item.is_damaged);
            assert!(damaged.is_none(), "afterwards: {damaged:?}");
        }
        let vault_root = outer_root.join("vault");
        for _ in 0..200 {
            if scratch(&vault_root).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(scratch(&vault_root), Vec::<std::path::PathBuf>::new());
        let top = core
            .browse(ask(made.inside, "", BrowseMode::Refresh))
            .await?;
        assert!(top.items.iter().any(|item| item.name == "Diary.txt"));
        Ok(())
    })
    .unwrap();
}

/// SPEC §10.4, "A file that is not whole", through the calls the app
/// makes. Something other than Ferry (a sync service, a copy that gave
/// up) leaves an encrypted file too short to be one. Its folder still
/// lists; the file is there, marked damaged; it cannot be read; and it
/// can be deleted, after which the folder is as if it had never been.
#[test]
fn a_file_cut_short_in_a_vault_is_listed_as_damaged_and_can_be_deleted() {
    let made = made();
    let core = Arc::clone(&made.core);
    let vault_root = made.dir.path().join("outer").join("vault");
    runtime::block_on(async {
        core.write_small(made.inside, "Inbox/good.txt".into(), vec![1; 500], false)
            .await?;
        let before = on_disk(&vault_root);
        core.write_small(made.inside, "Inbox/cut.txt".into(), vec![2; 5000], false)
            .await?;
        let new: Vec<_> = on_disk(&vault_root)
            .into_iter()
            .filter(|path| !before.contains(path))
            .collect();
        assert_eq!(new.len(), 1, "{new:?}");
        // Ten bytes: not even a header.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&new[0])
            .unwrap();
        file.set_len(10).unwrap();
        drop(file);

        for mode in [BrowseMode::Refresh, BrowseMode::CacheThenRefresh] {
            let page = core.browse(ask(made.inside, "Inbox", mode)).await?;
            let names: Vec<_> = page.items.iter().map(|item| item.name.as_str()).collect();
            assert_eq!(names, ["cut.txt", "good.txt"], "{mode:?}");
            let cut = &page.items[0];
            assert!(cut.is_damaged, "{cut:?}");
            assert_eq!(cut.kind, crate::ops::ItemKind::Other);
            assert_eq!(cut.size, None);
            assert!(!page.items[1].is_damaged);
        }
        let stat = core.stat(made.inside, "Inbox/cut.txt".into()).await?;
        assert!(stat.damaged, "{stat:?}");
        let read = core
            .read_range(made.inside, "Inbox/cut.txt".into(), 0, 10)
            .await
            .unwrap_err();
        assert_eq!(read.kind(), crate::ErrorKind::Corrupt);
        // The good file beside it is as it was.
        let good = core
            .read_range(made.inside, "Inbox/good.txt".into(), 0, 500)
            .await?;
        assert_eq!(good, vec![1; 500]);

        core.delete(made.inside, "Inbox/cut.txt".into(), false)?
            .wait()
            .await?;
        let page = core
            .browse(ask(made.inside, "Inbox", BrowseMode::Refresh))
            .await?;
        assert_eq!(page.items.len(), 1);
        assert!(!new[0].exists());
        // And the folder it was in can go, too.
        core.delete(made.inside, "Inbox".into(), true)?
            .wait()
            .await?;
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_vault_locked_for_idleness_under_open_screens_answers_when_unlocked() {
    let made = made();
    let core = Arc::clone(&made.core);
    runtime::block_on(async {
        core.update_vault(
            made.vault,
            crate::vaults::VaultSettings {
                name: "V".into(),
                lock_after_secs: Some(1),
                keep_password: false,
                unattended: false,
            },
            None,
        )
        .await?;
        for round in 0..rounds(3) {
            // Screens ask until the idle timer takes the keys away.
            let mut locked = false;
            for _ in 0..400 {
                tokio::time::sleep(Duration::from_millis(10)).await;
                if !core.vault(made.vault).await?.unlocked {
                    locked = true;
                    break;
                }
            }
            assert!(
                locked,
                "round {round}: the idle timer never locked the vault"
            );
            let refused = core
                .browse(ask(made.inside, "", BrowseMode::CacheThenRefresh))
                .await
                .unwrap_err();
            assert_eq!(refused.kind(), crate::ErrorKind::Locked);
            answered(
                "the unlock",
                core.unlock_vault(made.vault, Some(PASSWORD.into()), false),
            )
            .await?;
            for (index, page) in six_screens(&core, made.inside)
                .await
                .into_iter()
                .enumerate()
            {
                let page = page?;
                assert_eq!(
                    page.items.len(),
                    if index < 4 { 2 } else { 0 },
                    "screen {index}"
                );
            }
        }
        Ok(())
    })
    .unwrap();
}
