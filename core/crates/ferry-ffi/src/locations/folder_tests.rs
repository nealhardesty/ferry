//! A folder inside a location as a sync's side (SPEC §6.21).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use super::*;
use crate::core::testing::{device_draft, started};
use crate::ops::{BrowseMode, BrowseRequest, ItemMark};
use crate::sync_runs::{RunOutcome, RunResult, RunTrigger};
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
fn a_folder_of_a_location_is_a_side_without_becoming_a_place() {
    let (core, dir) = started();
    let (phone, nas) = (dir.path().join("phone"), dir.path().join("nas"));
    write(&phone, "Photos/2024/a.jpg", b"a");
    write(&phone, "Photos/2024/trip/b.jpg", b"b");
    write(&phone, "Notes/private.txt", b"not synced");
    write(&phone, "Photos/file.txt", b"a file, not a folder");
    runtime::block_on(async {
        let phone_id = folder(&core, "Phone", &phone).await;
        let nas_id = folder(&core, "NAS", &nas).await;

        // What is not a folder cannot be a side, and nothing is added.
        let missing = core
            .add_sync_folder(phone_id, "Photos/2031".into(), false)
            .await
            .unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
        let a_file = core
            .add_sync_folder(phone_id, "Photos/file.txt".into(), true)
            .await
            .unwrap_err();
        assert_eq!(a_file.detail().code, "location.path.not-a-folder");
        let nowhere = core
            .add_sync_folder(9_999, "x".into(), true)
            .await
            .unwrap_err();
        assert_eq!(nowhere.kind(), ErrorKind::NotFound);
        let escape = core.add_sync_folder(phone_id, "../up".into(), true).await;
        assert!(escape.is_err());
        assert!(core.sync_folders(phone_id).await?.is_empty());
        assert_eq!(core.locations().await?.len(), 2);

        // The root of a location is the location.
        let root = core.add_sync_folder(phone_id, String::new(), false).await?;
        assert_eq!((root.id, root.hidden), (phone_id, false));

        let hub = core
            .add_sync_folder(phone_id, "/Photos/2024/".into(), false)
            .await?;
        assert!(hub.hidden);
        assert_eq!(hub.parent_location_id, Some(phone_id));
        assert_eq!(hub.parent_path.as_deref(), Some("Photos/2024"));
        assert_eq!(hub.kind, LocationKind::Device);
        assert!(hub.path.ends_with("phone/Photos/2024"));
        assert_eq!(
            hub.abilities,
            core.location(phone_id).await?.abilities,
            "it can do what its parent can, without a probe of its own"
        );
        // Asked again, it is the same one; a folder of it is a folder of
        // the place they are both in.
        let again = core
            .add_sync_folder(phone_id, "Photos/2024".into(), false)
            .await?;
        assert_eq!(again.id, hub.id);
        let deeper = core.add_sync_folder(hub.id, "trip".into(), false).await?;
        assert_eq!(deeper.parent_location_id, Some(phone_id));
        assert_eq!(deeper.parent_path.as_deref(), Some("Photos/2024/trip"));
        // A target folder that is not there yet is made on request.
        let target = core
            .add_sync_folder(nas_id, "Backups/Phone photos".into(), true)
            .await?;
        assert!(nas.join("Backups/Phone photos").is_dir());

        // The places are still two; the folders are told apart.
        let all = core.locations().await?;
        let visible: Vec<i64> = all.iter().filter(|l| !l.hidden).map(|l| l.id).collect();
        assert_eq!(visible, [nas_id, phone_id]);
        assert_eq!(all.iter().filter(|l| l.hidden).count(), 3);
        let folders = core.sync_folders(phone_id).await?;
        assert_eq!(
            folders.iter().map(|f| f.id).collect::<Vec<_>>(),
            [hub.id, deeper.id]
        );

        // A sync between the two folders moves what is in them, and only
        // that.
        let made = core
            .add_sync(new_sync_draft(
                "Photos".into(),
                hub.id,
                vec![target.id],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        let outcome = run(&core, sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
        assert_eq!(
            std::fs::read(nas.join("Backups/Phone photos/trip/b.jpg")).unwrap(),
            b"b"
        );
        assert!(!nas.join("Backups/Phone photos/Notes").exists());
        assert!(!nas.join("Notes").exists());
        assert!(!nas.join("Photos").exists());
        write(&nas, "Backups/Phone photos/from nas.jpg", b"n");
        run(&core, sync).await;
        assert_eq!(
            std::fs::read(phone.join("Photos/2024/from nas.jpg")).unwrap(),
            b"n"
        );

        // Browsing the place the user knows shows the marks of the sync
        // its folder is in; outside the folder there are none.
        let rows = |path: &str| {
            core.browse(BrowseRequest {
                location_id: phone_id,
                path: path.into(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 100,
            })
        };
        let inside = rows("Photos/2024").await?.items;
        let mark = |name: &str| inside.iter().find(|row| row.name == name).unwrap().mark;
        assert_eq!(mark("a.jpg"), Some(ItemMark::Synced));
        assert_eq!(mark("trip"), Some(ItemMark::Synced));
        let deeper_rows = rows("Photos/2024/trip").await?.items;
        assert_eq!(deeper_rows[0].mark, Some(ItemMark::Synced));
        let outside = rows("Notes").await?.items;
        assert_eq!(outside[0].mark, None);
        let above = rows("Photos").await?.items;
        assert!(above.iter().all(|row| row.mark.is_none()));

        // The place cannot be removed while a sync uses a folder of it,
        // and says so in what depends on it.
        let uses = core.location_use(phone_id).await?;
        assert_eq!((uses.syncs_as_hub, uses.removable), (1, false));
        let refused = core.remove_location(phone_id).await.unwrap_err();
        assert_eq!(refused.detail().code, "location.in-use");
        assert_eq!(core.location_use(nas_id).await?.sync_targets, 1);

        // A folder no sync uses goes by itself; one in use never does.
        assert_eq!(
            core.shared.sweep_sync_folders(false),
            0,
            "made within the hour"
        );
        assert_eq!(core.shared.sweep_sync_folders(true), 1);
        assert!(core.location(deeper.id).await.is_err());
        assert!(core.location(hub.id).await.is_ok());
        core.remove_sync(sync, false).await?;
        assert_eq!(core.shared.sweep_sync_folders(true), 2);
        assert_eq!(core.locations().await?.len(), 2);
        // No file was touched by any of it.
        assert!(phone.join("Photos/2024/a.jpg").exists());
        assert!(nas.join("Backups/Phone photos/a.jpg").exists());
        core.remove_location(phone_id).await?;
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_folder_inside_a_vault_is_a_side_and_locks_with_the_vault() {
    let (core, dir) = started();
    let docs = dir.path().join("docs");
    write(&docs, "letter.txt", b"dear nobody");
    write(&docs, "sub/deep.txt", b"deep");
    runtime::block_on(async {
        let hub = folder(&core, "Docs", &docs).await;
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
        let (vault_id, inside) = (vault.vault.id, vault.vault.location_id.unwrap());
        core.new_file(
            inside,
            String::new(),
            "elsewhere.txt".into(),
            b"not in the sync".to_vec(),
        )
        .await?;

        let side = core
            .add_sync_folder(inside, "Backups/Docs".into(), true)
            .await?;
        assert!(side.hidden);
        assert_eq!(side.kind, LocationKind::Vault);
        assert_eq!(side.vault_id, Some(vault_id));
        assert_eq!(side.parent_location_id, Some(inside));
        // The vault still has one inside, and it is not the folder.
        assert_eq!(core.vault(vault_id).await?.vault.location_id, Some(inside));

        let sync = core
            .add_sync(new_sync_draft(
                "Docs".into(),
                hub,
                vec![side.id],
                SyncMode::Mirror,
            ))
            .await?
            .sync
            .sync
            .id;
        let outcome = run(&core, sync).await;
        assert_eq!(outcome.run.result, Some(RunResult::Done), "{outcome:?}");
        // It arrived inside the folder of the vault, readable through the
        // vault, and what else the vault holds was left alone.
        assert_eq!(
            core.read_small(inside, "Backups/Docs/sub/deep.txt".into())
                .await?
                .bytes,
            b"deep"
        );
        assert_eq!(
            core.read_small(inside, "elsewhere.txt".into()).await?.bytes,
            b"not in the sync"
        );
        assert!(core.read_small(inside, "letter.txt".into()).await.is_err());

        // The vault cannot be removed from under the sync.
        let refused = core.remove_vault(vault_id).await.unwrap_err();
        assert_eq!(refused.detail().code, "vault.in-use");

        // Locked, the folder is locked: the run waits, and nothing more.
        core.lock_vault(vault_id)?;
        write(&docs, "later.txt", b"later");
        let waiting = core.start_sync(sync, RunTrigger::Manual)?.wait().await?;
        assert_eq!(waiting.run.result, Some(RunResult::Waiting), "{waiting:?}");
        let locked = core
            .add_sync_folder(inside, "Another".into(), true)
            .await
            .unwrap_err();
        assert_eq!(locked.kind(), ErrorKind::Locked);
        core.unlock_vault(vault_id, Some("pw".into()), false)
            .await?;
        let after = run(&core, sync).await;
        assert_eq!(after.run.result, Some(RunResult::Done), "{after:?}");
        assert_eq!(
            core.read_small(inside, "Backups/Docs/later.txt".into())
                .await?
                .bytes,
            b"later"
        );
        Ok::<(), FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_picked_folder_that_moves_takes_its_sync_folders_with_it() {
    let (core, dir) = started();
    let (old, new) = (dir.path().join("old"), dir.path().join("new"));
    write(&old, "Photos/a.jpg", b"a");
    write(&new, "Photos/a.jpg", b"a");
    runtime::block_on(async {
        let place = folder(&core, "Picked", &old).await;
        let side = core.add_sync_folder(place, "Photos".into(), false).await?;
        assert!(side.path.ends_with("old/Photos"));
        core.update_location_bookmark(
            place,
            Some(vec![1, 2, 3]),
            Some(new.to_string_lossy().into_owned()),
        )
        .await?;
        let moved = core.location(side.id).await?;
        assert!(moved.path.ends_with("new/Photos"), "{}", moved.path);
        assert_eq!(moved.parent_path.as_deref(), Some("Photos"));
        Ok::<(), FerryError>(())
    })
    .unwrap();
}
