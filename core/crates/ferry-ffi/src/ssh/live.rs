//! A computer over SSH through the boundary, as the apps use it: the key,
//! the test, files and a terminal on one connection.
//!
//! Needs the test stores (`make stores-up`, then
//! `eval "$(scripts/stores/env.sh)"`) and skips loudly without them.

// A skipped test says so where the person running it will see.
#![allow(clippy::print_stderr)]

use std::time::Duration;

use super::*;
use crate::connections::{ConnectionDraft, ConnectionReport, ConnectionSettings, ConnectionState};
use crate::core::testing::started;
use crate::events::testing::Recorder;
use crate::files::ListRequest;
use crate::locations::LocationDraft;

const SIZE: TerminalSize = TerminalSize {
    columns: 90,
    rows: 30,
};

/// The settings for one of the containers, its key accepted, and the
/// password.
fn computer(test: &str, port: &str) -> Option<(SshSettings, String)> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let found = (|| {
        Some((
            var("FERRY_TEST_SSH_HOST")?,
            var(port)?.parse().ok()?,
            var("FERRY_TEST_SSH_USER")?,
            var("FERRY_TEST_SSH_PASSWORD")?,
        ))
    })();
    let Some((host, port, user, password)) = found else {
        eprintln!(
            "SKIPPED {test}: the SSH test stores are not set up. Run `make stores-up` and \
             `eval \"$(scripts/stores/env.sh)\"` (FERRY_TEST_SSH_HOST, {port}, _USER, _PASSWORD)."
        );
        return None;
    };
    let key = runtime::block_on(ssh_host_key(host.clone(), port)).unwrap();
    assert_eq!(ssh_fingerprint(key.key.clone()), Some(key.fingerprint));
    let settings = SshSettings {
        host,
        away_host: None,
        port,
        user,
        sign_in: SshSignIn::Password,
        public_key: None,
        host_key: Some(key.key),
        folder: None,
        mosh: false,
    };
    Some((settings, password))
}

fn draft(ssh: &SshSettings, secret: &str) -> ConnectionDraft {
    ConnectionDraft {
        name: "Pi".into(),
        settings: ConnectionSettings::Ssh { ssh: ssh.clone() },
        secret: Some(secret.to_owned()),
        account_id: None,
    }
}

fn location(connection_id: i64, path: &str) -> LocationDraft {
    LocationDraft {
        name: format!("{connection_id} {path}"),
        connection_id: Some(connection_id),
        path: path.to_owned(),
        bookmark: None,
        create_folder: false,
        probe: true,
    }
}

/// Reads until `wanted` was shown.
async fn until(terminal: &TerminalSession, wanted: &str) -> String {
    let mut shown = String::new();
    let reading = async {
        while !shown.contains(wanted) {
            let Some(bytes) = terminal.next_output().await else {
                panic!("ended with {:?} before {wanted:?}", terminal.state());
            };
            shown.push_str(&String::from_utf8_lossy(&bytes));
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(20), reading).await;
    assert!(done.is_ok(), "{wanted:?} was never shown");
    shown
}

fn said(report: &ConnectionReport) -> String {
    format!("{report:?}")
}

#[test]
fn files_and_a_terminal_share_one_connection() {
    let Some((ssh, password)) = computer(
        "files_and_a_terminal_share_one_connection",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    let recorder = Arc::new(Recorder::default());
    let folder = format!("ffi it's {}", std::process::id());
    runtime::block_on(async {
        let _subscription = core.subscribe(recorder.clone())?;
        let tried = core
            .test_connection_draft(draft(&ssh, &password))?
            .wait()
            .await?;
        assert!(tried.ok, "{tried:?}");
        let labels: Vec<&str> = tried.lines.iter().map(|line| line.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Kind",
                "Address",
                "Computer's key",
                "Signed in as",
                "Terminal",
                "Listing"
            ]
        );
        assert!(!said(&tried).contains(&password));

        let saved = core.add_connection(draft(&ssh, &password)).await?;
        assert!(saved.backend_built);
        let top = core.add_location(location(saved.id, "")).await?;
        core.create_folder(top.id, folder.clone()).await?;
        let inside = core.add_location(location(saved.id, &folder)).await?;
        core.write_small(inside.id, "a.txt".into(), b"from ferry".to_vec(), true)
            .await?;
        let listed = core
            .list(top.id, String::new(), ListRequest::default())
            .await?;
        assert!(listed.entries.iter().any(|entry| entry.name == folder));

        let support = core.terminal_support(saved.id).await?;
        assert_eq!((support.shell, support.mosh), (true, false));
        let terminal = core
            .open_terminal(saved.id, Some(folder.clone()), SIZE)
            .await?;
        // Typed before it is open, and kept until then.
        terminal
            .send(b"cat a.txt; stty size; echo typed-$((40+2))\n".to_vec())
            .await?;
        let shown = until(&terminal, "typed-42").await;
        assert!(shown.contains("from ferry"), "{shown}");
        assert!(shown.contains("30 90"), "{shown}");
        assert_eq!(terminal.state(), TerminalState::Open);
        assert!(!terminal.over_mosh());
        terminal.resize(TerminalSize {
            columns: 44,
            rows: 11,
        });
        // The size and what is typed go separate ways to the computer.
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminal.send(b"stty size; exit 3\n".to_vec()).await?;
        until(&terminal, "11 44").await;
        while terminal.next_output().await.is_some() {}
        let ended = terminal.next_state(TerminalState::Open).await;
        assert_eq!(
            ended,
            TerminalState::Ended {
                exit_status: Some(3),
                error: None
            }
        );
        let server = core.shared.ssh_server_in_use(saved.id).unwrap();
        assert_eq!(server.connects(), 1);

        // Ended by the app, and by letting go of it.
        let terminal = core.open_terminal(saved.id, None, SIZE).await?;
        terminal.next_state(TerminalState::Connecting).await;
        terminal.end();
        let ended = terminal.next_state(TerminalState::Open).await;
        assert!(
            matches!(ended, TerminalState::Ended { error: None, .. }),
            "{ended:?}"
        );

        core.delete(top.id, folder.clone(), true)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
    let events = format!("{:?}", recorder.events());
    assert!(!events.contains(&password) && !events.contains("typed-"));
}

#[test]
fn a_refusal_is_said_once_and_a_good_test_forgives_it() {
    let Some((ssh, password)) = computer(
        "a_refusal_is_said_once_and_a_good_test_forgives_it",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    const WRONG: &str = "wrong-Synthetic-pw-7741";
    let (core, _dir) = started();
    runtime::block_on(async {
        let refused = core
            .test_connection_draft(draft(&ssh, WRONG))?
            .wait()
            .await?;
        assert!(!refused.ok);
        assert_eq!(refused.state, ConnectionState::NeedsSignIn, "{refused:?}");
        assert!(!said(&refused).contains(WRONG));

        let saved = core.add_connection(draft(&ssh, WRONG)).await?;
        let terminal = core.open_terminal(saved.id, None, SIZE).await?;
        assert_eq!(terminal.next_output().await, None);
        let TerminalState::Ended {
            error: Some(error), ..
        } = terminal.next_state(TerminalState::Connecting).await
        else {
            panic!("{:?}", terminal.state());
        };
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert!(!format!("{error:?}{error}").contains(WRONG));
        let now = core.connection(saved.id).await?;
        assert_eq!(now.state, ConnectionState::NeedsSignIn);

        // The right password, and everything works at once.
        core.update_connection(saved.id, draft(&ssh, &password))
            .await?;
        assert!(core.terminal_support(saved.id).await?.shell);

        // Another key than the accepted one stops everything.
        let mut changed = ssh.clone();
        changed.host_key = Some(ssh_make_key(String::new())?.public_key);
        let report = core
            .test_connection_draft(draft(&changed, &password))?
            .wait()
            .await?;
        assert_eq!(
            report.failure.unwrap().detail().code,
            "store.ssh.host-key.changed"
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn a_computer_for_files_only_has_no_terminal() {
    let Some((ssh, password)) = computer(
        "a_computer_for_files_only_has_no_terminal",
        "FERRY_TEST_SSH_FILES_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    runtime::block_on(async {
        let report = core
            .test_connection_draft(draft(&ssh, &password))?
            .wait()
            .await?;
        assert!(report.ok, "{report:?}");
        let saved = core.add_connection(draft(&ssh, &password)).await?;
        assert!(!core.terminal_support(saved.id).await?.shell);
        let terminal = core.open_terminal(saved.id, None, SIZE).await?;
        let ended = terminal.next_state(TerminalState::Connecting).await;
        let TerminalState::Ended {
            error: Some(error), ..
        } = ended
        else {
            panic!("{ended:?}");
        };
        assert_eq!(error.detail().code, "store.ssh.no-shell");
        // That it has none says nothing bad about the connection.
        assert_ne!(
            core.connection(saved.id).await?.state,
            ConnectionState::NeedsSignIn
        );
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Needs no server.
#[test]
fn where_paths_begin_stays_while_a_sync_uses_it() {
    let (core, dir) = started();
    let ssh = SshSettings {
        host: "127.0.0.1".into(),
        away_host: None,
        port: 1,
        user: "ann".into(),
        sign_in: SshSignIn::Password,
        public_key: None,
        host_key: None,
        folder: None,
        mosh: false,
    };
    runtime::block_on(async {
        let saved = core.add_connection(draft(&ssh, "x")).await?;
        let mut elsewhere = ssh.clone();
        elsewhere.folder = Some("/srv".into());
        // With nothing using it, it changes.
        core.update_connection(saved.id, draft(&elsewhere, "x"))
            .await?;
        core.update_connection(saved.id, draft(&ssh, "x")).await?;
        let there = core
            .add_location(LocationDraft {
                probe: false,
                ..location(saved.id, "photos")
            })
            .await?;
        let here = core
            .add_location(crate::core::testing::device_draft(
                "Here",
                &dir.path().join("here"),
                true,
            ))
            .await?;
        let spec = ferry_db::SyncSpec::new(
            "Sync",
            ferry_db::LocationId(here.id),
            ferry_db::SyncMode::TwoWay,
        );
        core.shared
            .engine()?
            .create_sync(&spec, &[ferry_db::LocationId(there.id)])?;
        let error = core
            .update_connection(saved.id, draft(&elsewhere, "x"))
            .await
            .unwrap_err();
        assert_eq!(error.detail().code, "connection.ssh.folder.in-use");
        assert_eq!(error.kind(), ErrorKind::Conflict);
        // Anything else about it may change.
        let mut renamed = ssh.clone();
        renamed.user = "bob".into();
        core.update_connection(saved.id, draft(&renamed, "x"))
            .await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}
