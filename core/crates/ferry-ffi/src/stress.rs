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

/// Whether a listing's failure is the one it may meet while a file in
/// the folder is being written: a device folder shows a file before it
/// is whole (no `AtomicWrites`), a file shorter than a vault's header is
/// `Corrupt`, and a vault fails a listing that holds one rather than
/// leave it out (`Undecryptable::Fail`). It is an answer, which is what
/// these tests are about, and it names the file; whether a listing
/// should fail for it is another question, noted in the handoff.
fn met_a_write(error: &FerryError) -> bool {
    error.kind() == crate::ErrorKind::Corrupt
        && error.detail().path.is_some_and(|path| {
            path.rsplit('/')
                .next()
                .is_some_and(|name| name.starts_with('w'))
        })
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
                    if let Err(error) = page {
                        assert!(
                            met_the_lock(&error) || met_a_write(&error),
                            "a listing: {error:?}"
                        );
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
        // And afterwards the vault answers, and what it says is true.
        // (A write the lock cut short can have left a file shorter than a
        // header, and a vault fails a listing that holds one, SPEC §10.4:
        // an answer, and one that names the file.)
        for page in six_screens(&core, made.inside).await {
            if let Err(error) = page {
                assert!(met_a_write(&error), "afterwards: {error:?}");
            }
        }
        let top = core
            .browse(ask(made.inside, "", BrowseMode::Refresh))
            .await?;
        assert!(top.items.iter().any(|item| item.name == "Diary.txt"));
        Ok(())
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
