//! All of a server's shares through the boundary (SPEC §8.11), against a
//! real Samba: what the app will call, in the order it will call it.
//!
//! Needs the test stores (`make stores-up`, then
//! `eval "$(scripts/stores/env.sh)"`) and skips loudly without them. The
//! rules themselves are proven without a server in
//! `ferry-store/src/backend/smb/server_tests.rs`.

// A skipped test says so where the person running it will see.
#![allow(clippy::print_stderr)]

use std::path::Path;

use super::*;
use crate::abilities::StoreAbility;
use crate::core::testing::{device_draft, started};
use crate::files::ListRequest;
use crate::locations::LocationDraft;
use crate::ops::{BrowseMode, BrowseRequest};
use crate::sync_runs::{RunOutcome, RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};

struct Samba {
    settings: SmbSettings,
    password: String,
    /// A share the account can write to.
    share: String,
    /// A second one, with other files in it.
    second: String,
}

fn samba(test: &str) -> Option<Samba> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let found = (|| {
        Some(Samba {
            settings: SmbSettings {
                host: var("FERRY_TEST_SMB_HOST")?,
                away_host: None,
                port: var("FERRY_TEST_SMB_PORT")?.parse().ok()?,
                // No share named: all of them.
                share: String::new(),
                user: Some(var("FERRY_TEST_SMB_USER")?),
                domain: None,
                sign_in: SmbSignIn::Account,
            },
            password: var("FERRY_TEST_SMB_PASSWORD")?,
            share: var("FERRY_TEST_SMB_SHARE")?,
            second: var("FERRY_TEST_SMB_GUEST_SHARE")?,
        })
    })();
    if found.is_none() {
        eprintln!(
            "SKIPPED {test}: the Samba test store is not set up. Run `make stores-up` and \
             `eval \"$(scripts/stores/env.sh)\"` (FERRY_TEST_SMB_HOST, _PORT, _SHARE, \
             _GUEST_SHARE, _USER, _PASSWORD)."
        );
    }
    found
}

fn draft(settings: &SmbSettings, secret: &str) -> ConnectionDraft {
    ConnectionDraft {
        name: "Server".into(),
        settings: ConnectionSettings::Smb {
            smb: settings.clone(),
        },
        secret: Some(secret.to_owned()),
        account_id: None,
    }
}

fn top(connection_id: i64) -> LocationDraft {
    LocationDraft {
        name: "Server".into(),
        connection_id: Some(connection_id),
        path: String::new(),
        bookmark: None,
        create_folder: false,
        probe: true,
    }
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

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// Needs no server: nothing here reaches one.
#[test]
fn the_top_of_all_shares_is_known_and_refused_as_a_syncs_side_without_a_server() {
    let (core, dir) = started();
    let settings = SmbSettings {
        host: "nas.invalid".into(),
        away_host: None,
        port: 445,
        share: String::new(),
        user: Some("someone".into()),
        domain: None,
        sign_in: SmbSignIn::Account,
    };
    // Settings saved without a share at all read as all shares.
    let bare: SmbSettings = serde_json::from_str(r#"{"host":"nas.invalid"}"#).unwrap();
    assert_eq!(smb_mode(bare), SmbMode::AllShares);
    let mut spaced = settings.clone();
    spaced.share = "  ".into();
    assert_eq!(smb_mode(spaced), SmbMode::AllShares);

    runtime::block_on(async {
        let saved = core.add_connection(draft(&settings, "secret")).await?;
        let mut unprobed = top(saved.id);
        unprobed.probe = false;
        let place = core.add_location(unprobed).await?;
        assert!(core.shared.is_all_shares_top(place.id));
        let device = core
            .add_location(device_draft("Local", &dir.path().join("local"), true))
            .await?
            .id;
        assert!(!core.shared.is_all_shares_top(device));

        for refused in [
            core.add_sync(new_sync_draft(
                "Hub at the top".into(),
                place.id,
                vec![device],
                SyncMode::TwoWay,
            ))
            .await
            .map(|_| ())
            .unwrap_err(),
            core.add_sync(new_sync_draft(
                "Target at the top".into(),
                device,
                vec![place.id],
                SyncMode::TwoWay,
            ))
            .await
            .map(|_| ())
            .unwrap_err(),
        ] {
            assert_eq!(refused.detail().code, "sync.side.all-shares");
            assert_eq!(refused.kind(), ErrorKind::Unsupported);
            assert!(!refused.detail().retryable);
        }

        // A location inside a share on the same connection is not the
        // top, and neither is the top of a connection to one share.
        let mut inside = top(saved.id);
        inside.probe = false;
        inside.path = "media/photos".into();
        inside.name = "Photos".into();
        let inside = core.add_location(inside).await?;
        assert!(!core.shared.is_all_shares_top(inside.id));
        let mut one = settings.clone();
        one.share = "media".into();
        // Nothing uses the connection, so its shares may be changed.
        core.update_connection(saved.id, draft(&one, "secret"))
            .await?;
        assert!(!core.shared.is_all_shares_top(place.id));
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_connection_to_all_shares_is_tested_browsed_and_kept_to_its_rules() {
    let Some(samba) = samba("a_connection_to_all_shares_is_tested_browsed_and_kept_to_its_rules")
    else {
        return;
    };
    let (core, _dir) = started();
    let work = format!("ffi-all-shares-{}", std::process::id());
    runtime::block_on(async {
        assert_eq!(smb_mode(samba.settings.clone()), SmbMode::AllShares);
        let mut one = samba.settings.clone();
        one.share = samba.share.clone();
        assert_eq!(smb_mode(one.clone()), SmbMode::OneShare);

        // The test of a draft signs in, lists what the account can open,
        // and is the whole answer: nothing is left to choose.
        let tried = core
            .test_connection_draft(draft(&samba.settings, &samba.password))?
            .wait()
            .await?;
        eprintln!(
            "--- all shares, tested: {} {:?}",
            tried.summary, tried.lines
        );
        assert!(tried.ok, "{tried:?}");
        assert!(tried.summary.contains("shares."), "{}", tried.summary);
        assert!(tried.shares.iter().any(|share| share.name == samba.share));
        assert!(tried.lines.iter().any(|line| line.label == "Dialect"));

        let saved = core
            .add_connection(draft(&samba.settings, &samba.password))
            .await?;
        let place = core.add_location(top(saved.id)).await?;
        // Probed without writing anything: what is true of every share.
        let abilities = place.abilities.expect("the top is probed");
        assert!(
            abilities.has(StoreAbility::Write) && !abilities.has(StoreAbility::Usage),
            "{abilities:?}"
        );

        // The top lists shares, and says they are shares.
        let page = core
            .browse(BrowseRequest {
                location_id: place.id,
                path: String::new(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 50,
            })
            .await?;
        let rows: Vec<&str> = page.items.iter().map(|item| item.name.as_str()).collect();
        eprintln!("--- all shares, browsed: {rows:?}");
        assert!(rows.contains(&samba.share.as_str()) && rows.contains(&samba.second.as_str()));
        assert!(page.items.iter().all(|item| item.is_share), "{page:?}");
        let listed = core
            .list(place.id, String::new(), ListRequest::default())
            .await?;
        assert!(listed.entries.iter().all(|entry| entry.share));

        // Nothing is made at the top, and the error says why in a code.
        let refused = core
            .create_folder(place.id, "ffi-no-such-share".into())
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "store.unsupported.share_level");
        assert_eq!(
            crate::error_words(refused.detail().code).as_deref(),
            Some("Only shares are here. Open a share first.")
        );
        let refused = core
            .rename(place.id, samba.share.clone(), "ffi-other-name".into())
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "store.unsupported.share_level");

        // Inside a share everything is as anywhere. Rows there are not
        // shares.
        let here = format!("{}/{work}", samba.share);
        let there = format!("{}/{work}", samba.second);
        core.write_small(place.id, format!("{here}/a.txt"), b"one".to_vec(), true)
            .await?;
        let inside = core
            .browse(BrowseRequest {
                location_id: place.id,
                path: here.clone(),
                sort: None,
                show_hidden: None,
                mode: BrowseMode::Refresh,
                offset: 0,
                limit: 50,
            })
            .await?;
        assert_eq!(inside.items.len(), 1);
        assert!(!inside.items[0].is_share);
        assert_eq!(inside.items[0].path, format!("{here}/a.txt"));

        // From one share to another: a copy, then a move.
        core.copy(
            place.id,
            format!("{here}/a.txt"),
            place.id,
            format!("{there}/copied.txt"),
            false,
        )?
        .wait()
        .await?;
        assert_eq!(
            core.read_range(place.id, format!("{there}/copied.txt"), 0, 10)
                .await?,
            b"one"
        );
        let moved = core
            .rename(
                place.id,
                format!("{here}/a.txt"),
                format!("{there}/moved.txt"),
            )
            .await?;
        assert_eq!(moved.path, format!("{there}/moved.txt"));
        assert!(core.stat(place.id, format!("{here}/a.txt")).await.is_err());

        // Space is a share's.
        let space = core.location_usage_at(place.id, here.clone()).await?;
        assert!(space.total.is_some_and(|total| total > 0), "{space:?}");
        let none = core.location_usage(place.id).await.unwrap_err();
        assert_eq!(none.detail().code, "store.unsupported.missing_ability");

        core.delete(place.id, here, true)?.wait().await?;
        core.delete(place.id, there, true)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_sync_on_a_folder_of_a_share_follows_renames_and_holds_the_connection_to_its_shares() {
    let Some(samba) = samba(
        "a_sync_on_a_folder_of_a_share_follows_renames_and_holds_the_connection_to_its_shares",
    ) else {
        return;
    };
    let (core, dir) = started();
    let work = format!("ffi-all-shares-sync-{}", std::process::id());
    let local = dir.path().join("local");
    runtime::block_on(async {
        let saved = core
            .add_connection(draft(&samba.settings, &samba.password))
            .await?;
        let place = core.add_location(top(saved.id)).await?;
        let device = core
            .add_location(device_draft("Local", &local, true))
            .await?
            .id;

        // The top of the server is not a folder a sync can have.
        let refused = core
            .add_sync(new_sync_draft(
                "Bad".into(),
                place.id,
                vec![device],
                SyncMode::TwoWay,
            ))
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "sync.side.all-shares");
        let refused = core
            .check_sync_folders(device, vec![place.id], None)
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "sync.side.all-shares");

        // A folder of a share is. It is tested by itself: what it can do
        // is its share's answer, with free space, which the top has not.
        let hub_path = format!("{}/{work}/hub", samba.share);
        let hub = core
            .add_sync_folder(place.id, hub_path.clone(), true)
            .await?;
        let abilities = hub.abilities.clone().expect("a share's folder is probed");
        assert!(
            abilities.has(StoreAbility::Usage) && abilities.has(StoreAbility::StableIds),
            "{abilities:?}"
        );
        for (name, bytes) in [("a.txt", "one"), ("docs/b.txt", "two")] {
            core.write_small(
                place.id,
                format!("{hub_path}/{name}"),
                bytes.as_bytes().to_vec(),
                true,
            )
            .await?;
        }

        let made = core
            .add_sync(new_sync_draft(
                "Share".into(),
                hub.id,
                vec![device],
                SyncMode::TwoWay,
            ))
            .await?;
        let sync = made.sync.sync.id;
        let first = run(&core, sync).await;
        assert_eq!(first.run.result, Some(RunResult::Done), "{first:?}");
        assert_eq!(std::fs::read(local.join("a.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(local.join("docs/b.txt")).unwrap(), b"two");

        // A rename on the server, made through the top of the server, is
        // followed: one rename on the device, nothing copied, nothing
        // removed. This is the file's identity at work, the same one a
        // connection to the one share gives.
        core.rename(
            place.id,
            format!("{hub_path}/a.txt"),
            format!("{hub_path}/renamed.txt"),
        )
        .await?;
        let second = run(&core, sync).await;
        let summary = &second.pairs[0].summary;
        eprintln!("--- all shares, sync after a rename: {summary:?}");
        assert_eq!(second.run.result, Some(RunResult::Done), "{second:?}");
        assert_eq!(
            (
                summary.renames,
                summary.copy_to_target,
                summary.copy_to_hub,
                summary.removes_on_target,
                summary.removes_on_hub
            ),
            (1, 0, 0, 0, 0),
            "{summary:?}"
        );
        assert_eq!(names(&local), ["docs", "renamed.txt"]);
        assert_eq!(std::fs::read(local.join("renamed.txt")).unwrap(), b"one");

        // And back the other way: a file made on the device arrives in
        // the share, seen from the top of the server.
        std::fs::write(local.join("new.txt"), b"three").unwrap();
        let third = run(&core, sync).await;
        assert_eq!(third.run.result, Some(RunResult::Done), "{third:?}");
        assert_eq!(
            core.read_range(place.id, format!("{hub_path}/new.txt"), 0, 10)
                .await?,
            b"three"
        );
        let settled = run(&core, sync).await;
        assert_eq!(settled.pairs[0].summary.changes, 0, "{settled:?}");

        // While the sync uses the connection, its shares cannot be
        // changed: every path on it would come to mean something else.
        let mut one = samba.settings.clone();
        one.share = samba.share.clone();
        let refused = core
            .update_connection(saved.id, draft(&one, &samba.password))
            .await
            .unwrap_err();
        assert_eq!(refused.detail().code, "connection.smb.share.in-use");
        // Anything else about it can.
        let mut renamed = draft(&samba.settings, &samba.password);
        renamed.name = "Server, renamed".into();
        core.update_connection(saved.id, renamed).await?;
        assert_eq!(run(&core, sync).await.pairs[0].summary.changes, 0);

        // With the sync gone the change is made, and the same location
        // is then the one share: its top holds that share's files.
        core.remove_sync(sync, true).await?;
        core.update_connection(saved.id, draft(&one, &samba.password))
            .await?;
        let listed = core
            .list(place.id, String::new(), ListRequest::default())
            .await?;
        assert!(listed.entries.iter().any(|entry| entry.name == work));
        assert!(listed.entries.iter().all(|entry| !entry.share));
        core.delete(place.id, work, true)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}
