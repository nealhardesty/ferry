//! A side that comes to lead elsewhere, through the boundary: simulated
//! servers behind real connections, and folders of this device.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ferry_store::backend::sim::{Fault, Op, SimStore};
use ferry_store::{Ability, RelPath, Timestamp};

use super::*;
use crate::background::{DueRequest, WakeKind};
use crate::connections::{
    ConnectionDraft, DriveSettings, S3Settings, SmbSettings, SmbSignIn, WebDavSettings,
};
use crate::core::Core;
use crate::core::testing::{device_draft, started};
use crate::locations::LocationDraft;
use crate::ops::{ClashPolicy, TransferState};
use crate::ssh::{SshSettings, SshSignIn};
use crate::sync_runs::{RunOutcome, RunResult, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};
use crate::vaults::{VaultCipher, VaultCreateRequest};
use crate::working::SaveMode;

/// Enough files that two missing ones are well under the limit of a sync
/// (SPEC §6.9): no other guard would stop the run.
const FILES: usize = 20;
/// What an older copy of the folder does not have yet.
const LATER: [&str; 2] = ["file-18.txt", "file-19.txt"];

fn block_on(work: impl Future<Output = ()>) {
    crate::runtime::block_on(async {
        work.await;
        Ok(())
    })
    .unwrap();
}

/// A core started from inside an asynchronous test.
fn begun() -> (Arc<Core>, tempfile::TempDir) {
    std::thread::spawn(started).join().unwrap()
}

fn at(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A server whose store gives no stable IDs, so that nothing but the change
/// itself can say that the folder is another one.
fn server() -> SimStore {
    let server = SimStore::new();
    server.set_ability(Ability::StableIds, false);
    server
}

fn filled() -> SimStore {
    let server = server();
    for n in 0..FILES {
        server
            .put_at(
                &at(&format!("file-{n:02}.txt")),
                format!("number {n}"),
                Timestamp::from_millis(1_700_000_000_000 + n as i64 * 60_000),
            )
            .unwrap();
    }
    server
}

/// Another server with an older copy of the same folder, and a file of its
/// own. The times are the same, as a backup keeps them.
fn older(of: &SimStore) -> SimStore {
    let older = of.fork();
    for path in LATER {
        assert!(older.remove(&at(path)));
    }
    older.put(&at("only-there.txt"), "only there").unwrap();
    older
}

fn on_disk(root: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.path().is_file())
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                std::fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

fn on_server(server: &SimStore) -> BTreeMap<String, Vec<u8>> {
    server
        .files()
        .into_iter()
        .map(|(path, bytes)| (path, bytes.to_vec()))
        .collect()
}

fn draft(settings: ConnectionSettings) -> ConnectionDraft {
    ConnectionDraft {
        name: "Server".into(),
        settings,
        secret: None,
        account_id: None,
    }
}

fn webdav(url: &str) -> ConnectionDraft {
    draft(ConnectionSettings::WebDav {
        webdav: WebDavSettings {
            url: url.into(),
            user: Some("me".into()),
            pinned_certificate: None,
        },
    })
}

async fn on_connection(core: &Core, draft: ConnectionDraft, server: &SimStore) -> (i64, i64) {
    let connection = core.add_connection(draft).await.unwrap().id;
    let location = core
        .add_location(LocationDraft {
            name: format!("Folder {connection}"),
            connection_id: Some(connection),
            path: String::new(),
            bookmark: None,
            create_folder: false,
            probe: false,
        })
        .await
        .unwrap()
        .id;
    answers(core, location, server);
    (connection, location)
}

/// From now on `server` is what the location's connection reaches.
fn answers(core: &Core, location: i64, server: &SimStore) {
    core.shared
        .registry
        .stand_in(location, Arc::new(server.clone()));
}

async fn folder(core: &Core, path: &Path) -> i64 {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    core.add_location(device_draft(&name, path, true))
        .await
        .unwrap()
        .id
}

async fn start(core: &Core, sync: i64, trigger: RunTrigger) -> RunOutcome {
    core.start_sync(sync, trigger)
        .unwrap()
        .wait()
        .await
        .unwrap()
}

/// Runs to the end with everything approved.
async fn run(core: &Core, sync: i64) -> RunOutcome {
    let done = core
        .start_sync_approved(sync, RunTrigger::Manual)
        .unwrap()
        .wait()
        .await
        .unwrap();
    assert!(
        matches!(
            done.run.result,
            Some(RunResult::Done | RunResult::DoneWithIssues)
        ),
        "{done:?}"
    );
    done
}

/// Everything that starts a run without a person looking, several times.
async fn tries_by_itself(core: &Core, sync: i64) {
    for _ in 0..3 {
        for trigger in [RunTrigger::OnChange, RunTrigger::Scheduled] {
            start(core, sync, trigger).await;
        }
        for sync_id in [None, Some(sync)] {
            core.run_due_until(DueRequest {
                wake: WakeKind::Timer,
                deadline_ms: None,
                sync_id,
                in_background: false,
            })
            .unwrap()
            .wait()
            .await
            .unwrap();
        }
    }
}

/// That the sync waits for a person, whoever starts it.
async fn asks(core: &Core, sync: i64, why: &str) {
    tries_by_itself(core, sync).await;
    let asked = start(core, sync, RunTrigger::Manual).await;
    assert!(asked.needs_approval, "{why}: {asked:?}");
    assert!(
        core.pending_approval(sync).await.unwrap().is_some(),
        "{why}"
    );
}

fn remembers(core: &Core, sync: i64) -> Vec<bool> {
    core.shared
        .db
        .pairs(SyncId(sync))
        .unwrap()
        .iter()
        .map(|pair| pair.snapshot_since.is_some())
        .collect()
}

fn smb() -> SmbSettings {
    SmbSettings {
        host: "nas.local".into(),
        away_host: None,
        port: 445,
        share: "media".into(),
        user: Some("me".into()),
        domain: None,
        sign_in: SmbSignIn::Account,
    }
}

fn s3() -> S3Settings {
    S3Settings {
        endpoint: Some("https://s3.example".into()),
        region: None,
        bucket: "files".into(),
        prefix: Some("mine".into()),
        access_key_id: "KEY".into(),
        virtual_host_style: false,
    }
}

fn ssh() -> SshSettings {
    SshSettings {
        host: "box.local".into(),
        away_host: None,
        port: 22,
        user: "me".into(),
        sign_in: SshSignIn::Password,
        public_key: None,
        host_key: None,
        folder: None,
        terminal: crate::ssh::SshTerminal::Automatic,
        files: None,
    }
}

type Change = (&'static str, ConnectionSettings, ConnectionSettings);

fn smb_change(why: &'static str, change: impl FnOnce(&mut SmbSettings)) -> Change {
    let mut after = smb();
    change(&mut after);
    (
        why,
        ConnectionSettings::Smb { smb: smb() },
        ConnectionSettings::Smb { smb: after },
    )
}

fn s3_change(why: &'static str, change: impl FnOnce(&mut S3Settings)) -> Change {
    let mut after = s3();
    change(&mut after);
    (
        why,
        ConnectionSettings::S3 { s3: s3() },
        ConnectionSettings::S3 { s3: after },
    )
}

fn ssh_change(why: &'static str, change: impl FnOnce(&mut SshSettings)) -> Change {
    let mut after = ssh();
    change(&mut after);
    (
        why,
        ConnectionSettings::Ssh { ssh: ssh() },
        ConnectionSettings::Ssh { ssh: after },
    )
}

fn dav_change(why: &'static str, change: impl FnOnce(&mut WebDavSettings)) -> Change {
    let before = WebDavSettings {
        url: "https://cloud.example/files/me".into(),
        user: Some("me".into()),
        pinned_certificate: None,
    };
    let mut after = before.clone();
    change(&mut after);
    (
        why,
        ConnectionSettings::WebDav { webdav: before },
        ConnectionSettings::WebDav { webdav: after },
    )
}

/// Every setting that decides which files a connection reaches.
fn that_lead_elsewhere() -> Vec<Change> {
    vec![
        smb_change("smb address", |s| s.host = "other.local".into()),
        smb_change("smb away address", |s| {
            s.away_host = Some("nas.ts.net".into())
        }),
        smb_change("smb port", |s| s.port = 1445),
        smb_change("smb user", |s| s.user = Some("you".into())),
        smb_change("smb domain", |s| s.domain = Some("WORK".into())),
        smb_change("smb guest", |s| s.sign_in = SmbSignIn::Guest),
        s3_change("s3 endpoint", |s| s.endpoint = None),
        s3_change("s3 region", |s| s.region = Some("eu-west-1".into())),
        s3_change("s3 bucket", |s| s.bucket = "others".into()),
        s3_change("s3 prefix", |s| s.prefix = None),
        s3_change("s3 key", |s| s.access_key_id = "OTHER".into()),
        dav_change("webdav server", |s| {
            s.url = "https://other.example/files/me".into();
        }),
        dav_change("webdav port", |s| {
            s.url = "https://cloud.example:8443/files/me".into();
        }),
        dav_change("webdav folder", |s| {
            s.url = "https://cloud.example/files/Me".into();
        }),
        dav_change("webdav user", |s| s.user = Some("you".into())),
        (
            "drive folder",
            ConnectionSettings::GoogleDrive {
                drive: DriveSettings::default(),
            },
            ConnectionSettings::GoogleDrive {
                drive: DriveSettings {
                    root_folder_id: Some("another".into()),
                },
            },
        ),
        ssh_change("ssh address", |s| s.host = "other.local".into()),
        ssh_change("ssh away address", |s| {
            s.away_host = Some("box.ts.net".into())
        }),
        ssh_change("ssh port", |s| s.port = 2222),
        ssh_change("ssh user", |s| s.user = "you".into()),
    ]
}

/// Every other setting, and the same place written another way.
fn that_stay() -> Vec<Change> {
    vec![
        smb_change("smb nothing", |_| {}),
        smb_change("smb same address", |s| s.host = " NAS.local. ".into()),
        s3_change("s3 address style", |s| s.virtual_host_style = true),
        s3_change("s3 default region", |s| s.region = Some("us-east-1".into())),
        s3_change("s3 same prefix", |s| s.prefix = Some("/mine/".into())),
        dav_change("webdav certificate", |s| {
            s.pinned_certificate = Some("ab".repeat(32));
        }),
        dav_change("webdav same address", |s| {
            s.url = "HTTPS://Cloud.Example/files/me/".into();
        }),
        ssh_change("ssh accepted key", |s| {
            s.host_key = Some("ssh-ed25519 AAAAsynthetic".into());
        }),
        ssh_change("ssh signs in with a key", |s| {
            s.sign_in = SshSignIn::Key;
            s.public_key = Some("ssh-ed25519 AAAAsynthetic".into());
        }),
        ssh_change("ssh terminal", |s| {
            s.terminal = crate::ssh::SshTerminal::Plain
        }),
    ]
}

/// A sync that has run, between a folder of this device and a server.
struct Rig {
    core: Arc<Core>,
    _dir: tempfile::TempDir,
    here: PathBuf,
    there: SimStore,
    connection: i64,
    location: i64,
    sync: i64,
}

async fn rig(settings: ConnectionSettings, mode: SyncMode, server_first: bool) -> Rig {
    let (core, dir) = begun();
    let here = dir.path().join("here");
    let there = if server_first { filled() } else { server() };
    let device = folder(&core, &here).await;
    if !server_first {
        for (path, bytes) in on_server(&filled()) {
            std::fs::write(here.join(path), bytes).unwrap();
        }
    }
    let (connection, location) = on_connection(&core, draft(settings), &there).await;
    let (first, second) = if server_first {
        (location, device)
    } else {
        (device, location)
    };
    let sync = core
        .add_sync(new_sync_draft("Notes".into(), first, vec![second], mode))
        .await
        .unwrap()
        .sync
        .sync
        .id;
    run(&core, sync).await;
    assert_eq!(on_disk(&here).len(), FILES);
    assert_eq!(on_server(&there).len(), FILES);
    // Settled: a run finds nothing to do and asks nothing.
    let quiet = start(&core, sync, RunTrigger::Manual).await;
    assert!(!quiet.needs_approval, "{quiet:?}");
    Rig {
        core,
        _dir: dir,
        here,
        there,
        connection,
        location,
        sync,
    }
}

impl Rig {
    /// What the connection reaches from now on, kept to look at later.
    fn elsewhere(&self) -> SimStore {
        let older = older(&self.there);
        answers(&self.core, self.location, &older);
        older
    }
}

/// SPEC §7, P1. The connection of a sync that has run is changed to lead to
/// an older copy of the folder. What the older copy does not have was never
/// deleted by anyone: it stays, on every side, in every mode, whichever side
/// the server is, however often an unattended run tries, until a person has
/// seen the plan. After that too: it is a first run.
#[test]
fn nothing_is_lost_when_a_connection_is_changed_to_lead_elsewhere() {
    block_on(async {
        for (n, (why, before, after)) in that_lead_elsewhere().into_iter().enumerate() {
            // Which setting it was and how the sync is made have nothing to
            // do with each other: every arrangement is tried with one.
            let arrangements = [
                (SyncMode::TwoWay, false),
                (SyncMode::TwoWay, true),
                (SyncMode::Mirror, true),
                (SyncMode::Mirror, false),
                (SyncMode::AddOnly, true),
                (SyncMode::AddOnly, false),
            ];
            let tried = if n == 0 { arrangements.len() } else { 1 };
            for (mode, server_first) in arrangements.into_iter().take(tried) {
                let why = format!("{why}, {mode:?}, server first: {server_first}");
                let rig = rig(before.clone(), mode, server_first).await;
                let there = rig.elsewhere();
                let (here_then, there_then) = (on_disk(&rig.here), on_server(&there));
                rig.core
                    .update_connection(rig.connection, draft(after.clone()))
                    .await
                    .unwrap();
                asks(&rig.core, rig.sync, &why).await;
                assert_eq!(on_disk(&rig.here), here_then, "{why}");
                assert_eq!(on_server(&there), there_then, "{why}");

                // Approved as a person does, from the plan that waits.
                let waiting = rig.core.pending_approval(rig.sync).await.unwrap().unwrap();
                let done = rig
                    .core
                    .approve_run(waiting.id)
                    .unwrap()
                    .wait()
                    .await
                    .unwrap();
                assert!(!done.needs_approval, "{why}: {done:?}");
                let (here_now, there_now) = (on_disk(&rig.here), on_server(&there));
                for path in here_then.keys() {
                    assert!(here_now.contains_key(path), "{why}: {path} is gone here");
                }
                for path in there_then.keys() {
                    assert!(there_now.contains_key(path), "{why}: {path} is gone there");
                }
                // And it is a sync like any other again.
                let quiet = start(&rig.core, rig.sync, RunTrigger::Scheduled).await;
                assert!(!quiet.needs_approval, "{why}: {quiet:?}");
            }
        }
    });
}

#[test]
fn a_change_that_cannot_lead_elsewhere_asks_nothing() {
    block_on(async {
        for (why, before, after) in that_stay() {
            let (core, dir) = begun();
            let here = folder(&core, &dir.path().join("here")).await;
            let (connection, location) = on_connection(&core, draft(before), &filled()).await;
            let sync = core
                .add_sync(new_sync_draft(
                    "Notes".into(),
                    here,
                    vec![location],
                    SyncMode::TwoWay,
                ))
                .await
                .unwrap()
                .sync
                .sync
                .id;
            run(&core, sync).await;
            let mut changed = draft(after);
            changed.name = "Another name".into();
            changed.secret = Some("another password".into());
            core.update_connection(connection, changed).await.unwrap();
            assert_eq!(remembers(&core, sync), [true], "{why}");
            let after = start(&core, sync, RunTrigger::Scheduled).await;
            assert!(!after.needs_approval, "{why}: {after:?}");
            assert_eq!(after.run.result, Some(RunResult::Done), "{why}: {after:?}");
        }
    });
}

#[test]
fn a_connection_given_another_account_leads_elsewhere() {
    let (core, _dir) = started();
    let mut ids = Vec::new();
    for name in ["A", "B"] {
        let spec = ferry_db::AccountSpec {
            kind: ferry_db::AccountKind::Google,
            display_name: name.into(),
            login: None,
            secret_ref: None,
            scopes: Vec::new(),
        };
        ids.push(core.shared.db.create_account(&spec, 1).unwrap().id.0);
    }
    let with = |account: Option<i64>| {
        let mut draft = draft(ConnectionSettings::GoogleDrive {
            drive: DriveSettings::default(),
        });
        draft.account_id = account;
        draft
    };
    let id = crate::runtime::block_on(core.add_connection(with(Some(ids[0]))))
        .unwrap()
        .id;
    let saved = core
        .shared
        .db
        .connection(ferry_db::ConnectionId(id))
        .unwrap();
    assert!(!leads_elsewhere(&saved, &with(Some(ids[0]))));
    assert!(leads_elsewhere(&saved, &with(Some(ids[1]))));
    assert!(leads_elsewhere(&saved, &with(None)));
}

/// A sync with two other folders, one of them on the connection: that one
/// starts again, and the other keeps what it knows.
#[test]
fn nothing_is_lost_when_one_of_several_folders_leads_elsewhere() {
    let (core, dir) = started();
    block_on(async {
        let here = dir.path().join("here");
        let second = dir.path().join("second");
        let first = folder(&core, &here).await;
        let beside = folder(&core, &second).await;
        let there = filled();
        let (connection, location) =
            on_connection(&core, webdav("https://a.example/"), &there).await;
        let sync = core
            .add_sync(new_sync_draft(
                "Notes".into(),
                first,
                vec![beside, location],
                SyncMode::TwoWay,
            ))
            .await
            .unwrap()
            .sync
            .sync
            .id;
        run(&core, sync).await;
        run(&core, sync).await;
        assert_eq!(on_disk(&second).len(), FILES);

        let older = older(&there);
        answers(&core, location, &older);
        core.update_connection(connection, webdav("https://b.example/"))
            .await
            .unwrap();
        assert_eq!(remembers(&core, sync), [true, false]);
        asks(&core, sync, "one of two").await;
        run(&core, sync).await;
        run(&core, sync).await;
        for files in [on_disk(&here), on_disk(&second), on_server(&older)] {
            assert_eq!(files.len(), FILES + 1, "{files:?}");
        }
    });
}

/// A vault is where its storage is. Unlocked, it would go on reading and
/// writing at the old server.
#[test]
fn nothing_is_lost_when_the_server_of_a_vault_leads_elsewhere() {
    let (core, dir) = started();
    block_on(async {
        let here = dir.path().join("here");
        let device = folder(&core, &here).await;
        let there = server();
        let (connection, storage) =
            on_connection(&core, webdav("https://a.example/"), &there).await;
        let vault = core
            .create_vault_with_cost(
                VaultCreateRequest {
                    location_id: storage,
                    name: "Vault".into(),
                    password: "pw".into(),
                    cipher: VaultCipher::AesGcm,
                    keep_password: false,
                    unattended: false,
                    lock_after_secs: None,
                },
                1 << 10,
            )
            .await
            .unwrap();
        let inside = core
            .shared
            .inside_of(vault.vault.id)
            .unwrap()
            .expect("a vault has an inside");
        for (path, bytes) in on_server(&filled()) {
            if !LATER.contains(&path.as_str()) {
                std::fs::write(here.join(path), bytes).unwrap();
            }
        }
        let sync = core
            .add_sync(new_sync_draft(
                "Letters".into(),
                device,
                vec![inside],
                SyncMode::TwoWay,
            ))
            .await
            .unwrap()
            .sync
            .sync
            .id;
        run(&core, sync).await;
        let older = there.fork();
        for path in LATER {
            std::fs::write(here.join(path), path).unwrap();
        }
        run(&core, sync).await;
        let then = on_disk(&here);
        assert_eq!(then.len(), FILES);

        answers(&core, storage, &older);
        core.update_connection(connection, webdav("https://b.example/"))
            .await
            .unwrap();
        assert!(!core.vault(vault.vault.id).await.unwrap().unlocked);
        assert_eq!(remembers(&core, sync), [false]);
        tries_by_itself(&core, sync).await;
        core.unlock_vault(vault.vault.id, Some("pw".into()), false)
            .await
            .unwrap();
        asks(&core, sync, "a vault").await;
        assert_eq!(on_disk(&here), then);
        let calls = there.calls();
        run(&core, sync).await;
        assert_eq!(on_disk(&here), then);
        assert_eq!(there.calls(), calls, "the old server is not used any more");
    });
}

/// A run that began at the old address, a first one, is ended before the
/// change is made, and nothing it learned is written after it.
#[test]
fn nothing_is_lost_when_a_run_is_under_way_as_its_connection_changes() {
    let (core, dir) = started();
    block_on(async {
        let here = dir.path().join("here");
        let device = folder(&core, &here).await;
        let there = filled();
        let (connection, location) =
            on_connection(&core, webdav("https://a.example/"), &there).await;
        let sync = core
            .add_sync(new_sync_draft(
                "Notes".into(),
                device,
                vec![location],
                SyncMode::TwoWay,
            ))
            .await
            .unwrap()
            .sync
            .sync
            .id;
        for (n, delay) in [0_u64, 20, 60, 150, 400].into_iter().enumerate() {
            there.set_latency(Duration::from_millis(10));
            core.reset_sync(sync).await.unwrap();
            let under_way = core.start_sync_approved(sync, RunTrigger::Manual).unwrap();
            tokio::time::sleep(Duration::from_millis(delay)).await;
            answers(&core, location, &older(&there));
            core.update_connection(connection, webdav(&format!("https://b{n}.example/")))
                .await
                .unwrap();
            assert!(under_way.is_finished() || !core.shared.is_running(sync));
            assert_eq!(remembers(&core, sync), [false], "after {delay} ms");
            there.set_latency(Duration::ZERO);
            let then = on_disk(&here);
            asks(&core, sync, "a run under way").await;
            assert_eq!(on_disk(&here), then);
            assert_eq!(remembers(&core, sync), [false]);
            answers(&core, location, &there);
        }
    });
}

/// The change waits for the run, the next run waits for the change, and what
/// was approved for the old place is not taken for an approval of the new.
#[test]
fn a_run_approved_before_the_change_asks_again_after_it() {
    block_on(async {
        let webdav_settings = webdav("https://a.example/").settings;
        let rig = rig(webdav_settings, SyncMode::TwoWay, false).await;
        let there = rig.elsewhere();
        let then = on_disk(&rig.here);

        // As a run does: nothing changes while it is under way.
        let entered = rig.core.shared.syncs.gates.enter(rig.sync).await;
        let change = tokio::spawn({
            let (core, id) = (Arc::clone(&rig.core), rig.connection);
            async move {
                core.update_connection(id, webdav("https://b.example/"))
                    .await
            }
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!change.is_finished());
        assert_eq!(remembers(&rig.core, rig.sync), [true]);
        // Approved now, and next in line behind the change.
        let approved = rig
            .core
            .start_sync_approved(rig.sync, RunTrigger::Manual)
            .unwrap();
        drop(entered);
        change.await.unwrap().unwrap();
        let outcome = approved.wait().await.unwrap();
        assert!(outcome.needs_approval, "{outcome:?}");
        assert_eq!(on_disk(&rig.here), then);
        assert_eq!(on_server(&there).len(), FILES - 1);
    });
}

/// A plan that waits for approval was made for the old place. It cannot be
/// approved any more.
#[test]
fn a_plan_that_waited_is_gone_with_the_place_it_was_made_for() {
    block_on(async {
        let settings = webdav("https://a.example/").settings;
        let rig = rig(settings, SyncMode::TwoWay, false).await;
        rig.core.reset_sync(rig.sync).await.unwrap();
        let asked = start(&rig.core, rig.sync, RunTrigger::Manual).await;
        assert!(asked.needs_approval);
        rig.core
            .update_connection(rig.connection, webdav("https://b.example/"))
            .await
            .unwrap();
        let refused = rig.core.approve_run(asked.run.id).unwrap_err();
        assert_eq!(refused.detail().code, "sync.not_stopped");
    });
}

/// SPEC §6.19: a folder of this device is known by its ID. One with none is
/// known by its path alone.
#[test]
fn nothing_is_lost_when_a_folder_of_this_device_is_given_another_path() {
    for known_by_id in [true, false] {
        let (core, dir) = started();
        block_on(async {
            let (here, there) = (dir.path().join("here"), dir.path().join("there"));
            let moved = dir.path().join("moved");
            let (first, second) = (folder(&core, &here).await, folder(&core, &there).await);
            for (path, bytes) in on_server(&filled()) {
                std::fs::write(here.join(path), bytes).unwrap();
            }
            let sync = core
                .add_sync(new_sync_draft(
                    "Notes".into(),
                    first,
                    vec![second],
                    SyncMode::TwoWay,
                ))
                .await
                .unwrap()
                .sync
                .sync
                .id;
            run(&core, sync).await;
            let db = &core.shared.db;
            let pair = db.pairs(SyncId(sync)).unwrap().remove(0);
            if known_by_id && pair.target_marker.is_none() {
                // Only APFS gives a folder an ID here.
                return;
            }
            if known_by_id {
                // The same folder at another path asks nothing.
                std::fs::rename(&there, &moved).unwrap();
                core.update_location_bookmark(second, None, Some(moved.display().to_string()))
                    .await
                    .unwrap();
                let quiet = start(&core, sync, RunTrigger::Scheduled).await;
                assert!(!quiet.needs_approval, "{quiet:?}");
            } else {
                db.establish_snapshot(pair.id, None, None, 1).unwrap();
                std::fs::rename(&there, &moved).unwrap();
            }
            // An older copy, with the times the files had.
            let copy = dir.path().join("copy");
            std::fs::create_dir(&copy).unwrap();
            for name in on_disk(&moved).keys() {
                if LATER.contains(&name.as_str()) {
                    continue;
                }
                let time = std::fs::metadata(moved.join(name))
                    .unwrap()
                    .modified()
                    .unwrap();
                std::fs::copy(moved.join(name), copy.join(name)).unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(copy.join(name))
                    .unwrap()
                    .set_modified(time)
                    .unwrap();
            }
            core.update_location_bookmark(second, None, Some(copy.display().to_string()))
                .await
                .unwrap();
            asks(&core, sync, "another path").await;
            assert_eq!(on_disk(&here).len(), FILES, "by ID: {known_by_id}");
            run(&core, sync).await;
            assert_eq!(on_disk(&here).len(), FILES);
            assert_eq!(on_disk(&copy).len(), FILES);
        });
    }
}

/// The first folder of a sync is changed while its first run is at work in
/// the old one: what the run learned is not written for the new one.
#[test]
fn nothing_is_lost_when_the_first_folder_changes_under_a_run() {
    let (core, dir) = started();
    block_on(async {
        let here = dir.path().join("here");
        let device = folder(&core, &here).await;
        let there = filled();
        let (_, one) = on_connection(&core, webdav("https://a.example/"), &there).await;
        let (_, other) = on_connection(&core, webdav("https://b.example/"), &older(&there)).await;
        let with = |first| new_sync_draft("Notes".into(), first, vec![device], SyncMode::TwoWay);
        let sync = core.add_sync(with(one)).await.unwrap().sync.sync.id;
        for delay in [0_u64, 30, 100, 300] {
            core.update_sync(sync, with(one)).await.unwrap();
            core.reset_sync(sync).await.unwrap();
            there.set_latency(Duration::from_millis(10));
            let _under_way = core.start_sync_approved(sync, RunTrigger::Manual).unwrap();
            tokio::time::sleep(Duration::from_millis(delay)).await;
            core.update_sync(sync, with(other)).await.unwrap();
            there.set_latency(Duration::ZERO);
            assert!(!core.shared.is_running(sync));
            assert_eq!(remembers(&core, sync), [false], "after {delay} ms");
        }
    });
}

/// Waits until a transfer neither waits nor runs.
async fn ended(core: &Core, id: i64) -> crate::ops::TransferRecord {
    for _ in 0..2_000 {
        let now = core.transfer(id).await.unwrap();
        if !matches!(now.state, TransferState::Queued | TransferState::Running) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("transfer {id} did not end");
}

/// A deletion that failed at the old address names files of the old place.
/// For every setting that leads elsewhere, and every backend.
#[test]
fn a_failed_deletion_is_not_resumed_where_the_connection_leads_now() {
    block_on(async {
        for (why, before, after) in that_lead_elsewhere() {
            let (core, _dir) = begun();
            let there = filled();
            let (connection, location) = on_connection(&core, draft(before), &there).await;
            there.inject(Fault::fail(ferry_store::Error::permission("refused")).on(Op::Delete));
            let paths = vec!["file-01.txt".to_owned()];
            let job = core.queue_delete(location, paths).unwrap().id;
            assert!(ended(&core, job).await.can_resume, "{why}");

            let other = there.fork();
            other.clear_faults();
            answers(&core, location, &other);
            core.update_connection(connection, draft(after))
                .await
                .unwrap();
            let now = core.transfer(job).await.unwrap();
            assert!(!now.can_resume, "{why}: {now:?}");
            assert_eq!(now.error_code.as_deref(), Some("led_elsewhere"), "{why}");
            core.resume_transfer(job).unwrap_err();
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert_eq!(on_server(&other).len(), FILES, "{why}");
        }
    });
}

/// What cannot lead elsewhere ends nothing.
#[test]
fn a_transfer_goes_on_when_only_the_name_of_its_connection_changes() {
    block_on(async {
        let (core, dir) = begun();
        let here = dir.path().join("here");
        let device = folder(&core, &here).await;
        let there = filled();
        let (connection, location) =
            on_connection(&core, webdav("https://a.example/"), &there).await;
        there.set_latency(Duration::from_millis(20));
        let paths = (0..FILES).map(|n| format!("file-{n:02}.txt")).collect();
        let job = core
            .queue_copy(location, paths, device, String::new(), ClashPolicy::Ask)
            .unwrap()
            .id;
        let mut renamed = webdav("https://a.example/");
        renamed.name = "Another name".into();
        answers(&core, location, &there);
        core.update_connection(connection, renamed).await.unwrap();
        assert_eq!(ended(&core, job).await.state, TransferState::Done);
        assert_eq!(on_disk(&here).len(), FILES);
    });
}

/// A move under way, and a deletion waiting behind others, as the address
/// changes: neither reads, writes or deletes anything after it.
#[test]
fn transfers_under_way_end_as_their_connection_changes() {
    block_on(async {
        let (core, dir) = begun();
        let here = dir.path().join("here");
        let device = folder(&core, &here).await;
        for delay in [0_u64, 30, 120] {
            let there = filled();
            let (connection, location) =
                on_connection(&core, webdav("https://a.example/"), &there).await;
            there.set_latency(Duration::from_millis(10));
            let to = format!("after {delay}");
            let all = || (0..FILES).map(|n| format!("file-{n:02}.txt")).collect();
            let moving = core
                .queue_move(location, all(), device, to, ClashPolicy::Ask)
                .unwrap()
                .id;
            let mut jobs = vec![moving];
            for _ in 0..3 {
                jobs.push(
                    core.queue_delete(location, vec!["file-19.txt".into()])
                        .unwrap()
                        .id,
                );
            }
            tokio::time::sleep(Duration::from_millis(delay)).await;
            core.update_connection(connection, webdav("https://b.example/"))
                .await
                .unwrap();
            // The same server answers at the new address: until the change
            // the jobs may work there, and from here on nothing may.
            let (then, calls) = (on_server(&there), there.calls());
            for job in jobs {
                ended(&core, job).await;
                let _ = core.resume_transfer(job);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(on_server(&there), then, "after {delay} ms");
            assert_eq!(there.calls(), calls, "after {delay} ms");
        }
    });
}

/// A folder of this device that is found at another path.
#[test]
fn a_failed_deletion_is_not_resumed_in_another_folder() {
    block_on(async {
        let (core, dir) = begun();
        let (here, other) = (dir.path().join("here"), dir.path().join("other"));
        let device = folder(&core, &here).await;
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("a"), "a").unwrap();
        let delete = ferry_db::NewTransfer::new(
            ferry_db::TransferKind::Delete,
            ferry_db::LocationId(device),
            vec!["a".into()],
        );
        let db = &core.shared.db;
        let job = db.enqueue_transfer(&delete, 1).unwrap().id;
        db.fail_transfer(job, "unreachable", None, 2).unwrap();
        let job = job.0;
        let failed = core.transfer(job).await.unwrap();
        core.update_location_bookmark(device, None, Some(other.to_string_lossy().into_owned()))
            .await
            .unwrap();
        assert!(failed.can_resume, "{failed:?}");
        core.resume_transfer(job).unwrap_err();
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(other.join("a").exists());
    });
}

/// A text in the editor was read at the old place. The file of that name at
/// the new one may be the same in size, time and tag, and is another file
/// all the same: a save asks.
#[test]
fn a_text_from_the_old_place_is_not_saved_over_a_file_of_the_new() {
    block_on(async {
        let (core, dir) = begun();
        let there = filled();
        let (connection, location) =
            on_connection(&core, webdav("https://a.example/"), &there).await;
        let path = || "file-01.txt".to_owned();
        let text = || b"my own words".to_vec();
        let mode = SaveMode::IfUnchanged;
        let copy = core.open_file(location, path()).unwrap();
        let copy = copy.wait().await.unwrap();
        let support = dir.path().join("Library/Application Support");
        assert!(Path::new(&copy.local_path).starts_with(support));
        let read = core.read_small(location, path()).await.unwrap().version;
        let number = core.location(location).await.unwrap().place_number;
        assert_eq!(
            (read.place, copy.opened.place),
            (Some(number), Some(number))
        );

        answers(&core, location, &there);
        core.update_connection(connection, webdav("https://b.example/"))
            .await
            .unwrap();
        let now = core.location(location).await.unwrap().place_number;
        assert_eq!(now, number + 1);
        let then = on_server(&there);
        std::fs::write(&copy.local_path, "my own words").unwrap();
        let whole = core.save_working_copy(copy.id, mode).await.unwrap();
        let small = core
            .save_small(location, path(), text(), read.clone(), mode)
            .await
            .unwrap();
        assert!(whole.changed && small.changed);
        let stream = core
            .begin_save(location, path(), Some(read.clone()), mode, None)
            .await
            .unwrap();
        assert!(stream.changed());
        assert_eq!(on_server(&there), then);
        // Said by a person, and then it is known where it was saved.
        let saved = core
            .save_small(location, path(), text(), read, SaveMode::Overwrite)
            .await
            .unwrap();
        assert_eq!(saved.version.clone().unwrap().place, Some(now));
        let again = core
            .save_small(location, path(), text(), saved.version.unwrap(), mode)
            .await
            .unwrap();
        assert!(again.saved);
    });
}
