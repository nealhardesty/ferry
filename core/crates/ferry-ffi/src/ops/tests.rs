//! The queue and Browse through the boundary, over device folders and a
//! vault.

use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::events::testing::Recorder;
use crate::vaults::{VaultCipher, VaultCreateRequest};

/// Waits until job `id` has finished, and returns it.
async fn finished(core: &Core, id: i64) -> TransferRecord {
    for _ in 0..600 {
        let job = core.transfer(id).await.unwrap();
        if matches!(
            job.state,
            TransferState::Done | TransferState::Failed | TransferState::Cancelled
        ) {
            return job;
        }
        if job.phase == TransferPhase::Asking {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("job {id} never finished");
}

/// Waits for a job to end, whatever it asks on the way. After a question
/// has been answered the job still reads "asking" until the queue takes the
/// answer up, so [`finished`] may return it as it was (seen on CI's macOS
/// runner, 2026-12-27).
async fn ended(core: &Core, id: i64) -> TransferRecord {
    for _ in 0..600 {
        let job = core.transfer(id).await.unwrap();
        if matches!(
            job.state,
            TransferState::Done | TransferState::Failed | TransferState::Cancelled
        ) {
            return job;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("job {id} never ended");
}

fn request(location_id: i64, path: &str) -> BrowseRequest {
    BrowseRequest {
        location_id,
        path: path.to_owned(),
        sort: None,
        show_hidden: None,
        mode: BrowseMode::Refresh,
        offset: 0,
        limit: 200,
    }
}

fn names(page: &BrowsePage) -> Vec<&str> {
    page.items.iter().map(|item| item.name.as_str()).collect()
}

#[test]
fn a_selection_is_copied_moved_and_deleted_through_the_queue() {
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let from = dir.path().join("from");
    std::fs::create_dir_all(from.join("album/2026")).unwrap();
    std::fs::write(from.join("album/2026/a.jpg"), vec![1_u8; 70_000]).unwrap();
    std::fs::write(from.join("album/note.txt"), b"hello").unwrap();
    std::fs::write(from.join("loose.txt"), b"loose").unwrap();

    crate::runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let source = core
            .add_location(device_draft("From", &from, false))
            .await?
            .id;
        let dest = core
            .add_location(device_draft("To", &dir.path().join("to"), true))
            .await?
            .id;

        let size = core
            .measure(source, vec!["album".into(), "loose.txt".into()])
            .await?;
        assert_eq!((size.files, size.folders, size.bytes), (3, 2, 70_010));

        let job = core.queue_copy(
            source,
            vec!["album".into(), "loose.txt".into()],
            dest,
            "backup".into(),
            ClashPolicy::Ask,
        )?;
        assert_eq!(job.kind, TransferKind::Copy);
        let done = finished(&core, job.id).await;
        assert_eq!(done.state, TransferState::Done, "{done:?}");
        assert_eq!(done.files_done, 3);
        assert_eq!(
            std::fs::read(dir.path().join("to/backup/album/2026/a.jpg")).unwrap(),
            vec![1_u8; 70_000]
        );
        let report = core.transfer_report(job.id).expect("the report is kept");
        assert_eq!(report.failure_count, 0);

        // The same again stops and asks; the answer is carried out.
        let again = core.queue_copy(
            source,
            vec!["loose.txt".into()],
            dest,
            "backup".into(),
            ClashPolicy::Ask,
        )?;
        let asking = finished(&core, again.id).await;
        assert_eq!(asking.phase, TransferPhase::Asking);
        let question = asking.question.expect("the question is on the job");
        assert_eq!(question.existing.path, "backup/loose.txt");
        core.answer_clash(again.id, ClashChoice::KeepBoth, true)?;
        assert_eq!(ended(&core, again.id).await.state, TransferState::Done);
        let listed = core.browse(request(dest, "backup")).await?;
        assert_eq!(listed.total, 3);
        assert!(
            names(&listed)
                .iter()
                .any(|name| name.starts_with("loose") && *name != "loose.txt")
        );

        // A verify says the two trees are the same.
        let verify = core.queue_verify(
            ItemPlace {
                location_id: source,
                path: "album".into(),
            },
            ItemPlace {
                location_id: dest,
                path: "backup/album".into(),
            },
        )?;
        assert_eq!(finished(&core, verify.id).await.state, TransferState::Done);
        let compared = core.transfer_report(verify.id).unwrap();
        assert_eq!((compared.same, compared.difference_count), (2, 0));

        // Move, then delete.
        let moved = core.queue_move(
            dest,
            vec!["backup/album".into()],
            dest,
            String::new(),
            ClashPolicy::Skip,
        )?;
        assert_eq!(finished(&core, moved.id).await.state, TransferState::Done);
        assert!(dir.path().join("to/album/note.txt").is_file());
        assert!(!dir.path().join("to/backup/album").exists());
        let deleted = core.queue_delete(dest, vec!["album".into()])?;
        assert_eq!(finished(&core, deleted.id).await.state, TransferState::Done);
        assert!(!dir.path().join("to/album").exists());

        // Suspending stops the queue without ending it.
        core.prepare_for_suspend().await;
        let after = core.queue_duplicate(source, "loose.txt".into())?;
        assert_eq!(finished(&core, after.id).await.state, TransferState::Done);
        assert!(core.remove_transfer(after.id).is_ok());

        let page = core.transfers(None, 2).await?;
        assert_eq!(page.transfers.len(), 2);
        assert!(page.next.is_some());
        let summary = core.queue_summary().await?;
        assert_eq!((summary.running, summary.queued), (0, 0));
        assert_eq!(core.clear_finished_transfers()?, 5);
        assert!(core.transfers(None, 50).await?.transfers.is_empty());
        core.stop().await;
        Ok(())
    })
    .unwrap();

    let events = recorder.events();
    let changed = events
        .iter()
        .filter(|event| matches!(event, Event::TransferChanged { .. }))
        .count();
    assert!(changed >= 10, "every job reported its changes: {changed}");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::TransferNeedsAnswer { .. }))
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, Event::FolderChanged { .. }))
    );
}

#[test]
fn a_folder_is_browsed_with_its_remembered_view_recents_and_favourites() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    for (name, size) in [("b.txt", 3), ("a.txt", 30), (".secret", 1), ("c.png", 2)] {
        std::fs::write(folder.join(name), vec![0_u8; size]).unwrap();
    }
    crate::runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        core.set_show_hidden(location, false).await?;
        let page = core.browse(request(location, "")).await?;
        assert_eq!(
            names(&page),
            ["sub", "a.txt", "b.txt", "c.png"],
            "folders first, by name"
        );
        assert_eq!(page.hidden_count, 1);
        assert_eq!(page.items[3].extension, "png");
        assert!(!page.from_cache);

        // The folder remembers its order; the location, hidden files.
        let settings = FolderViewSettings {
            view: Some(ViewKind::Icons),
            sort_key: Some(BrowseSortKey::Size),
            sort_descending: Some(true),
            folders_first: Some(false),
            ..FolderViewSettings::default()
        };
        core.set_folder_view(location, String::new(), settings)
            .await?;
        // Sorting at the top says nothing of hidden files, and leaves
        // their switch as it was.
        let switched = FolderViewSettings {
            show_hidden: Some(false),
            ..settings
        };
        assert_eq!(core.folder_view(location, String::new()).await?, switched);
        assert_eq!(core.browse(request(location, "")).await?.total, 4);
        // In a folder further in it is not written down at all, or the
        // location's switch would no longer reach that folder.
        core.set_folder_view(location, "sub".into(), settings)
            .await?;
        assert_eq!(core.folder_view(location, "sub".into()).await?, settings);
        core.set_show_hidden(location, true).await?;
        let page = core.browse(request(location, "")).await?;
        assert_eq!(page.view.view, ViewKind::Icons);
        assert_eq!(page.total, 5);
        assert_eq!(page.items[0].name, "a.txt", "largest first");
        // Paging.
        let mut second = request(location, "");
        (second.offset, second.limit) = (2, 2);
        let rows = core.browse(second).await?;
        assert_eq!(
            (rows.items.len(), rows.offset, rows.next_offset),
            (2, 2, Some(4))
        );
        // A second look comes from the cache.
        let mut cached = request(location, "");
        cached.mode = BrowseMode::CacheOnly;
        assert!(core.browse(cached).await?.from_cache);

        core.note_recent(location, "a.txt".into(), false).await?;
        core.note_recent(location, "sub".into(), true).await?;
        assert_eq!(core.recents(None, 10).await?.len(), 2);
        assert_eq!(core.recents(Some(true), 10).await?[0].path, "sub");
        assert!(core.remove_recent(location, "sub".into()).await?);
        core.clear_recents().await?;
        assert!(core.recents(None, 10).await?.is_empty());

        let first = core.add_favourite(location, "sub".into()).await?;
        let second = core.add_favourite(location, "a.txt".into()).await?;
        assert!(first.is_folder && !second.is_folder);
        core.reorder_favourites(vec![second.id, first.id]).await?;
        assert_eq!(core.favourites().await?[0].name, "a.txt");
        assert!(core.remove_favourite(location, "a.txt".into()).await?);
        assert_eq!(core.favourites().await?.len(), 1);

        let sum = core.checksum(location, "b.txt".into()).await?;
        assert_eq!(
            sum,
            "709e80c88487a2411e1ee4dfb9f22a861492d20c4765150c0c794abd70f8147c"
        );

        let missing = core.browse(request(location, "nowhere")).await.unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_search_streams_hits_and_can_be_cancelled() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    std::fs::create_dir_all(folder.join("deep/er")).unwrap();
    std::fs::write(folder.join("deep/er/Report 2026.pdf"), b"x").unwrap();
    std::fs::write(folder.join("report.txt"), b"x").unwrap();
    std::fs::write(folder.join("other.txt"), b"x").unwrap();
    crate::runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        let search = core.search(location, String::new(), "report".into(), false)?;
        let mut found = Vec::new();
        while let Some(batch) = Arc::clone(&search).next_batch().await {
            found.extend(batch.hits.into_iter().map(|hit| hit.item.path));
            if batch.done {
                break;
            }
        }
        found.sort();
        assert_eq!(found, ["deep/er/Report 2026.pdf", "report.txt"]);

        // Also when hits are waiting already: many times, for the two were
        // once chosen between by chance.
        for wait in [0, 20].repeat(12) {
            let cancelled = core.search(location, String::new(), "report".into(), false)?;
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
            cancelled.cancel();
            assert!(Arc::clone(&cancelled).next_batch().await.is_none());
            assert!(Arc::clone(&cancelled).next_batch().await.is_none());
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_queue_works_into_a_vault_and_waits_when_it_is_locked() {
    let (core, dir) = started();
    let plain = dir.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::write(plain.join("secret.txt"), b"the quick brown fox").unwrap();
    crate::runtime::block_on(async {
        let source = core
            .add_location(device_draft("Plain", &plain, false))
            .await?
            .id;
        let storage = core
            .add_location(device_draft("Enc", &dir.path().join("enc"), true))
            .await?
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
            .await?;
        let inside = vault.vault.location_id.unwrap();

        let job = core.queue_copy(
            source,
            vec!["secret.txt".into()],
            inside,
            "in".into(),
            ClashPolicy::Ask,
        )?;
        assert_eq!(finished(&core, job.id).await.state, TransferState::Done);
        assert_eq!(
            core.read_range(inside, "in/secret.txt".into(), 4, 5)
                .await?,
            b"quick"
        );
        let page = core.browse(request(inside, "in")).await?;
        assert_eq!(names(&page), ["secret.txt"]);
        assert_eq!(page.items[0].extension, "txt");
        // No name from inside the vault goes into the database: not as a
        // cached listing, a folder's view, a favourite or a recent.
        core.set_folder_view(
            inside,
            "in".into(),
            FolderViewSettings {
                sort_key: Some(BrowseSortKey::Size),
                ..FolderViewSettings::default()
            },
        )
        .await?;
        assert_eq!(
            core.browse(request(inside, "")).await?.view.sort.key,
            BrowseSortKey::Size
        );
        // One view for the whole vault, so a sort in any folder of it meets
        // the switch for hidden files: never set, it stays so.
        let sorted = FolderViewSettings {
            sort_key: Some(BrowseSortKey::Date),
            ..FolderViewSettings::default()
        };
        core.set_folder_view(inside, "in".into(), sorted).await?;
        assert_eq!(core.folder_view(inside, "in".into()).await?, sorted);
        core.set_show_hidden(inside, false).await?;
        core.set_folder_view(inside, "in".into(), sorted).await?;
        assert_eq!(
            core.folder_view(inside, "in".into()).await?.show_hidden,
            Some(false)
        );
        let refused = core
            .add_favourite(inside, "in/secret.txt".into())
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "browse.vault.not-kept");
        core.add_favourite(inside, String::new()).await?;
        core.note_recent(inside, "in/secret.txt".into(), false)
            .await?;
        assert!(core.recents(None, 10).await?.is_empty());
        // A search finds it, and leaves no listing behind either.
        let search = core.search(inside, String::new(), "secret".into(), false)?;
        let mut found = 0;
        while let Some(batch) = Arc::clone(&search).next_batch().await {
            found += batch.hits.len();
            if batch.done {
                break;
            }
        }
        assert_eq!(found, 1);
        for folder in ["", "in"] {
            let cached = core
                .database()
                .listing(LocationId(inside), folder, 1)
                .unwrap();
            assert!(cached.is_none(), "no listing of a vault is kept on disk");
        }
        // Nothing of it is on disk in the clear, the queue's temporary
        // names included.
        let mut stack = vec![dir.path().join("enc")];
        while let Some(folder) = stack.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    assert!(!path.to_string_lossy().contains("secret"));
                    let bytes = std::fs::read(&path).unwrap();
                    assert!(!bytes.windows(11).any(|w| w == b"quick brown"));
                }
            }
        }

        // A job on the vault stores no path: the database and its journal
        // are read, byte for byte, while one is queued and after it ends.
        let on_disk = |needle: &str| {
            let mut stack = vec![dir.path().join("Library"), dir.path().join("tmp")];
            while let Some(folder) = stack.pop() {
                for entry in std::fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if std::fs::read(&path)
                        .unwrap()
                        .windows(needle.len())
                        .any(|window| window == needle.as_bytes())
                    {
                        return Some(path);
                    }
                }
            }
            None
        };
        let within = core.queue_copy(
            inside,
            vec!["in/secret.txt".into()],
            inside,
            "zebra-crossing-folder".into(),
            ClashPolicy::Ask,
        )?;
        assert_eq!(within.source_paths, ["in/secret.txt"]);
        assert_eq!(on_disk("zebra-crossing"), None);
        assert_eq!(on_disk("secret.txt"), None);
        assert_eq!(finished(&core, within.id).await.state, TransferState::Done);
        let listed = core.transfers(None, 50).await?.transfers;
        assert!(
            listed
                .iter()
                .any(|job| job.dest_path.as_deref() == Some("zebra-crossing-folder")),
            "this launch still shows the job whole"
        );
        assert_eq!(on_disk("zebra-crossing"), None);
        assert_eq!(on_disk("secret.txt"), None);
        let stored = core
            .database()
            .transfer(ferry_db::TransferId(within.id))
            .unwrap();
        assert!(stored.source_paths.is_empty());

        // Locked: browsing says so, and a job does not pretend.
        core.lock_vault(vault.vault.id)?;
        assert!(
            core.transfers(None, 50).await?.transfers.is_empty(),
            "its jobs went with the keys"
        );
        let locked = core.browse(request(inside, "in")).await.unwrap_err();
        assert_eq!(locked.kind(), ErrorKind::Locked);
        let refused = core.queue_copy(
            source,
            vec!["secret.txt".into()],
            inside,
            "again".into(),
            ClashPolicy::Ask,
        )?;
        let ended = finished(&core, refused.id).await;
        assert_ne!(ended.state, TransferState::Done);
        Ok(())
    })
    .unwrap();
}

/// Waits for the events to hold a `FolderChanged` of this folder.
async fn told_of(recorder: &Recorder, location_id: i64, path: &str) {
    for _ in 0..500 {
        let told = recorder.events().iter().any(|event| {
            matches!(event, Event::FolderChanged { location_id: at, path: folder }
                if *at == location_id && folder == path)
        });
        if told {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nothing said that {path:?} of {location_id} changed");
}

#[test]
fn a_folder_listed_from_the_cache_shows_what_a_job_just_did() {
    // Found by the iOS integration pass (2026-12-23): a vault's folder
    // listed with `cache_then_refresh` straight after a queued copy into
    // it came back as it was before, until asked for with `refresh`.
    let (core, dir) = started();
    let recorder = Arc::new(Recorder::default());
    let plain = dir.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    crate::runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let source = core
            .add_location(device_draft("Plain", &plain, false))
            .await?
            .id;
        let other = core
            .add_location(device_draft("Other", &dir.path().join("other"), true))
            .await?
            .id;
        let storage = core
            .add_location(device_draft("Enc", &dir.path().join("enc"), true))
            .await?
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
            .await?;
        let inside = vault.vault.location_id.unwrap();
        let cached = |location_id: i64, path: &str| BrowseRequest {
            mode: BrowseMode::CacheThenRefresh,
            ..request(location_id, path)
        };

        // Every kind of place the queue writes into: a vault's top folder,
        // a folder in a vault, and a device folder.
        core.create_folder(inside, "Inbox".into()).await?;
        core.create_folder(other, "Inbox".into()).await?;
        for (round, (dest, folder)) in [
            (inside, ""),
            (inside, "Inbox"),
            (other, ""),
            (other, "Inbox"),
        ]
        .into_iter()
        .enumerate()
        {
            let name = format!("copied-{round}.txt");
            std::fs::write(plain.join(&name), b"o").unwrap();
            // Listed, so it is cached, the way an open screen has it.
            let before = core.browse(cached(dest, folder)).await?;
            assert!(!names(&before).contains(&name.as_str()));
            let job = core.queue_copy(
                source,
                vec![name.clone()],
                dest,
                folder.to_owned(),
                ClashPolicy::Ask,
            )?;
            assert_eq!(finished(&core, job.id).await.state, TransferState::Done);
            // At once, and from whatever the core keeps.
            let after = core.browse(cached(dest, folder)).await?;
            assert!(
                names(&after).contains(&name.as_str()),
                "round {round}: {:?} after the copy",
                names(&after)
            );
            told_of(&recorder, dest, folder).await;

            // And taken away again by the queue.
            let path = if folder.is_empty() {
                name.clone()
            } else {
                format!("{folder}/{name}")
            };
            let job = core.queue_delete(dest, vec![path])?;
            assert_eq!(finished(&core, job.id).await.state, TransferState::Done);
            let gone = core.browse(cached(dest, folder)).await?;
            assert!(
                !names(&gone).contains(&name.as_str()),
                "round {round}: {:?} after the delete",
                names(&gone)
            );
        }
        Ok(())
    })
    .unwrap();
}

/// Reports the network, as the app does.
fn on(core: &Core, network: crate::core::NetworkKind) {
    core.report_environment(crate::core::DeviceEnvironment {
        network,
        ..crate::core::DeviceEnvironment::default()
    });
}

/// Waits until job `id` asks about mobile data; `false` when it ended
/// without asking.
async fn asks_first(core: &Core, id: i64) -> bool {
    for _ in 0..600 {
        let job = core.transfer(id).await.unwrap();
        if job.mobile_data.is_some() {
            return true;
        }
        if job.finished_ms.is_some() {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("job {id} neither asked nor ended");
}

/// The setting "Ask before large transfers on mobile data" against the
/// network, and an app that does not show the question (SPEC §9.7).
#[test]
fn a_large_transfer_asks_first_on_mobile_data_only() {
    use crate::core::NetworkKind::{Cellular, Other, Unknown, Wifi};
    let (core, dir) = started();
    let from = dir.path().join("from");
    std::fs::create_dir_all(&from).unwrap();
    std::fs::write(from.join("film.mov"), vec![1_u8; 5_000]).unwrap();
    let sim = Arc::new(ferry_store::backend::sim::SimStore::new());
    crate::runtime::block_on(async {
        let source = core
            .add_location(device_draft("From", &from, false))
            .await?
            .id;
        let db = core.database();
        let connection = db
            .create_connection(
                &ferry_db::ConnectionSpec::new(ferry_db::ConnectionKind::WebDav, "NAS"),
                1,
            )
            .unwrap();
        let server = db
            .create_location(&ferry_db::LocationSpec::remote("NAS", connection.id, ""), 1)
            .unwrap()
            .id
            .0;
        core.shared.registry.attach(server, sim.clone());
        let limit = |value: &str| {
            core.set_setting_json("transfers.ask_above_on_mobile".into(), value.into())
        };
        let copy = |to: &str| {
            core.queue_copy(
                source,
                vec!["film.mov".into()],
                server,
                to.into(),
                ClashPolicy::Ask,
            )
        };
        limit("1000").await?;

        // Until the app says that it shows the question, nothing asks.
        on(&core, Cellular);
        assert!(!asks_first(&core, copy("0")?.id).await);

        core.ask_before_large_transfers();
        for (folder, network, asks) in [
            ("1", Cellular, true),
            ("2", Wifi, false),
            ("3", Other, false),
            ("4", Unknown, false),
        ] {
            on(&core, network);
            let job = copy(folder)?;
            assert_eq!(asks_first(&core, job.id).await, asks, "{network:?}");
            if asks {
                let question = core.transfer(job.id).await?.mobile_data.unwrap();
                assert_eq!((question.bytes, question.files), (5_000, 1));
                assert!(sim.get(&RelPath::new("1/film.mov").unwrap()).is_none());
                core.use_mobile_data(job.id)?;
            }
            assert_eq!(ended(&core, job.id).await.state, TransferState::Done);
        }

        // Wi-Fi comes back, or the setting is changed: it goes on by itself.
        on(&core, Cellular);
        let job = copy("5")?;
        assert!(asks_first(&core, job.id).await);
        on(&core, Wifi);
        assert_eq!(ended(&core, job.id).await.state, TransferState::Done);
        on(&core, Cellular);
        let job = copy("6")?;
        assert!(asks_first(&core, job.id).await);
        limit("null").await?;
        assert_eq!(ended(&core, job.id).await.state, TransferState::Done);
        // "Never ask".
        assert!(!asks_first(&core, copy("7")?.id).await);
        Ok::<(), FerryError>(())
    })
    .unwrap();
}
