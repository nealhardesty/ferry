//! A streamed save and an import through the boundary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::ops::{TransferKind, TransferState};
use crate::vaults::{VaultCipher, VaultCreateRequest};

/// Words no encrypted file and no database would hold by chance.
const MARK: &[u8] = b"PLAINTEXT-MARKER-synthetic-0123456789";

/// A text of about `megabytes` with the mark all through it.
fn marked(megabytes: usize) -> Vec<u8> {
    let mut text = Vec::with_capacity(megabytes * 1024 * 1024 + 64);
    let mut line = 0_u32;
    while text.len() < megabytes * 1024 * 1024 {
        text.extend_from_slice(MARK);
        text.extend_from_slice(format!(" line {line}\n").as_bytes());
        line += 1;
    }
    text
}

/// Every file below a folder that holds the mark.
fn files_with_the_mark(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if let Ok(bytes) = std::fs::read(&path)
                && bytes.windows(MARK.len()).any(|window| window == MARK)
            {
                found.push(path.to_string_lossy().into_owned());
            }
        }
    }
    found
}

async fn vault_in(core: &Core, dir: &Path) -> Result<(i64, i64), FerryError> {
    let storage = core
        .add_location(device_draft("Enc", &dir.join("enc"), true))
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
    Ok((vault.vault.id, vault.vault.location_id.unwrap()))
}

async fn finished(core: &Core, id: i64) -> Result<TransferRecord, FerryError> {
    for _ in 0..1000 {
        let job = core.transfer(id).await?;
        if !matches!(job.state, TransferState::Queued | TransferState::Running) {
            return Ok(job);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the job did not finish");
}

#[test]
fn a_large_file_is_saved_into_a_vault_and_its_plain_text_never_touches_the_disk() {
    let (core, dir) = started();
    runtime::block_on(async {
        let (vault, inside) = vault_in(&core, dir.path()).await?;
        core.new_file(inside, String::new(), "long.txt".into(), b"first".to_vec())
            .await?;
        let read = core.read_small(inside, "long.txt".into()).await?;

        let text = marked(3);
        let save = core
            .begin_save(
                inside,
                "long.txt".into(),
                Some(read.version.clone()),
                SaveMode::IfUnchanged,
                Some(text.len() as u64),
            )
            .await?;
        assert!(!save.changed());
        for piece in text.chunks(256 * 1024) {
            Arc::clone(&save).write(piece.to_vec()).await?;
            // Not in app storage, not in the working copies, not in the
            // vault's own folder: nowhere under anything Ferry writes.
            assert_eq!(files_with_the_mark(dir.path()), Vec::<String>::new());
        }
        assert_eq!(save.written(), text.len() as u64);
        let saved = Arc::clone(&save).commit().await?;
        assert!(saved.saved && !saved.as_copy && !saved.changed, "{saved:?}");
        assert_eq!(saved.item.as_ref().unwrap().size, Some(text.len() as u64));
        assert_eq!(files_with_the_mark(dir.path()), Vec::<String>::new());
        assert!(
            core.working_copies().await.is_empty(),
            "no working copy was made"
        );

        // It is there, whole, and readable through the vault.
        let copy = core.open_file(inside, "long.txt".into())?.wait().await?;
        assert_eq!(std::fs::read(&copy.local_path).unwrap(), text);
        core.discard_working_copy(copy.id).await?;

        // The version it gave is the one the next save is checked against,
        // and the one it was opened with is stale now.
        let stale = core
            .begin_save(
                inside,
                "long.txt".into(),
                Some(read.version.clone()),
                SaveMode::IfUnchanged,
                None,
            )
            .await?;
        assert!(stale.changed(), "known before a byte is sent");
        Arc::clone(&stale).write(b"lost?".to_vec()).await?;
        let refused = Arc::clone(&stale).commit().await?;
        assert!(refused.changed && !refused.saved);
        assert_eq!(refused.item.unwrap().size, Some(text.len() as u64));

        let next = core
            .begin_save(
                inside,
                "long.txt".into(),
                saved.version.clone(),
                SaveMode::IfUnchanged,
                None,
            )
            .await?;
        Arc::clone(&next).write(b"short again".to_vec()).await?;
        assert!(Arc::clone(&next).commit().await?.saved);

        // Keep both: the stale edit lands beside it.
        let both = core
            .begin_save(
                inside,
                "long.txt".into(),
                Some(read.version),
                SaveMode::ConflictCopy,
                None,
            )
            .await?;
        Arc::clone(&both).write(b"my edit".to_vec()).await?;
        let copy = Arc::clone(&both).commit().await?;
        assert!(copy.saved && copy.as_copy);
        let name = copy.item.unwrap().name;
        assert!(name.starts_with("long (conflict"), "{name}");
        assert_eq!(
            core.read_small(inside, "long.txt".into()).await?.bytes,
            b"short again"
        );

        // A locked vault takes no save.
        core.lock_vault(vault)?;
        let locked = core
            .begin_save(inside, "long.txt".into(), None, SaveMode::Overwrite, None)
            .await
            .unwrap_err();
        assert_eq!(locked.kind(), ErrorKind::Locked);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_save_that_is_given_up_or_misused_leaves_the_file_as_it_was() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    std::fs::write(folder.join("keep.txt"), b"as it was").unwrap();
    runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        let begin =
            || core.begin_save(location, "keep.txt".into(), None, SaveMode::Overwrite, None);

        // Aborted part-way.
        let save = begin().await?;
        Arc::clone(&save).write(marked(1)).await?;
        save.abort();
        let after = Arc::clone(&save).write(b"more".to_vec()).await.unwrap_err();
        assert!(
            after.detail().code == "save.ended" || after.kind() == ErrorKind::Cancelled,
            "{after:?}"
        );
        let committed = Arc::clone(&save).commit().await.unwrap_err();
        assert!(
            committed.detail().code == "save.ended" || committed.kind() == ErrorKind::Cancelled,
            "{committed:?}"
        );
        save.abort(); // and again: harmless

        // Dropped without a word.
        let dropped = begin().await?;
        Arc::clone(&dropped).write(marked(1)).await?;
        drop(dropped);

        // A piece too long to be a piece is refused, and the save goes on.
        let save = begin().await?;
        let too_long = vec![0_u8; usize::try_from(save.piece_limit()).unwrap() + 1];
        let error = Arc::clone(&save).write(too_long).await.unwrap_err();
        assert_eq!(error.detail().code, "store.unsupported.too_large");
        Arc::clone(&save).write(b"replaced".to_vec()).await?;
        // Committed twice: the second is told so.
        assert!(Arc::clone(&save).commit().await?.saved);
        let twice = Arc::clone(&save).commit().await.unwrap_err();
        assert_eq!(twice.detail().code, "save.ended");
        assert_eq!(twice.kind(), ErrorKind::Conflict);
        assert_eq!(std::fs::read(folder.join("keep.txt")).unwrap(), b"replaced");

        // A folder has the name; a path that is not one; no such place.
        let folder_there = core
            .begin_save(location, "sub".into(), None, SaveMode::Overwrite, None)
            .await
            .unwrap_err();
        assert_eq!(folder_there.kind(), ErrorKind::Conflict);
        assert!(
            core.begin_save(location, "../out".into(), None, SaveMode::Overwrite, None)
                .await
                .is_err()
        );
        let nowhere = core
            .begin_save(9_999, "a.txt".into(), None, SaveMode::Overwrite, None)
            .await
            .unwrap_err();
        assert_eq!(nowhere.kind(), ErrorKind::NotFound);

        // Nothing but the two files is in the folder: no temporary names.
        for _ in 0..200 {
            if std::fs::read_dir(&folder).unwrap().count() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let mut names: Vec<String> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["keep.txt", "sub"]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn picked_files_are_imported_through_the_queue_into_a_folder_and_into_a_vault() {
    let (core, dir) = started();
    let folder = dir.path().join("files");
    let inbox = dir.path().join("inbox");
    std::fs::create_dir_all(inbox.join("Trip/more")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(inbox.join("photo.jpg"), marked(1)).unwrap();
    std::fs::write(inbox.join("Trip/day 1.txt"), b"one").unwrap();
    std::fs::write(inbox.join("Trip/more/day 2.txt"), b"two").unwrap();
    let pick = |name: &str| inbox.join(name).to_string_lossy().into_owned();
    runtime::block_on(async {
        let location = core
            .add_location(device_draft("Files", &folder, false))
            .await?
            .id;
        let job = core.queue_import(
            vec![pick("photo.jpg"), pick("Trip")],
            location,
            "Incoming".into(),
            ClashPolicy::Ask,
        )?;
        assert_eq!(job.kind, TransferKind::Upload);
        assert_eq!(job.source_location_id, None);
        assert_eq!(job.source_paths, [pick("photo.jpg"), pick("Trip")]);
        let done = finished(&core, job.id).await?;
        assert_eq!(done.state, TransferState::Done, "{done:?}");
        assert_eq!((done.files_done, done.files_total), (3, Some(3)));
        assert_eq!(
            std::fs::read(folder.join("Incoming/Trip/more/day 2.txt")).unwrap(),
            b"two"
        );
        assert!(
            inbox.join("photo.jpg").exists(),
            "the source is the app's to remove"
        );
        // It is in the list with the other jobs.
        let listed = core.transfers(None, 50).await?;
        assert!(listed.transfers.iter().any(|item| item.id == job.id));

        // The same name again asks, like a copy.
        let again = core.queue_import(
            vec![pick("photo.jpg")],
            location,
            "Incoming".into(),
            ClashPolicy::Ask,
        )?;
        let mut question = None;
        for _ in 0..1000 {
            question = core.transfer(again.id).await?.question;
            if question.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let question = question.expect("the job asks");
        assert_eq!(
            question.incoming.location_id, 0,
            "it belongs to no location"
        );
        assert_eq!(question.incoming.name, "photo.jpg");
        assert_eq!(question.existing.path, "Incoming/photo.jpg");
        core.answer_clash(again.id, crate::ops::ClashChoice::KeepBoth, false)?;
        assert_eq!(finished(&core, again.id).await?.state, TransferState::Done);
        assert!(folder.join("Incoming/photo 2.jpg").exists());

        // Into a vault: it arrives encrypted, and the job's row names
        // nothing (SPEC §10.5).
        let (_, inside) = vault_in(&core, dir.path()).await?;
        let job = core.queue_import(vec![pick("Trip")], inside, String::new(), ClashPolicy::Ask)?;
        assert_eq!(finished(&core, job.id).await?.state, TransferState::Done);
        assert_eq!(
            core.read_small(inside, "Trip/day 1.txt".into())
                .await?
                .bytes,
            b"one"
        );
        let row = core.shared.db.transfer(ferry_db::TransferId(job.id))?;
        assert!(row.source_paths.is_empty(), "{row:?}");

        // What cannot be imported is refused when it is queued.
        let relative = core
            .queue_import(
                vec!["Trip".into()],
                location,
                String::new(),
                ClashPolicy::Ask,
            )
            .unwrap_err();
        assert_eq!(relative.kind(), ErrorKind::Unsupported);
        let none = core
            .queue_import(Vec::new(), location, String::new(), ClashPolicy::Ask)
            .unwrap_err();
        assert_eq!(none.kind(), ErrorKind::Unsupported);
        let nowhere = core
            .queue_import(vec![pick("Trip")], 9_999, String::new(), ClashPolicy::Ask)
            .unwrap_err();
        assert_eq!(nowhere.kind(), ErrorKind::NotFound);
        // A source that has gone fails as an item, and the job says so.
        let gone = core.queue_import(
            vec![pick("never.txt")],
            location,
            String::new(),
            ClashPolicy::Ask,
        )?;
        let failed = finished(&core, gone.id).await?;
        assert_eq!(failed.state, TransferState::Failed);
        assert_eq!(failed.error_code.as_deref(), Some("not_found"));
        Ok(())
    })
    .unwrap();
}
