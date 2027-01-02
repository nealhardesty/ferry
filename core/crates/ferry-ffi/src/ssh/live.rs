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
        terminal: SshTerminal::Plain,
        files: None,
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
    assert!(done.is_ok(), "{wanted:?} was never shown, but {shown:?}");
    shown
}

fn over_mosh(terminal: &TerminalSession) -> bool {
    terminal.details().way == Some(TerminalWay::Mosh)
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
                "Files",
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
        // The setting is another, and what the computer has is told all the same.
        assert_eq!(ssh.terminal, SshTerminal::Plain);
        assert_eq!((support.shell, support.mosh), (true, true));
        let terminal = core
            .open_terminal(
                saved.id,
                Some(folder.clone()),
                TerminalStart::InFolder,
                SIZE,
            )
            .await?;
        // Typed before it is open, and kept until then.
        terminal
            .send(b"cat a.txt; stty size; echo typed-$((40+2))\n".to_vec())
            .await?;
        let shown = until(&terminal, "typed-42").await;
        assert!(shown.contains("from ferry"), "{shown}");
        assert!(shown.contains("30 90"), "{shown}");
        assert_eq!(terminal.state(), TerminalState::Open);
        assert!(!over_mosh(&terminal));
        assert!(terminal.details().not_used.is_empty());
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
        let terminal = core
            .open_terminal(saved.id, None, TerminalStart::GoOn, SIZE)
            .await?;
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
        let terminal = core
            .open_terminal(saved.id, None, TerminalStart::GoOn, SIZE)
            .await?;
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
        let terminal = core
            .open_terminal(saved.id, None, TerminalStart::GoOn, SIZE)
            .await?;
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

/// A Raspberry Pi with a USB disk inside the folder that is used: moving by
/// hand, a sync's trash and putting back from it reach over.
#[test]
fn a_second_disk_in_a_folder_is_no_obstacle() {
    let Some((ssh, password)) = computer(
        "a_second_disk_in_a_folder_is_no_obstacle",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    let (core, dir) = started();
    runtime::block_on(async {
        let id = core.add_connection(draft(&ssh, &password)).await?.id;
        let disks = core.add_location(location(id, "disks")).await?.id;
        let name = format!("move {}", std::process::id());
        let there = format!("usb/{name}");
        core.create_folder(disks, format!("{name}/deep")).await?;
        for file in ["a.txt", "deep/b.txt"] {
            core.write_small(disks, format!("{name}/{file}"), file.into(), true)
                .await?;
        }
        let job = core.queue_move(
            disks,
            vec![name.clone()],
            disks,
            "usb".into(),
            crate::ops::ClashPolicy::Ask,
        )?;
        for _ in 0..100 {
            if core.transfer(job.id).await?.state == crate::ops::TransferState::Done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let list = |path: String| core.list(disks, path, ListRequest::default());
        let names = |page: crate::files::EntryPage| -> Vec<String> {
            page.entries.into_iter().map(|entry| entry.name).collect()
        };
        assert!(!names(list(String::new()).await?).contains(&name));
        assert_eq!(names(list(there.clone()).await?), ["deep", "a.txt"]);

        // A sync of the whole folder, whose trash is on the first disk.
        let here = dir.path().join("here");
        let hub = core
            .add_location(crate::core::testing::device_draft("Here", &here, true))
            .await?;
        let made = core
            .add_sync(crate::syncs::new_sync_draft(
                "Disks".into(),
                hub.id,
                vec![disks],
                crate::syncs::SyncMode::TwoWay,
            ))
            .await?;
        let (sync, pair) = (made.sync.sync.id, made.sync.targets[0].pair_id);
        let run = async || {
            let first = core
                .start_sync(sync, crate::sync_runs::RunTrigger::Manual)?
                .wait()
                .await?;
            if first.needs_approval {
                core.approve_run(first.run.id)?.wait().await
            } else {
                Ok(first)
            }
        };
        let done = Some(crate::sync_runs::RunResult::Done);
        assert_eq!(run().await?.run.result, done);
        std::fs::remove_file(here.join(&there).join("a.txt")).unwrap();
        let second = run().await?;
        assert_eq!(second.run.result, done, "{second:?}");
        assert_eq!(names(list(there.clone()).await?), ["deep"]);
        let trash = core.sync_trash(pair, None, 50).await?;
        assert_eq!(trash.entries.len(), 1, "{trash:?}");
        core.restore_trash(pair, trash.entries[0].id).await?;
        assert_eq!(names(list(there.clone()).await?), ["deep", "a.txt"]);
        let again = run().await?;
        assert_eq!(again.run.result, done, "{again:?}");
        let back = std::fs::read(here.join(&there).join("a.txt")).unwrap();
        assert_eq!(back, b"a.txt");

        core.remove_sync(sync, true).await?;
        core.delete(disks, there, true)?.wait().await?;
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// A connection that wants mosh, the core it is in, and its first location.
async fn with_mosh(core: &Core, ssh: &SshSettings, password: &str) -> Result<i64, FerryError> {
    let mut ssh = ssh.clone();
    ssh.terminal = SshTerminal::Mosh;
    Ok(core.add_connection(draft(&ssh, password)).await?.id)
}

/// How many shells `mosh-server` keeps for this account.
async fn mosh_servers(core: &Core, connection: i64) -> usize {
    let server = core.shared.ssh_server_in_use(connection).unwrap();
    let output = server
        .run_in(None, "pgrep -u $(id -u) mosh-server | wc -l")
        .await
        .unwrap()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    text.parse().unwrap()
}

async fn until_mosh_servers(core: &Core, connection: i64, wanted: usize) {
    for _ in 0..50 {
        if mosh_servers(core, connection).await == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("not {wanted} mosh-server after ten seconds");
}

const OVER: TerminalState = TerminalState::Ended {
    exit_status: None,
    error: None,
};

#[test]
fn a_terminal_over_mosh_from_its_start_to_either_end() {
    let Some((ssh, password)) = computer(
        "a_terminal_over_mosh_from_its_start_to_either_end",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    runtime::block_on(async {
        let id = with_mosh(&core, &ssh, &password).await?;
        assert!(core.terminal_support(id).await?.mosh);
        let before = mosh_servers(&core, id).await;

        // The end from the computer.
        let terminal = core
            .open_terminal(id, None, TerminalStart::GoOn, SIZE)
            .await?;
        terminal
            .send(b"stty size; echo typed-$((40+2))\n".to_vec())
            .await?;
        let shown = until(&terminal, "typed-42").await;
        assert!(shown.contains("30 90"), "{shown:?}");
        assert!(over_mosh(&terminal));
        assert!(terminal.details().not_used.is_empty());
        assert_eq!(terminal.state(), TerminalState::Open);
        terminal.resize(TerminalSize {
            columns: 44,
            rows: 11,
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        terminal.network_changed();
        terminal.send(b"stty size\n".to_vec()).await?;
        until(&terminal, "11 44").await;

        // A wish for the clipboard comes apart from the bytes.
        terminal
            .send(
                b"printf '\\033]52;c;%s\\007' $(printf copied-it | base64); echo sent-$((6*7))\n"
                    .to_vec(),
            )
            .await?;
        let clipboard = tokio::time::timeout(Duration::from_secs(10), terminal.next_clipboard());
        let shown = until(&terminal, "sent-42").await;
        assert_eq!(clipboard.await.unwrap().as_deref(), Some("copied-it"));
        assert!(!shown.contains("\u{1b}]52"), "{shown:?}");

        terminal.send(b"exit\n".to_vec()).await?;
        while terminal.next_output().await.is_some() {}
        assert_eq!(terminal.next_state(TerminalState::Open).await, OVER);
        assert_eq!(terminal.next_clipboard().await, None);
        until_mosh_servers(&core, id, before).await;

        // The end from the app, and by letting go of the session.
        for let_go in [false, true] {
            let terminal = core
                .open_terminal(id, None, TerminalStart::GoOn, SIZE)
                .await?;
            terminal.send(b"echo up-$((6*7))\n".to_vec()).await?;
            until(&terminal, "up-42").await;
            assert!(over_mosh(&terminal));
            until_mosh_servers(&core, id, before + 1).await;
            if let_go {
                drop(terminal);
            } else {
                terminal.end();
                assert_eq!(terminal.next_state(TerminalState::Open).await, OVER);
            }
            until_mosh_servers(&core, id, before).await;
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn mosh_starts_in_any_folder_and_any_shell() {
    let Some((ssh, password)) = computer(
        "mosh_starts_in_any_folder_and_any_shell",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    let names = [
        "two words",
        "it's",
        "a\"b",
        "$(touch pwned)",
        "`touch pwned`",
        "$HOME",
        "-rf",
        "a;touch pwned",
        "back\\slash",
        "\\0101",
        "%s%n",
        "new\nline",
        "ends in a line break\n",
        "!!",
        "*?[a]{b,c}~",
        "grüße 日本 🙂",
    ];
    runtime::block_on(async {
        for user in [
            "ferry",
            "ferry-zsh",
            "ferry-fish",
            "ferry-tcsh",
            "ferry-dash",
        ] {
            let mut ssh = ssh.clone();
            ssh.user = user.into();
            let id = with_mosh(&core, &ssh, &password).await?;
            let top = core.add_location(location(id, "")).await?.id;
            let root = format!("mosh {}", std::process::id());
            core.create_folder(top, root.clone()).await?;
            // Every name in one shell, and the worst of them in the others:
            // the shell of the account reads the command only once.
            let names = if user == "ferry" {
                &names[..]
            } else {
                &names[3..4]
            };
            for (n, name) in names.iter().enumerate() {
                let folder = format!("{root}/{name}");
                core.create_folder(top, folder.clone()).await?;
                let inside = format!("here-{n}-in-{user}.");
                core.write_small(
                    top,
                    format!("{folder}/f"),
                    inside.clone().into_bytes(),
                    true,
                )
                .await?;
                let terminal = core
                    .open_terminal(id, Some(folder), TerminalStart::InFolder, SIZE)
                    .await?;
                terminal.send(b"cat f\n".to_vec()).await?;
                let shown = until(&terminal, &inside).await;
                // What the probe of widths leaves behind is for the client.
                assert!(!shown.contains("ferry-widths"), "{shown:?}");
                assert!(
                    over_mosh(&terminal),
                    "{user} {name:?}: {:?}",
                    terminal.details().not_used
                );
                terminal.end();
                terminal.next_state(TerminalState::Open).await;
            }
            let listed = core
                .list(top, String::new(), ListRequest::default())
                .await?;
            assert!(listed.entries.iter().all(|entry| entry.name != "pwned"));
            core.delete(top, root, true)?.wait().await?;
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// Text typed while connecting waits for the end of the probe, which reads
/// the same terminal, however long the computer takes over it.
#[test]
fn what_is_typed_while_a_slow_computer_is_probed_is_not_lost() {
    let Some((ssh, password)) = computer(
        "what_is_typed_while_a_slow_computer_is_probed_is_not_lost",
        "FERRY_TEST_SSH_PORT",
    ) else {
        return;
    };
    // Two seconds between the first question to the terminal and the reading
    // of its answers; and a probe that never says that it is done.
    let slow = ferry_mosh::WIDTH_PROBE.replace("do printf", "do sleep 0.25; printf");
    assert_ne!(slow, ferry_mosh::WIDTH_PROBE);
    let (core, _dir) = started();
    runtime::block_on(async {
        let id = with_mosh(&core, &ssh, &password).await?;
        let mut server = core.shared.ssh_server_of(id).await?;
        for (first, least, most) in [(slow, 1.5, 4.5), (String::new(), 4.5, 9.0)] {
            let began = std::time::Instant::now();
            let (terminal, mut line) = terminal::pair(SIZE, &core.shared.root);
            terminal
                .send(b"echo first-$((40+2)) second-$((6*7))\n".to_vec())
                .await?;
            let carried = tokio::spawn(async move {
                let client = mosh::start(&server, None, &first, &mut line);
                let client = client.await.unwrap().unwrap();
                mosh::answered(&client, &line, mosh::PATIENCE)
                    .await
                    .unwrap();
                mosh::carry(client, &mut line).await;
                server
            });
            until(&terminal, "first-42 second-42").await;
            let took = began.elapsed().as_secs_f64();
            assert!((least..most).contains(&took), "{took}");
            terminal.end();
            server = carried.await.unwrap();
        }
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

/// The container has no UDP port open, which is what a firewall does.
#[test]
fn where_mosh_does_not_get_through_ssh_goes_on_in_the_same_session() {
    let Some((ssh, password)) = computer(
        "where_mosh_does_not_get_through_ssh_goes_on_in_the_same_session",
        "FERRY_TEST_SSH_PLAIN_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    runtime::block_on(async {
        let id = with_mosh(&core, &ssh, &password).await?;
        let terminal = core
            .open_terminal(id, None, TerminalStart::GoOn, SIZE)
            .await?;
        // Typed while mosh is still waited for, and run once.
        terminal
            .send(b"echo run >>once.$$; cat once.$$; rm once.$$; echo typed-$((40+2))\n".to_vec())
            .await?;
        let began = std::time::Instant::now();
        let shown = until(&terminal, "typed-42").await;
        assert!(
            began.elapsed() < Duration::from_secs(9),
            "{:?}",
            began.elapsed()
        );
        assert_eq!(shown.matches("\rrun\r").count(), 1, "{shown:?}");
        assert_eq!(terminal.state(), TerminalState::Open);
        assert!(!over_mosh(&terminal));
        let why = terminal.details().not_used;
        assert_eq!(why, ["terminal.mosh.no-answer", "terminal.tmux.missing"]);

        // Given up while mosh is waited for.
        let terminal = core
            .open_terminal(id, None, TerminalStart::GoOn, SIZE)
            .await?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        terminal.end();
        let ended = terminal.next_state(TerminalState::Connecting);
        let ended = tokio::time::timeout(Duration::from_secs(8), ended).await;
        assert_eq!(ended.unwrap(), OVER);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}

#[test]
fn without_mosh_server_the_terminal_is_over_ssh_and_says_why() {
    let Some((ssh, password)) = computer(
        "without_mosh_server_the_terminal_is_over_ssh_and_says_why",
        "FERRY_TEST_SSH_ASK_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    runtime::block_on(async {
        let id = with_mosh(&core, &ssh, &password).await?;
        let support = core.terminal_support(id).await?;
        assert_eq!((support.shell, support.mosh), (true, false));
        let terminal = core
            .open_terminal(id, None, TerminalStart::GoOn, SIZE)
            .await?;
        terminal.send(b"echo typed-$((40+2))\n".to_vec()).await?;
        until(&terminal, "typed-42").await;
        assert!(!over_mosh(&terminal));
        let why = terminal.details().not_used;
        assert_eq!(why, ["terminal.mosh.missing", "terminal.tmux.missing"]);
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
        terminal: SshTerminal::Plain,
        files: None,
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

/// The first way to the files that works is taken by itself, and told.
#[test]
fn the_way_to_the_files_is_told() {
    for (port, way, code, words) in [
        ("FERRY_TEST_SSH_PORT", SshFiles::Sftp, "sftp", "over SFTP"),
        (
            "FERRY_TEST_SSH_PROGRAM_PORT",
            SshFiles::SftpProgram,
            "sftp-program",
            "which Ferry starts",
        ),
        (
            "FERRY_TEST_SSH_GNU_PORT",
            SshFiles::Commands,
            "commands",
            "own commands",
        ),
    ] {
        let Some((ssh, password)) = computer("the_way_to_the_files_is_told", port) else {
            return;
        };
        let (core, _dir) = started();
        runtime::block_on(async {
            let tried = core
                .test_connection_draft(draft(&ssh, &password))?
                .wait()
                .await?;
            assert!(tried.ok && said(&tried).contains(words), "{tried:?}");
            let saved = core.add_connection(draft(&ssh, &password)).await?;
            let found = core.ssh_files(saved.id).await?;
            assert_eq!(found, way);
            assert_eq!(ssh_files_code(found), code);
            let top = core.add_location(location(saved.id, "")).await?;
            core.list(top.id, String::new(), ListRequest::default())
                .await?;
            assert!(core.terminal_support(saved.id).await?.shell);
            Ok::<_, FerryError>(())
        })
        .unwrap();
    }
}

/// Without any way the terminal is all there is, and that is said.
#[test]
fn a_computer_with_no_way_to_its_files_has_a_terminal() {
    let Some((ssh, password)) = computer(
        "a_computer_with_no_way_to_its_files_has_a_terminal",
        "FERRY_TEST_SSH_NOFILES_PORT",
    ) else {
        return;
    };
    let (core, _dir) = started();
    runtime::block_on(async {
        let tried = core
            .test_connection_draft(draft(&ssh, &password))?
            .wait()
            .await?;
        assert_eq!(tried.failure.unwrap().detail().code, "store.ssh.no-files");
        let saved = core.add_connection(draft(&ssh, &password)).await?;
        let error = core.ssh_files(saved.id).await.unwrap_err();
        assert_eq!(error.detail().code, "store.ssh.no-files");
        assert!(core.terminal_support(saved.id).await?.shell);
        Ok::<_, FerryError>(())
    })
    .unwrap();
}
