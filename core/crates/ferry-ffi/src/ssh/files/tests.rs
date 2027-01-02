//! A computer whose SFTP begins in another folder than its commands, as on a
//! NAS, in the test's own process: what is learned and queued at the one
//! place never meets the other.

// A skipped test says so where the person running it will see.
#![allow(clippy::print_stderr)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::connections::{ConnectionDraft, ConnectionSettings};
use crate::core::testing::{config, device_draft};
use crate::core::{Core, CoreConfig, Tuning};
use crate::error::FerryError;
use crate::files::ListRequest;
use crate::locations::LocationDraft;
use crate::ops::TransferState;
use crate::runtime;
use crate::services::Services;
use crate::ssh::{SshFiles, SshSettings, SshSignIn, SshTerminal, ssh_host_key, ssh_make_key};
use crate::sync_runs::{RunOutcome, RunTrigger};
use crate::syncs::{SyncMode, new_sync_draft};

const PASSWORD: &str = "a-password-of-the-test";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offer {
    Works,
    Refused,
    Broken,
}

/// What the computer has.
struct World {
    offer: Mutex<Offer>,
    server: &'static str,
    /// Where SFTP begins.
    shown: PathBuf,
    /// Where commands begin.
    home: PathBuf,
}

struct Guest {
    world: Arc<World>,
    input: BTreeMap<u32, tokio::process::ChildStdin>,
}

impl Guest {
    fn start(&mut self, id: ChannelId, program: &str, args: &[&str], at: &Path, on: &Session) {
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .current_dir(at)
            .env("HOME", at)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        self.input.insert(id.into(), child.stdin.take().unwrap());
        let mut out = child.stdout.take().unwrap();
        let handle = on.handle();
        tokio::spawn(async move {
            let mut buffer = vec![0; 16 * 1024];
            while let Ok(n) = out.read(&mut buffer).await
                && n > 0
            {
                let _ = handle.data(id, buffer[..n].to_vec()).await;
            }
            let status = child.wait().await.ok().and_then(|status| status.code());
            let status = status.and_then(|code| u32::try_from(code).ok());
            let _ = handle.exit_status_request(id, status.unwrap_or(255)).await;
            let _ = handle.eof(id).await;
            let _ = handle.close(id).await;
        });
    }
}

impl russh::server::Handler for Guest {
    type Error = russh::Error;

    async fn auth_password(&mut self, _user: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(if password == PASSWORD {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        _name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let world = Arc::clone(&self.world);
        let offer = *world.offer.lock().unwrap();
        let program = match offer {
            Offer::Refused => return session.channel_failure(id),
            Offer::Broken => "false",
            Offer::Works => world.server,
        };
        session.channel_success(id)?;
        self.start(id, program, &[], &world.shown, session);
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)?;
        let world = Arc::clone(&self.world);
        let command = String::from_utf8(command.to_vec()).unwrap();
        self.start(id, "sh", &["-c", &command], &world.home, session);
        Ok(())
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(input) = self.input.get_mut(&id.into()) {
            let _ = input.write_all(data).await;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        id: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.input.remove(&id.into());
        Ok(())
    }
}

/// Starts the computer. Its key is made for the test.
async fn listening(world: Arc<World>) -> u16 {
    let key = ssh_make_key(String::new()).unwrap();
    let mut config = russh::server::Config::default();
    config.keys = vec![russh::keys::PrivateKey::from_openssh(&key.private_key).unwrap()];
    let config = Arc::new(config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let guest = Guest {
                world: Arc::clone(&world),
                input: BTreeMap::new(),
            };
            let config = Arc::clone(&config);
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, client, guest).await {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

type Tree = BTreeMap<String, Vec<u8>>;

/// Every file below a folder but what Ferry keeps for itself.
fn tree(root: &Path) -> Tree {
    fn walk(root: &Path, at: &Path, found: &mut Tree) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_string_lossy();
            if name.contains(".ferry") {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                found.insert(name.into_owned(), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = Tree::new();
    walk(root, root, &mut found);
    found
}

/// The app, the computer, and a folder of this device.
struct Rig {
    config: CoreConfig,
    services: Services,
    core: Arc<Core>,
    world: Arc<World>,
    here: PathBuf,
    connection: i64,
    there: i64,
    sync: i64,
    _dir: tempfile::TempDir,
}

async fn begin(config: &CoreConfig, services: &Services) -> Arc<Core> {
    let tuning = Tuning {
        vault_idle_check: Duration::from_secs(60),
        ..Tuning::default()
    };
    Core::start_with(config.clone(), services.clone(), tuning)
        .await
        .unwrap()
}

impl Rig {
    /// A sync in `mode` that ran once over SFTP: 20 files on either side.
    /// The folder of the same path that commands see has 17 of them, one of
    /// those with other content, and one of its own.
    async fn new(mode: SyncMode) -> Option<Self> {
        let server = [
            "/usr/libexec/sftp-server",
            "/usr/lib/openssh/sftp-server",
            "/usr/lib/ssh/sftp-server",
            "/usr/libexec/openssh/sftp-server",
        ]
        .into_iter()
        .find(|path| Path::new(path).exists());
        let Some(server) = server else {
            eprintln!("SKIPPED: no sftp-server on this machine, so this test proved nothing");
            return None;
        };
        let (config, dir) = config();
        let services = Services::in_memory();
        let world = Arc::new(World {
            offer: Mutex::new(Offer::Works),
            server,
            shown: dir.path().join("shown"),
            home: dir.path().join("home"),
        });
        let here = dir.path().join("here");
        for folder in [
            &here,
            &world.shown.join("photos"),
            &world.home.join("photos"),
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        for n in 0..20 {
            let (name, text) = (format!("file-{n:02}"), format!("number {n}"));
            std::fs::write(here.join(&name), &text).unwrap();
            if n < 17 {
                let other = if n == 3 { "another" } else { &text };
                std::fs::write(world.home.join("photos").join(&name), other).unwrap();
            }
        }
        std::fs::write(world.home.join("photos/only-there"), "only there").unwrap();
        let port = listening(Arc::clone(&world)).await;
        let core = begin(&config, &services).await;
        let key = ssh_host_key("127.0.0.1".into(), port).await.unwrap();
        let connection = core
            .add_connection(ConnectionDraft {
                name: "NAS".into(),
                settings: ConnectionSettings::Ssh {
                    ssh: SshSettings {
                        host: "127.0.0.1".into(),
                        away_host: None,
                        port,
                        user: "ann".into(),
                        sign_in: SshSignIn::Password,
                        public_key: None,
                        host_key: Some(key.key),
                        folder: None,
                        terminal: SshTerminal::Automatic,
                        files: None,
                    },
                },
                secret: Some(PASSWORD.into()),
                account_id: None,
            })
            .await
            .unwrap()
            .id;
        let there = core
            .add_location(LocationDraft {
                name: "Photos".into(),
                connection_id: Some(connection),
                path: "photos".into(),
                bookmark: None,
                create_folder: false,
                probe: true,
            })
            .await
            .unwrap()
            .id;
        let device = core
            .add_location(device_draft("Here", &here, false))
            .await
            .unwrap()
            .id;
        let sync = core
            .add_sync(new_sync_draft("Photos".into(), device, vec![there], mode))
            .await
            .unwrap()
            .sync
            .sync
            .id;
        let rig = Self {
            config,
            services,
            core,
            world,
            here,
            connection,
            there,
            sync,
            _dir: dir,
        };
        let first = rig.run(true).await.unwrap();
        assert!(!first.needs_approval, "{first:?}");
        assert_eq!(tree(&rig.world.shown.join("photos")).len(), 20);
        assert_eq!(rig.files().await, Some(SshFiles::Sftp));
        Some(rig)
    }

    /// The app ends and starts again. `offer` is what it then finds.
    async fn restarted(&mut self, offer: Offer) {
        self.core.stop().await;
        *self.world.offer.lock().unwrap() = offer;
        self.core = begin(&self.config, &self.services).await;
    }

    async fn run(&self, approved: bool) -> Result<RunOutcome, FerryError> {
        if approved {
            self.core
                .start_sync_approved(self.sync, RunTrigger::Manual)?
                .wait()
                .await
        } else {
            self.core
                .start_sync(self.sync, RunTrigger::Scheduled)?
                .wait()
                .await
        }
    }

    async fn settings(&self) -> SshSettings {
        match self
            .core
            .connection(self.connection)
            .await
            .unwrap()
            .settings
        {
            ConnectionSettings::Ssh { ssh } => ssh,
            other => panic!("{other:?}"),
        }
    }

    async fn files(&self) -> Option<SshFiles> {
        self.settings().await.files
    }

    async fn save(&self, ssh: SshSettings) {
        let draft = ConnectionDraft {
            name: "NAS again".into(),
            settings: ConnectionSettings::Ssh { ssh },
            secret: None,
            account_id: None,
        };
        self.core
            .update_connection(self.connection, draft)
            .await
            .unwrap();
    }

    fn trees(&self) -> [Tree; 3] {
        [&self.here, &self.world.shown, &self.world.home].map(|root| tree(root))
    }

    /// That nothing anybody asks for reaches the files.
    async fn is_held(&self, code: &str) {
        let before = self.trees();
        for approved in [false, true] {
            if let Ok(outcome) = self.run(approved).await {
                let pairs = &outcome.pairs;
                assert!(pairs.iter().all(|pair| pair.done == 0), "{outcome:?}");
                // So that the sync's own screen can offer the answer.
                if code == "store.ssh.files-another-way" {
                    assert_eq!(outcome.run.error_code.as_deref(), Some(code));
                }
            }
        }
        let core = &self.core;
        let errors = [
            core.list(self.there, String::new(), ListRequest::default())
                .await
                .err(),
            core.create_folder(self.there, "new".into()).await.err(),
            core.rename(self.there, "file-01".into(), "x".into())
                .await
                .err(),
            core.ssh_files(self.connection).await.err(),
        ];
        for error in errors {
            assert_eq!(error.expect("held").detail().code, code);
        }
        let report = core.test_connection(self.connection).await.unwrap();
        let report = report.wait().await.unwrap();
        assert_eq!(report.failure.unwrap().detail().code, code);
        assert!(self.trees() == before, "{code}: something was changed");
        assert_eq!(self.files().await, Some(SshFiles::Sftp));
    }
}

fn block_on(work: impl Future<Output = ()>) {
    runtime::block_on(async {
        work.await;
        Ok(())
    })
    .unwrap();
}

fn each_mode(mode: SyncMode) {
    block_on(async {
        let Some(mut rig) = Rig::new(mode).await else {
            return;
        };
        for (offer, code) in [
            (Offer::Refused, "store.ssh.files-another-way"),
            (Offer::Broken, "store.ssh.files-failed"),
        ] {
            rig.restarted(offer).await;
            rig.is_held(code).await;
        }
        // Back again, it goes on as if nothing had been.
        rig.restarted(Offer::Works).await;
        let before = rig.trees();
        let run = rig.run(false).await.unwrap();
        assert!(!run.needs_approval, "{run:?}");
        assert!(rig.trees() == before);

        // A person accepts the other way: a first run, which asks.
        rig.restarted(Offer::Refused).await;
        let accepted = rig.core.accept_ssh_files(rig.connection).await.unwrap();
        assert_ne!(accepted, SshFiles::Sftp);
        assert_eq!(rig.files().await, Some(accepted));
        let run = rig.run(false).await.unwrap();
        assert!(run.needs_approval, "{run:?}");
        assert!(rig.trees() == before, "nothing before it was approved");
        rig.run(true).await.unwrap();
        let after = rig.trees();
        assert!(after[1] == before[1], "the old place is not touched");
        for (side, before) in [(0, &before[0]), (2, &before[2])] {
            for name in before.keys() {
                assert!(after[side].contains_key(name), "{name} was deleted");
            }
        }
        // SFTP is back, and is now the other way: nothing changes.
        rig.restarted(Offer::Works).await;
        let found = rig.core.ssh_files(rig.connection).await.unwrap();
        assert_ne!(found, SshFiles::Sftp);
        rig.core.stop().await;
    });
}

#[test]
fn another_place_is_not_synced_two_way() {
    each_mode(SyncMode::TwoWay);
}

#[test]
fn another_place_is_not_synced_add_only() {
    each_mode(SyncMode::AddOnly);
}

#[test]
fn another_place_is_not_synced_as_a_mirror() {
    each_mode(SyncMode::Mirror);
}

/// What was queued at the old place is not done at the other, neither by
/// itself after a restart nor by resuming it later.
#[test]
fn what_was_queued_is_not_done_at_another_place() {
    block_on(async {
        let Some(mut rig) = Rig::new(SyncMode::TwoWay).await else {
            return;
        };
        rig.restarted(Offer::Refused).await;
        let before = rig.trees();
        let job = rig
            .core
            .queue_delete(rig.there, vec!["file-01".into()])
            .unwrap()
            .id;
        let ended = async {
            loop {
                let now = rig.core.transfer(job).await.unwrap();
                if now.state == TransferState::Failed {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), ended)
            .await
            .expect("it fails");
        rig.core.accept_ssh_files(rig.connection).await.unwrap();
        let ended = rig.core.transfer(job).await.unwrap();
        assert_eq!(ended.error_code.as_deref(), Some("led_elsewhere"));
        rig.core.resume_transfer(job).unwrap_err();
        assert!(rig.trees() == before);
        rig.core.stop().await;
    });
}

/// The form of an app does not know the way, and what Ferry keeps survives
/// it. Another computer begins anew. What 0.13.0 remembers was over SFTP.
#[test]
fn the_way_stays_with_the_computer() {
    block_on(async {
        let Some(mut rig) = Rig::new(SyncMode::TwoWay).await else {
            return;
        };
        let mut ssh = rig.settings().await;
        for said in [None, Some(SshFiles::Commands)] {
            ssh.files = said;
            rig.save(ssh.clone()).await;
            assert_eq!(rig.files().await, Some(SshFiles::Sftp));
        }
        // As 0.13.0 left it.
        let id = ferry_db::ConnectionId(rig.connection);
        let forget = |connection: &ferry_db::Connection| {
            let mut spec = connection.spec.clone();
            spec.settings.as_object_mut().unwrap().remove("files");
            Some(spec)
        };
        rig.core.shared.db.change_connection(id, 1, forget).unwrap();
        rig.restarted(Offer::Refused).await;
        let error = rig.core.ssh_files(rig.connection).await.unwrap_err();
        assert_eq!(error.detail().code, "store.ssh.files-another-way");
        // Led to another computer there is nothing to keep.
        let mut ssh = rig.settings().await;
        ssh.files = Some(SshFiles::Sftp);
        ssh.user = "bob".into();
        rig.save(ssh).await;
        assert_eq!(rig.files().await, None);
        let found = rig.core.ssh_files(rig.connection).await.unwrap();
        assert_ne!(found, SshFiles::Sftp);
        assert_eq!(rig.files().await, Some(found));
        rig.core.stop().await;
    });
}

/// A later Ferry wrote a way that this one does not know, as in a backup.
/// Over what a sync remembers a person is asked; without that it is as if
/// nothing was known.
#[test]
fn a_way_of_a_later_version_is_asked_about() {
    block_on(async {
        let Some(mut rig) = Rig::new(SyncMode::TwoWay).await else {
            return;
        };
        let id = ferry_db::ConnectionId(rig.connection);
        let later = |connection: &ferry_db::Connection| {
            let mut spec = connection.spec.clone();
            spec.settings["files"] = "by-post".into();
            Some(spec)
        };
        rig.core.shared.db.change_connection(id, 1, later).unwrap();
        rig.restarted(Offer::Works).await;
        let before = rig.trees();
        let error = rig.core.ssh_files(rig.connection).await.unwrap_err();
        assert_eq!(error.detail().code, "store.ssh.files-another-way");
        if let Ok(run) = rig.run(true).await {
            assert!(run.pairs.iter().all(|pair| pair.done == 0), "{run:?}");
        }
        assert!(rig.trees() == before);
        let accepted = rig.core.accept_ssh_files(rig.connection).await.unwrap();
        assert_eq!(accepted, SshFiles::Sftp);
        assert!(rig.run(false).await.unwrap().needs_approval);

        // Every sync begins with a first run now, as on a restored
        // connection: nobody has to be asked.
        rig.core.shared.db.change_connection(id, 1, later).unwrap();
        rig.restarted(Offer::Works).await;
        let found = rig.core.ssh_files(rig.connection).await.unwrap();
        assert_eq!(found, SshFiles::Sftp);
        assert_eq!(rig.files().await, Some(SshFiles::Sftp));
        rig.core.stop().await;
    });
}
