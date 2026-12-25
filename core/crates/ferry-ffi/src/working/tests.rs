//! Working copies, small files and archives through the boundary.

use std::time::Duration;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::ops::{ClashPolicy, TransferState};
use crate::vaults::{VaultCipher, VaultCreateRequest};

#[test]
fn a_device_file_opens_in_place_and_small_files_are_read_made_and_saved() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), b"one").unwrap();
    crate::runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        assert!(core.is_writable(location).await?);
        let copy = core.open_file(location, "a.txt".into())?.wait().await?;
        assert!(copy.in_place);
        assert!(copy.local_path.ends_with("files/a.txt"));

        let made = core
            .new_file(location, String::new(), "b.md".into(), b"# b".to_vec())
            .await?;
        assert_eq!((made.path.as_str(), made.size), ("b.md", Some(3)));
        let taken = core
            .new_file(location, String::new(), "b.md".into(), Vec::new())
            .await
            .unwrap_err();
        assert_eq!(taken.kind(), crate::ErrorKind::Conflict);

        let read = core.read_small(location, "b.md".into()).await?;
        assert_eq!(read.bytes, b"# b");
        let saved = core
            .save_small(
                location,
                "b.md".into(),
                b"# b, again".to_vec(),
                read.version.clone(),
                SaveMode::IfUnchanged,
            )
            .await?;
        assert!(saved.saved && !saved.as_copy);
        // The same version again is stale now: nothing is written.
        let stale = core
            .save_small(
                location,
                "b.md".into(),
                b"lost?".to_vec(),
                read.version,
                SaveMode::IfUnchanged,
            )
            .await?;
        assert!(stale.changed && !stale.saved);
        assert_eq!(std::fs::read(folder.join("b.md")).unwrap(), b"# b, again");
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_vault_file_is_fetched_edited_saved_back_and_wiped_when_the_vault_locks() {
    let (core, dir) = started();
    crate::runtime::block_on(async {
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
        core.new_file(inside, String::new(), "note.txt".into(), b"first".to_vec())
            .await?;

        let copy = core.open_file(inside, "note.txt".into())?.wait().await?;
        assert!(!copy.in_place);
        assert_eq!(std::fs::read(&copy.local_path).unwrap(), b"first");
        std::fs::write(&copy.local_path, b"second, longer").unwrap();
        assert!(core.working_copy(copy.id.clone()).await?.edited);
        assert_eq!(core.working_copies().await.len(), 1);
        let saved = core
            .save_working_copy(copy.id.clone(), SaveMode::IfUnchanged)
            .await?;
        assert!(saved.saved, "{saved:?}");
        assert_eq!(
            core.read_small(inside, "note.txt".into()).await?.bytes,
            b"second, longer"
        );

        core.lock_vault(vault.vault.id)?;
        for _ in 0..200 {
            if !std::path::Path::new(&copy.local_path).exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !std::path::Path::new(&copy.local_path).exists(),
            "nothing decrypted outlives the lock"
        );
        assert!(core.working_copies().await.is_empty());
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_archive_is_listed_and_one_entry_opened_without_extracting_it() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    std::fs::create_dir_all(folder.join("album/inner")).unwrap();
    std::fs::write(folder.join("album/a.txt"), b"alpha").unwrap();
    std::fs::write(folder.join("album/inner/b.txt"), b"beta").unwrap();
    crate::runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        let job = core
            .queue_compress(location, vec!["album".into()], None)
            .await?;
        let mut state = job.state;
        for _ in 0..500 {
            state = core.transfer(job.id).await?.state;
            if state == TransferState::Done || state == TransferState::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(state, TransferState::Done);
        let zip = core
            .transfer_report(job.id)
            .and_then(|report| report.created)
            .expect("the report names the zip");

        let root = core.list_archive(zip.clone(), String::new(), None).await?;
        assert_eq!(root.items.len(), 1);
        let album = core.list_archive(zip.clone(), "album".into(), None).await?;
        let names: Vec<&str> = album.items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["inner", "a.txt"]);
        let path = core
            .open_archive_entry(zip.clone(), "album/inner/b.txt".into())
            .await?;
        assert_eq!(std::fs::read(path).unwrap(), b"beta");
        // And it extracts through the queue.
        let out = core
            .queue_extract(zip, Vec::new(), None, ClashPolicy::KeepBoth)
            .await?;
        assert!(out.id > job.id);
        Ok(())
    })
    .unwrap();
}
