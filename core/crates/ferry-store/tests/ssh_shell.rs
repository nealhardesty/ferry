//! Files on a computer without SFTP, against a computer made for the test,
//! in this process (ARCHITECTURE §7.10, §13.3): an SSH server that runs the
//! commands it is given with this machine's own shells and programs. On a
//! Mac those are the BSD forms, in CI on Linux the GNU ones. It can greet,
//! lack programs, and die before or after any single thing it is told.
//!
//! It needs nothing, so a plain `cargo test` runs it. Real servers, and
//! BusyBox, are in `tests/ssh.rs`.

#![cfg(all(feature = "ssh", unix))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stderr,
    missing_docs
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::ssh::{self, FilesWay, SshConfig, SshCredentials, SshServer, SshStore};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::testing::conformance;
use ferry_store::{
    Ability, Body, ByteRange, ErrorKind, Reason, RelPath, Store, StoreExt as _, Timestamp,
    WriteOptions, collect_bytes,
};
use futures_util::StreamExt as _;
use russh::keys::PrivateKey;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};

const PASSWORD: &str = "a-password-of-the-test";

/// When the computer dies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Death {
    /// What it is told then never reaches a program.
    Before(usize),
    /// It reaches one, which does its work, and nobody is told.
    After(usize),
}

/// What kind of computer it is.
#[derive(Clone)]
struct Kind {
    login: &'static str,
    /// Its file server can be started as a program.
    program: bool,
    /// What a start-up file prints before anything else.
    greeting: &'static str,
    /// Programs that are there and fail at once, as if they were not.
    broken: &'static [&'static str],
    /// Programs of the test in place of the computer's own.
    replaced: Vec<(&'static str, String)>,
    /// It takes every command and runs something of its own, which waits.
    menu: bool,
    /// At most this many channels at a time.
    channels: usize,
}

impl Default for Kind {
    fn default() -> Self {
        Self {
            login: "sh",
            program: false,
            greeting: "",
            broken: &[],
            replaced: Vec::new(),
            menu: false,
            channels: usize::MAX,
        }
    }
}

/// What comes of asking for SFTP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offer {
    Refused,
    /// It says yes, and the program behind it ends at once.
    Broken,
    /// It works, and begins in a folder of its own: another place than the
    /// home folder, as on a NAS.
    Works,
}

struct World {
    sftp: Mutex<Offer>,
    /// No command is run, and no file server started, from now on.
    no_commands: AtomicBool,
    no_program: AtomicBool,
    /// Where SFTP begins.
    shown: PathBuf,
    kind: Kind,
    home: PathBuf,
    programs: PathBuf,
    told: AtomicUsize,
    death: Mutex<Option<Death>>,
    commands: Mutex<Vec<String>>,
    open: AtomicUsize,
    connections: AtomicUsize,
}

impl World {
    fn plan(&self, death: Death) {
        *self.death.lock().unwrap() = Some(death);
        self.told.store(0, Ordering::SeqCst);
    }

    fn call_off(&self) -> bool {
        self.death.lock().unwrap().take().is_some()
    }
}

struct Computer {
    world: Arc<World>,
    port: u16,
    key: String,
    task: tokio::task::JoinHandle<()>,
    _dir: tempfile::TempDir,
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Computer {
    async fn start(kind: Kind) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (home, programs) = (root.join("home"), root.join("programs"));
        let shown = root.join("shown");
        std::fs::create_dir(&shown).unwrap();
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(&programs).unwrap();
        let own = |name: &str, text: &str| {
            let path = programs.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        for name in kind.broken {
            own(name, "#!/bin/sh\necho 'not here' >&2\nexit 127\n");
        }
        for (name, text) in &kind.replaced {
            own(name, text);
        }
        let world = Arc::new(World {
            sftp: Mutex::new(Offer::Refused),
            no_commands: AtomicBool::new(false),
            no_program: AtomicBool::new(false),
            shown,
            kind,
            home,
            programs,
            told: AtomicUsize::new(0),
            death: Mutex::new(None),
            commands: Mutex::default(),
            open: AtomicUsize::new(0),
            connections: AtomicUsize::new(0),
        });
        let key = ssh::make_key("").unwrap();
        let mut config = russh::server::Config::default();
        config.keys = vec![PrivateKey::from_openssh(key.private_key.as_str()).unwrap()];
        config.methods = MethodSet::from(&[MethodKind::Password][..]);
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let all = Arc::clone(&world);
        let task = tokio::spawn(async move {
            loop {
                let (mut client, _) = listener.accept().await.unwrap();
                all.connections.fetch_add(1, Ordering::SeqCst);
                let (inside, mut outside) = tokio::io::duplex(1 << 20);
                let gone = Arc::new(Notify::new());
                let guest = Guest {
                    world: Arc::clone(&all),
                    gone: Arc::clone(&gone),
                    dead: Arc::default(),
                    input: HashMap::new(),
                    idle: BTreeSet::new(),
                };
                let config = Arc::clone(&config);
                tokio::spawn(async move {
                    if let Ok(session) = russh::server::run_stream(config, inside, guest).await {
                        let _ = session.await;
                    }
                });
                tokio::spawn(async move {
                    tokio::select! {
                        () = gone.notified() => {}
                        _ = tokio::io::copy_bidirectional(&mut client, &mut outside) => {}
                    }
                });
            }
        });
        Self {
            world,
            port,
            key: key.public_key,
            task,
            _dir: dir,
        }
    }

    fn config(&self, response: Duration) -> SshConfig {
        SshConfig::new("127.0.0.1", "ann", SshCredentials::password(PASSWORD))
            .with_port(self.port)
            .with_host_key(self.key.as_str())
            .with_timeouts(Duration::from_secs(5), Duration::from_secs(5), response)
    }

    fn server_with(&self, response: Duration) -> SshServer {
        SshServer::new(self.config(response)).unwrap()
    }

    fn server(&self) -> SshServer {
        self.server_with(Duration::from_secs(20))
    }

    fn store(&self) -> SshStore {
        self.server().store_at(RelPath::root())
    }

    fn home(&self) -> &Path {
        &self.world.home
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.home())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

struct Guest {
    world: Arc<World>,
    gone: Arc<Notify>,
    /// Nothing is said any more.
    dead: Arc<AtomicBool>,
    input: HashMap<ChannelId, mpsc::UnboundedSender<Option<Vec<u8>>>>,
    /// Channels on which no program was started.
    idle: BTreeSet<u32>,
}

/// This machine's own file server.
fn file_server() -> Option<&'static str> {
    [
        "/usr/libexec/sftp-server",
        "/usr/lib/openssh/sftp-server",
        "/usr/lib/ssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
    ]
    .into_iter()
    .find(|path| Path::new(path).exists())
}

impl Guest {
    /// Runs a program on a channel.
    fn start(
        &mut self,
        id: ChannelId,
        mut program: tokio::process::Command,
        session: &mut Session,
    ) {
        let mut child = program
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (input, mut given) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
        self.input.insert(id, input);
        let mut stdin = child.stdin.take().unwrap();
        tokio::spawn(async move {
            while let Some(Some(data)) = given.recv().await {
                if stdin.write_all(&data).await.is_err() {
                    break;
                }
            }
        });
        let (mut out, mut aside) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let handle = session.handle();
        let dead = Arc::clone(&self.dead);
        let world = Arc::clone(&self.world);
        let greeting = self.world.kind.greeting;
        tokio::spawn(async move {
            let hush = || dead.load(Ordering::SeqCst);
            if !greeting.is_empty() {
                let _ = handle
                    .data(id, Bytes::from_static(greeting.as_bytes()))
                    .await;
            }
            let output = async {
                let mut buffer = vec![0; 16 * 1024];
                while let Ok(n) = out.read(&mut buffer).await
                    && n > 0
                    && !hush()
                {
                    let data = Bytes::copy_from_slice(&buffer[..n]);
                    if handle.data(id, data).await.is_err() {
                        break;
                    }
                }
            };
            let beside = async {
                let mut buffer = vec![0; 1024];
                while let Ok(n) = aside.read(&mut buffer).await
                    && n > 0
                    && !hush()
                {
                    let data = Bytes::copy_from_slice(&buffer[..n]);
                    let _ = handle.extended_data(id, 1, data).await;
                }
            };
            // As sshd does: the end is when the program has ended and what
            // it printed was sent.
            tokio::join!(output, beside);
            let status = child.wait().await.unwrap().code().unwrap_or(255);
            world.open.fetch_sub(1, Ordering::SeqCst);
            if !hush() {
                let _ = handle
                    .exit_status_request(id, u32::try_from(status).unwrap())
                    .await;
                let _ = handle.eof(id).await;
                let _ = handle.close(id).await;
            }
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
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.world.open.load(Ordering::SeqCst) >= self.world.kind.channels {
            reply
                .reject(russh::ChannelOpenFailure::ResourceShortage)
                .await;
            return Ok(());
        }
        self.world.open.fetch_add(1, Ordering::SeqCst);
        self.idle.insert(channel.id().into());
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        _name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let offer = *self.world.sftp.lock().unwrap();
        let program = match offer {
            Offer::Refused => return session.channel_failure(id),
            Offer::Broken => "false",
            Offer::Works => file_server().unwrap(),
        };
        session.channel_success(id)?;
        self.idle.remove(&id.into());
        let mut command = tokio::process::Command::new(program);
        command.current_dir(&self.world.shown);
        self.start(id, command, session);
        Ok(())
    }

    async fn exec_request(
        &mut self,
        id: ChannelId,
        command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8(command.to_vec()).unwrap();
        self.world.commands.lock().unwrap().push(command.clone());
        session.channel_success(id)?;
        self.idle.remove(&id.into());
        let kind = &self.world.kind;
        let gone = |flag: &AtomicBool| flag.load(Ordering::SeqCst);
        let command = if gone(&self.world.no_commands)
            || command.contains("sftp-server") && gone(&self.world.no_program)
        {
            "exit 127".to_owned()
        } else if kind.menu {
            "echo Choose:; exec cat >/dev/null".to_owned()
        } else if command.contains("sftp-server") && !kind.program {
            "exit 127".to_owned()
        } else {
            command
        };
        let path = format!(
            "{}:{}",
            self.world.programs.display(),
            std::env::var("PATH").unwrap()
        );
        let mut program = tokio::process::Command::new(kind.login);
        program
            .args(["-c", &command])
            .current_dir(&self.world.home)
            .env("HOME", &self.world.home)
            // fish makes its own folders, which are not to be in the home.
            .env(
                "XDG_CONFIG_HOME",
                self.world.programs.with_file_name("fish-config"),
            )
            .env(
                "XDG_DATA_HOME",
                self.world.programs.with_file_name("fish-data"),
            )
            .env(
                "XDG_CACHE_HOME",
                self.world.programs.with_file_name("fish-cache"),
            )
            .env(
                "XDG_STATE_HOME",
                self.world.programs.with_file_name("fish-state"),
            )
            .env("PATH", path)
            // What an account may have set, and must not matter.
            .env("LC_ALL", "de_DE.UTF-8")
            .env("TZ", "Asia/Tokyo")
            .env("BLOCKSIZE", "512")
            .env("TIME_STYLE", "+%H");
        self.start(id, program, session);
        Ok(())
    }

    async fn data(
        &mut self,
        id: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let number = self.world.told.fetch_add(1, Ordering::SeqCst);
        let planned = *self.world.death.lock().unwrap();
        let before = planned == Some(Death::Before(number));
        let after = planned == Some(Death::After(number));
        if before || after {
            *self.world.death.lock().unwrap() = None;
            self.dead.store(true, Ordering::SeqCst);
        }
        if !before && let Some(input) = self.input.get(&id) {
            let _ = input.send(Some(data.to_vec()));
        }
        if after {
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        if before || after {
            self.input.clear();
            self.gone.notify_one();
            std::future::pending::<()>().await;
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        id: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.input.remove(&id);
        Ok(())
    }

    async fn channel_close(
        &mut self,
        id: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if self.idle.remove(&id.into()) {
            self.world.open.fetch_sub(1, Ordering::SeqCst);
        }
        self.input.remove(&id);
        Ok(())
    }
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn text(body: &'static str) -> Body {
    Body::from_bytes(Bytes::from_static(body.as_bytes()))
}

async fn content(store: &dyn Store, path: &str) -> Vec<u8> {
    collect_bytes(store.read(&p(path), None).await.unwrap())
        .await
        .unwrap()
        .to_vec()
}

fn has(shell: &str) -> bool {
    std::process::Command::new(shell)
        .args(["-c", "exit 0"])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|out| out.status.success())
}

async fn names(store: &dyn Store, dir: &RelPath) -> BTreeSet<String> {
    let entries = store.list_all(dir).await.unwrap();
    let count = entries.len();
    let names: BTreeSet<String> = entries.iter().map(|e| e.name().to_owned()).collect();
    assert_eq!(names.len(), count, "a name came twice");
    names
}

async fn conforms(name: &str, kind: Kind) {
    let computer = Computer::start(kind).await;
    let server = computer.server();
    assert_eq!(server.files_way().await.unwrap(), FilesWay::Commands);
    let store = server.store_at(RelPath::root());
    let probed = store.probe().await.unwrap();
    let store = store.with_probed(&probed);
    let surprises: Vec<_> = probed.surprises().collect();
    eprintln!("{name}: {surprises:?}");
    let report = conformance::run(&store).await;
    eprintln!("--- conformance: {name}\n{report}");
    report.assert_passed();
    let stacked = layer::stack(Arc::new(store), &LayerConfig::default());
    conformance::run(&*stacked).await.assert_passed();
    assert_eq!(computer.names(), Vec::<String>::new(), "left behind");
    assert_eq!(server.connects(), 1, "one connection for all of it");
}

// ---- this machine's programs --------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn this_machine_s_commands_pass_the_conformance_suite() {
    conforms("as it is", Kind::default()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn so_they_do_without_scp_and_without_sums() {
    let broken = &["scp", "cksum", "sha256sum", "cmp", "ln"];
    conforms(
        "without scp, cksum, cmp and ln",
        Kind {
            broken,
            ..Kind::default()
        },
    )
    .await;
}

/// Where `stat` is missing, `ls` says what is there. Without exact times
/// that is said, and the suite leaves out what needs them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn so_they_do_with_ls_in_place_of_stat() {
    conforms(
        "without stat",
        Kind {
            broken: &["stat"],
            ..Kind::default()
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_touch_no_time_is_promised() {
    let computer = Computer::start(Kind {
        broken: &["touch"],
        ..Kind::default()
    })
    .await;
    let store = computer.store();
    let store = store.with_probed(&store.probe().await.unwrap());
    assert!(store.abilities().has(Ability::ModifiedTimes));
    assert!(!store.abilities().has(Ability::SetModified));
    conformance::run(&store).await.assert_passed();
    // Asked for all the same, it is refused before anything is written.
    let options = WriteOptions::new().modified(Timestamp::from_secs(1_600_000_000));
    let error = computer
        .store()
        .write(&p("a"), text("a"), options)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported, "{error:?}");
    assert_eq!(computer.names(), Vec::<String>::new());
}

/// Names a person, or somebody who means harm, could give a file.
fn odd_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "two words",
        " lead and trail ",
        "it's",
        "a\"b",
        "$(touch pwned)",
        "`touch pwned`",
        "-rf",
        "--",
        "back\\slash",
        "\\0101",
        "%s%n",
        "new\nline",
        "ends in a line break\n",
        "a -> b",
        "!!",
        "*?[a]{b,c}",
        "tab\there",
        "grüße 日本 🙂",
        "~x1:0",
        "#",
        "C0644 3 name",
    ]
    .map(str::to_owned)
    .to_vec();
    names.push("n".repeat(255));
    names
}

async fn every_name_arrives_through(login: &'static str, broken: &'static [&'static str]) {
    let computer = Computer::start(Kind {
        login,
        broken,
        ..Kind::default()
    })
    .await;
    let store = computer.store();
    let large = Bytes::from(vec![7_u8; 40_000]);
    let mut wanted = BTreeMap::new();
    for name in odd_names() {
        store.create_dir(&p(&name)).await.unwrap();
        let inside = p(&name).join(&name).unwrap();
        store
            .write(
                &inside,
                Body::from_bytes(large.clone()),
                WriteOptions::new(),
            )
            .await
            .unwrap();
        let small = p(&name).join("small").unwrap();
        store
            .write(&small, text("first"), WriteOptions::new())
            .await
            .unwrap();
        store
            .write(&small, text("small"), WriteOptions::new())
            .await
            .unwrap();
        wanted.insert(name.clone(), 0);
        wanted.insert(format!("{name}/{name}"), 40_000);
        wanted.insert(format!("{name}/small"), 5);
    }
    let walked: BTreeMap<String, u64> = store
        .walk_all(&RelPath::root())
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.path.as_str().to_owned(), e.size.unwrap_or(0)))
        .collect();
    assert_eq!(walked, wanted, "{login} {broken:?}");
    for name in odd_names() {
        let (old, new) = (
            p(&name).join("small").unwrap(),
            p(&name).join("-b'\n").unwrap(),
        );
        store.rename(&old, &new).await.unwrap();
        assert_eq!(content(&store, new.as_str()).await, b"small");
        assert_eq!(names(&store, &p(&name)).await.len(), 2);
        store.delete(&new).await.unwrap();
        store.delete(&p(&name).join(&name).unwrap()).await.unwrap();
        store.delete(&p(&name)).await.unwrap();
    }
    assert_eq!(computer.names(), Vec::<String>::new(), "{login}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_name_arrives_whole_in_every_login_shell() {
    let mut all = Vec::new();
    for login in ["sh", "bash", "zsh", "dash", "ksh", "csh", "tcsh", "fish"] {
        if !has(login) {
            eprintln!("*** SKIPPED: no {login} on this machine ***");
            continue;
        }
        all.push(every_name_arrives_through(login, &[]));
        all.push(every_name_arrives_through(login, &["stat", "scp"]));
    }
    assert!(all.len() >= 4, "no shells to test with");
    futures_util::stream::iter(all)
        .buffer_unordered(6)
        .collect::<Vec<_>>()
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_that_is_not_utf_8_is_left_out_and_harms_nothing() {
    use std::os::unix::ffi::OsStrExt as _;
    for broken in [&[][..], &["stat"][..]] {
        let computer = Computer::start(Kind {
            broken,
            ..Kind::default()
        })
        .await;
        std::fs::write(computer.home().join("good"), "good").unwrap();
        let bad = computer.home().join(std::ffi::OsStr::from_bytes(b"b\xffd"));
        if std::fs::write(bad, "bad").is_err() {
            eprintln!("*** SKIPPED: this disk takes no name that is not UTF-8 ***");
            return;
        }
        let store = computer.store();
        assert_eq!(
            names(&store, &RelPath::root()).await,
            ["good".to_owned()].into()
        );
        assert_eq!(store.walk_all(&RelPath::root()).await.unwrap().len(), 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn start_up_files_that_talk_are_passed_over() {
    for greeting in [
        "Welcome!\nYou have 3 new messages.\n",
        "no line break",
        "~\n~~\n\0\u{1}",
    ] {
        let computer = Computer::start(Kind {
            greeting,
            ..Kind::default()
        })
        .await;
        let server = computer.server();
        let store = server.store_at(RelPath::root());
        let large = vec![9_u8; 3_000_000];
        store
            .write(
                &p("large"),
                Body::from_bytes(large.clone()),
                WriteOptions::new(),
            )
            .await
            .unwrap();
        assert_eq!(content(&store, "large").await, large);
        assert_eq!(names(&store, &RelPath::root()).await.len(), 1);
        assert_eq!(server.files_way().await.unwrap(), FilesWay::Commands);
    }
}

/// The file server that is installed and not offered is started, and heard
/// over what start-up files print.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_installed_file_server_is_started() {
    let installed = [
        "/usr/libexec/sftp-server",
        "/usr/lib/openssh/sftp-server",
        "/usr/lib/ssh/sftp-server",
        "/usr/libexec/openssh/sftp-server",
    ];
    if !installed.iter().any(|path| Path::new(path).exists()) {
        eprintln!("*** SKIPPED: no sftp-server on this machine ***");
        return;
    }
    for greeting in ["", "Welcome!\n"] {
        let computer = Computer::start(Kind {
            program: true,
            greeting,
            ..Kind::default()
        })
        .await;
        let server = computer.server();
        assert_eq!(server.files_way().await.unwrap(), FilesWay::SftpProgram);
        let store = server.store_at(RelPath::root());
        let store = store.with_probed(&store.probe().await.unwrap());
        conformance::run(&store).await.assert_passed();
        assert_eq!(server.connects(), 1);
    }
}

/// Where no way works that is said at once, and the connection stays for
/// the terminal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_way_is_said_to_be_none() {
    for kind in [
        Kind {
            broken: &["find"],
            ..Kind::default()
        },
        // An account that may run nothing.
        Kind {
            login: "false",
            ..Kind::default()
        },
    ] {
        let computer = Computer::start(kind).await;
        let server = computer.server();
        for _ in 0..2 {
            let began = Instant::now();
            let error = server.files_way().await.unwrap_err();
            assert_eq!(error.reason(), Some(Reason::NoFiles), "{error:?}");
            assert!(!error.is_retryable());
            assert!(began.elapsed() < Duration::from_secs(5));
        }
        assert_eq!(server.connects(), 1);
    }
}

/// A computer that answers every command with a menu is asked once, not
/// twice, and keeps its connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_computer_with_a_menu_gives_no_files() {
    let computer = Computer::start(Kind {
        menu: true,
        ..Kind::default()
    })
    .await;
    let server = computer.server_with(Duration::from_secs(2));
    let began = Instant::now();
    let error = server.files_way().await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::NoFiles), "{error:?}");
    assert!(
        began.elapsed() < Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    server.files_way().await.unwrap_err();
    assert_eq!(server.connects(), 1);
    assert_eq!(computer.world.commands.lock().unwrap().len(), 1);
}

// ---- another way may be another place -----------------------------------------

/// A computer whose SFTP and whose commands show different folders under
/// the same path, and both in use.
async fn two_views() -> Option<Computer> {
    if file_server().is_none() {
        eprintln!("SKIPPED: no sftp-server on this machine, so this test proved nothing");
        return None;
    }
    let computer = Computer::start(Kind::default()).await;
    for (root, mine) in [
        (&computer.world.shown, "over SFTP"),
        (&computer.world.home, "over commands"),
    ] {
        std::fs::create_dir(root.join("photos")).unwrap();
        std::fs::write(root.join("photos/both"), mine).unwrap();
        std::fs::write(root.join("photos").join(mine), mine).unwrap();
    }
    Some(computer)
}

impl Computer {
    fn offer(&self, offer: Offer) {
        *self.world.sftp.lock().unwrap() = offer;
    }

    /// As a new process begins, knowing what was kept, and with what it
    /// finds going to `kept`.
    fn knowing(&self, known: Option<FilesWay>, kept: &Arc<Mutex<Vec<FilesWay>>>) -> SshServer {
        let kept = Arc::clone(kept);
        let mut config = self
            .config(Duration::from_secs(20))
            .on_files_way(move |way| {
                kept.lock().unwrap().push(way);
                Ok(())
            });
        if let Some(way) = known {
            config = config.with_files_way(way);
        }
        SshServer::new(config).unwrap()
    }
}

/// Everything a store can be asked to do ends with `reason`.
async fn all_is_refused(store: &SshStore, reason: Reason) {
    let photos = p("photos");
    let both = p("photos/both");
    let errors = [
        store.list_all(&photos).await.unwrap_err(),
        store.walk_all(&photos).await.unwrap_err(),
        store.stat(&both).await.unwrap_err(),
        store.read(&both, None).await.err().unwrap(),
        store
            .write(&both, text("new"), WriteOptions::new())
            .await
            .unwrap_err(),
        store.delete(&both).await.unwrap_err(),
        store.rename(&both, &p("photos/x")).await.unwrap_err(),
        store.copy(&both, &p("photos/x")).await.unwrap_err(),
        store.create_dir(&p("photos/new")).await.unwrap_err(),
    ];
    for error in errors {
        assert_eq!(error.reason(), Some(reason), "{error:?}");
        assert_eq!(error.is_retryable(), reason == Reason::FilesFailed);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sftp_that_is_gone_is_not_replaced_by_commands() {
    let Some(computer) = two_views().await else {
        return;
    };
    computer.offer(Offer::Works);
    let (shown, home) = (tree(&computer.world.shown), tree(&computer.world.home));
    let kept = Arc::default();
    let first = computer.knowing(None, &kept);
    assert_eq!(first.files_way().await.unwrap(), FilesWay::Sftp);
    assert_eq!(*kept.lock().unwrap(), [FilesWay::Sftp]);
    let store = first.store_at(RelPath::root());
    assert_eq!(content(&store, "photos/both").await, b"over SFTP");
    // In the same process after the line was cut, and in the next one.
    first.close().await;
    for server in [first, computer.knowing(Some(FilesWay::Sftp), &kept)] {
        let store = server.store_at(RelPath::root());
        for (offer, reason) in [
            (Offer::Refused, Reason::FilesAnotherWay),
            (Offer::Broken, Reason::FilesFailed),
        ] {
            computer.offer(offer);
            server.close().await;
            all_is_refused(&store, reason).await;
        }
        // Back again, it goes on by itself.
        computer.offer(Offer::Works);
        assert_eq!(content(&store, "photos/both").await, b"over SFTP");
    }
    assert_eq!(kept.lock().unwrap().len(), 1);
    assert_eq!(tree(&computer.world.shown), shown);
    assert_eq!(tree(&computer.world.home), home);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn commands_that_are_gone_are_not_replaced_by_sftp() {
    let Some(computer) = two_views().await else {
        return;
    };
    let (shown, home) = (tree(&computer.world.shown), tree(&computer.world.home));
    let kept = Arc::default();
    for known in [None, Some(FilesWay::Commands), Some(FilesWay::SftpProgram)] {
        computer.offer(Offer::Refused);
        let server = computer.knowing(known, &kept);
        let store = server.store_at(RelPath::root());
        assert_eq!(content(&store, "photos/both").await, b"over commands");
        // SFTP is switched on: nothing changes as long as commands work.
        computer.offer(Offer::Works);
        server.close().await;
        assert_eq!(content(&store, "photos/both").await, b"over commands");
        computer.world.no_commands.store(true, Ordering::SeqCst);
        server.close().await;
        all_is_refused(&store, Reason::FilesAnotherWay).await;
        computer.world.no_commands.store(false, Ordering::SeqCst);
        server.close().await;
        assert_eq!(content(&store, "photos/both").await, b"over commands");
    }
    // Known, and changed for the one that sees the same.
    assert_eq!(
        *kept.lock().unwrap(),
        [FilesWay::Commands, FilesWay::Commands]
    );
    assert_eq!(tree(&computer.world.shown), shown);
    assert_eq!(tree(&computer.world.home), home);
}

/// What was found and could not be kept is not used.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_done_over_a_way_that_was_not_kept() {
    let computer = Computer::start(Kind::default()).await;
    let config = computer
        .config(Duration::from_secs(20))
        .on_files_way(|_| Err(ferry_store::Error::unreachable("the disk is full")));
    let store = SshServer::new(config).unwrap().store_at(RelPath::root());
    store.create_dir(&p("new")).await.unwrap_err();
    assert_eq!(computer.names(), Vec::<String>::new());
}

/// The file server Ferry starts and the commands begin in the same folder,
/// wherever that is, and through a link too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_two_ways_that_run_a_command_see_the_same() {
    if file_server().is_none() {
        eprintln!("SKIPPED: no sftp-server on this machine, so this test proved nothing");
        return;
    }
    let computer = Computer::start(Kind {
        program: true,
        ..Kind::default()
    })
    .await;
    std::fs::create_dir_all(computer.home().join("real/inside")).unwrap();
    std::fs::write(computer.home().join("real/inside/file"), "x").unwrap();
    std::os::unix::fs::symlink("real", computer.home().join("link")).unwrap();
    let absolute = computer.home().join("link").to_string_lossy().into_owned();
    for folder in ["", "~", "link", "~/real", &absolute] {
        let config = computer
            .config(Duration::from_secs(20))
            .with_folder(folder)
            .with_files_way(FilesWay::SftpProgram);
        let server = SshServer::new(config).unwrap();
        let store = server.store_at(RelPath::root());
        let mut seen = Vec::new();
        for gone in [false, true] {
            computer.world.no_program.store(gone, Ordering::SeqCst);
            server.close().await;
            let way = server.files_way().await.unwrap();
            assert_eq!(way == FilesWay::Commands, gone);
            let all = store.walk_all(&RelPath::root()).await.unwrap();
            let all: BTreeSet<String> = all.iter().map(|e| e.path.to_string()).collect();
            assert!(!all.is_empty());
            seen.push(all);
        }
        assert_eq!(seen[0], seen[1], "{folder:?}");
    }
}

// ---- one disk or two ----------------------------------------------------------

/// Folders that share a mount and are two disks all the same, as Btrfs has
/// them: `mv` would copy from one to the other and say nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disk_is_told_by_its_number_too_and_an_unknown_one_is_another() {
    let real = if cfg!(target_os = "macos") {
        "/usr/bin/stat"
    } else {
        "stat"
    };
    let stat = format!(
        "#!/bin/sh\ncase \"$2 $3\" in '%d '*volume2*) echo 99;; *) exec {real} \"$@\";; esac\n"
    );
    let stat = stat.replace("exec stat", "PATH=/usr/bin:/bin exec stat");
    for (kind, apart, together) in [
        (
            Kind {
                replaced: vec![("stat", stat)],
                ..Kind::default()
            },
            true,
            false,
        ),
        // Only df says it, or only stat.
        (
            Kind {
                broken: &["stat"],
                ..Kind::default()
            },
            false,
            false,
        ),
        (
            Kind {
                broken: &["df"],
                ..Kind::default()
            },
            false,
            false,
        ),
        // Neither.
        (
            Kind {
                broken: &["stat", "df"],
                ..Kind::default()
            },
            true,
            true,
        ),
    ] {
        let broken = kind.broken;
        let computer = Computer::start(kind).await;
        for folder in ["volume1/a/deep", "volume1/b", "volume2"] {
            std::fs::create_dir_all(computer.home().join(folder)).unwrap();
        }
        std::fs::write(computer.home().join("volume1/a/deep/file"), "x").unwrap();
        let store = computer.store();
        for (to, refused) in [("volume2/a", apart), ("volume1/b/a", together)] {
            let moved = store.rename(&p("volume1/a"), &p(to)).await;
            if refused {
                let error = moved.unwrap_err();
                assert!(error.is_another_disk(), "{broken:?} {to}: {error:?}");
                assert!(computer.home().join("volume1/a/deep/file").exists());
                assert!(!computer.home().join(to).exists());
            } else {
                moved.unwrap();
                store.rename(&p(to), &p("volume1/a")).await.unwrap();
            }
        }
        // In one folder there is one disk.
        store
            .rename(&p("volume1/a"), &p("volume1/c"))
            .await
            .unwrap();
    }
}

// ---- who can read what is on its way -----------------------------------------

/// A file only its owner may read is never open to others, not under its
/// temporary name either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_file_is_private_while_it_is_sent() {
    // Says what the file is before it gets its permissions. cp is one that
    // gives the new file whatever the account's files get.
    let chmod = "#!/bin/sh\nfor f do :; done\nls -l \"$f\" >>\"$HOME/../seen\"\nPATH=/usr/bin:/bin exec chmod \"$@\"\n";
    let cp = "#!/bin/sh\n[ \"$1\" = -p ] && shift\ncat \"$1\" >\"$2\"\n";
    for broken in [&[][..], &["scp"][..]] {
        let computer = Computer::start(Kind {
            broken,
            replaced: vec![("chmod", chmod.to_owned()), ("cp", cp.to_owned())],
            ..Kind::default()
        })
        .await;
        let store = computer.store();
        for (name, size) in [("small", 10), ("large", 100_000)] {
            let file = computer.home().join(name);
            std::fs::write(&file, "old").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            let body = Body::from_bytes(vec![b'x'; size]);
            store
                .write(&p(name), body, WriteOptions::new())
                .await
                .unwrap();
            store
                .copy(&p(name), &p(&format!("{name} 2")))
                .await
                .unwrap();
            for name in [name.to_owned(), format!("{name} 2")] {
                let mode = std::fs::metadata(computer.home().join(name)).unwrap();
                assert_eq!(mode.permissions().mode() & 0o777, 0o600);
            }
        }
        let seen = std::fs::read_to_string(computer.home().join("../seen")).unwrap();
        assert!(seen.lines().count() >= 3, "{seen}");
        for line in seen.lines() {
            assert!(line.starts_with("-rw-------"), "{broken:?}: {seen}");
        }
    }
}

// ---- what goes wrong ------------------------------------------------------------

type Tree = BTreeMap<String, Vec<u8>>;

fn tree(root: &Path) -> Tree {
    fn add(root: &Path, at: &Path, all: &mut Tree) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                all.insert(name, b"folder".to_vec());
                add(root, &path, all);
            } else {
                all.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut all = Tree::new();
    add(root, root, &mut all);
    all.retain(|name, _| !name.contains(".~tmp-"));
    all
}

#[derive(Clone, Copy, Debug)]
enum Step {
    New(usize),
    Over(usize),
    Rename,
    Delete,
    DeleteFolder,
    MakeFolder,
    Copy,
}

async fn take(store: &SshStore, step: Step) -> ferry_store::Result<()> {
    let body = |size| Body::from_bytes(Bytes::from(vec![b'n'; size]));
    match step {
        Step::New(size) => store
            .write(&p("new"), body(size), WriteOptions::new())
            .await
            .map(drop),
        Step::Over(size) => store
            .write(&p("old"), body(size), WriteOptions::new())
            .await
            .map(drop),
        Step::Rename => store.rename(&p("old"), &p("folder/moved")).await.map(drop),
        Step::Delete => store.delete(&p("old")).await,
        Step::DeleteFolder => store.delete(&p("empty")).await,
        Step::MakeFolder => store.create_dir(&p("made")).await,
        Step::Copy => store.copy(&p("old"), &p("copied")).await.map(drop),
    }
}

/// Cuts the line at one moment of a step. Whether there was still something
/// to cut.
async fn cut(broken: &'static [&'static str], step: Step, death: Death) -> bool {
    let computer = Computer::start(Kind {
        broken,
        ..Kind::default()
    })
    .await;
    let home = computer.home();
    std::fs::write(home.join("old"), "the old content").unwrap();
    std::fs::create_dir(home.join("folder")).unwrap();
    std::fs::create_dir(home.join("empty")).unwrap();
    let before = tree(home);
    let store = computer.store();
    store.stat(&p("old")).await.unwrap();
    computer.world.plan(death);
    let result = take(&store, step).await;
    let whole_run = computer.world.call_off();
    // What the computer was already told it may still do.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let now = tree(home);
    let mut done = before.clone();
    let old = b"the old content".to_vec();
    match step {
        Step::New(size) => drop(done.insert("new".into(), vec![b'n'; size])),
        Step::Over(size) => drop(done.insert("old".into(), vec![b'n'; size])),
        Step::Rename => {
            done.remove("old");
            done.insert("folder/moved".into(), old);
        }
        Step::Delete => drop(done.remove("old")),
        Step::DeleteFolder => drop(done.remove("empty")),
        Step::MakeFolder => drop(done.insert("made".into(), b"folder".to_vec())),
        Step::Copy => drop(done.insert("copied".into(), old)),
    }
    let place = format!("{step:?}, {broken:?}, {death:?}");
    match &result {
        Ok(()) => assert!(now == done, "{place}: said to be done"),
        Err(error) => {
            assert_eq!(error.kind(), ErrorKind::Unreachable, "{place}: {error:?}");
            assert!(now == before || now == done, "{place}: neither old nor new");
        }
    }
    if whole_run {
        result.unwrap();
    }
    !whole_run
}

/// The promise of SPEC §7 at its smallest: the line is cut before and after
/// every single thing the computer is told, and each time there is the old
/// state or the new one, whole, and nothing that was not done is said to be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_cut_at_any_moment_leaves_the_old_or_the_new() {
    let steps = [
        Step::New(5),
        Step::New(200_000),
        Step::Over(5),
        Step::Over(200_000),
        Step::Rename,
        Step::Delete,
        Step::DeleteFolder,
        Step::MakeFolder,
        Step::Copy,
    ];
    let mut plans = Vec::new();
    for broken in [&[][..], &["scp"][..]] {
        for step in steps {
            for death in [Death::Before as fn(usize) -> Death, Death::After] {
                plans.push(async move {
                    let mut cuts = 0;
                    while cut(broken, step, death(cuts)).await {
                        cuts += 1;
                        assert!(cuts < 200, "{step:?} never ends");
                    }
                    cuts
                });
            }
        }
    }
    let cuts: usize = futures_util::stream::iter(plans)
        .buffer_unordered(6)
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .sum();
    eprintln!("cut {cuts} times");
    assert!(cuts > 60, "only {cuts}");
}

/// A listing that did not come whole is an error and never a shorter one:
/// to a sync a missing name is a deleted file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn half_a_listing_is_no_listing() {
    for broken in [&[][..], &["stat"][..]] {
        for number in 0.. {
            assert!(number < 50);
            let computer = Computer::start(Kind {
                broken,
                ..Kind::default()
            })
            .await;
            for name in 0..300 {
                std::fs::write(computer.home().join(format!("{name}")), "x").unwrap();
            }
            let store = computer.store();
            store.stat(&RelPath::root()).await.unwrap();
            computer.world.plan(Death::After(number));
            let all = store.list_all(&RelPath::root()).await;
            let walked = store.walk_all(&RelPath::root()).await;
            let whole = computer.world.call_off();
            for found in [all, walked] {
                match found {
                    Ok(found) => assert_eq!(found.len(), 300),
                    Err(error) => assert_eq!(error.kind(), ErrorKind::Unreachable, "{error:?}"),
                }
            }
            if whole {
                break;
            }
        }
    }
}

/// A program that fails, in the ways programs do, in place of the real one.
async fn with_a_program(name: &'static str, text: &str) -> Computer {
    let real = ["/bin", "/usr/bin"]
        .iter()
        .map(|dir| format!("{dir}/{name}"))
        .find(|path| Path::new(path).exists())
        .unwrap();
    Computer::start(Kind {
        replaced: vec![(name, text.replace("REAL", &real))],
        ..Kind::default()
    })
    .await
}

/// A `find` that takes `+` and starts a program for each file all the same,
/// as OpenWrt's does.
const ONE_BY_ONE: &str =
    "#!/bin/sh\nfor a do shift; [ \"$a\" = + ] && a=';'; set -- \"$@\" \"$a\"; done\n";

/// The files are then handed over by `xargs`, or one by one without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_find_that_hands_over_one_by_one_lists_the_same() {
    for broken in [&[][..], &["xargs"][..]] {
        let computer = Computer::start(Kind {
            broken,
            replaced: vec![("find", format!("{ONE_BY_ONE}exec /usr/bin/find \"$@\"\n"))],
            ..Kind::default()
        })
        .await;
        std::fs::create_dir(computer.home().join("folder")).unwrap();
        let count = if broken.is_empty() { 3_000 } else { 50 };
        for name in 0..count {
            std::fs::write(computer.home().join(format!("folder/it's {name}\n")), "x").unwrap();
        }
        let store = computer.store();
        let began = Instant::now();
        assert_eq!(names(&store, &p("folder")).await.len(), count);
        assert_eq!(
            store.walk_all(&RelPath::root()).await.unwrap().len(),
            count + 1
        );
        eprintln!("{broken:?}: {count} files twice in {:?}", began.elapsed());
        assert_eq!(
            store.list_all(&p("gone")).await.unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_find_that_fails_half_way_is_an_error() {
    let piped = format!(
        "{ONE_BY_ONE}[ -e \"$HOME/trap\" ] || exec REAL \"$@\"\nREAL \"$@\" | head -c 2000\nkill -9 $$\n"
    );
    for script in [
        piped.as_str(),
        // It says so.
        "#!/bin/sh\nREAL \"$@\"\n[ -e \"$HOME/trap\" ] || exit 0\necho 'find: x: Input/output error' >&2; exit 1\n",
        // It is ended by the system and says nothing.
        "#!/bin/sh\n[ -e \"$HOME/trap\" ] || exec REAL \"$@\"\nREAL \"$@\" | head -c 2000\nkill -9 $$\n",
    ] {
        let computer = with_a_program("find", script).await;
        for name in 0..200 {
            std::fs::write(computer.home().join(format!("{name}")), "x").unwrap();
        }
        let store = computer.store();
        assert_eq!(names(&store, &RelPath::root()).await.len(), 200);
        std::fs::write(computer.home().join("trap"), "").unwrap();
        store.list_all(&RelPath::root()).await.unwrap_err();
        store.walk_all(&RelPath::root()).await.unwrap_err();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_that_cannot_be_read_is_an_error_in_a_walk() {
    let computer = Computer::start(Kind::default()).await;
    let locked = computer.home().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::write(locked.join("inside"), "x").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&locked).is_ok() {
        eprintln!("*** SKIPPED: this account may read everything ***");
        return;
    }
    let store = computer.store();
    let error = store.list_all(&p("locked")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error:?}");
    let error = store.walk_all(&RelPath::root()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error:?}");
    let error = store
        .write(&p("locked/new"), text("x"), WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Permission, "{error:?}");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// What was spoilt on its way is not given the file's name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_arrives_changed_is_thrown_away() {
    // Takes the file as it should and then changes one byte.
    let script = "#!/bin/sh\nREAL \"$@\"; s=$?\nfor f in \"$HOME\"/.~tmp-*; do \
                  [ -e \"$f\" ] && printf X | dd of=\"$f\" bs=1 seek=100 conv=notrunc 2>/dev/null; done\nexit $s\n";
    for program in ["scp", "cat"] {
        let broken: &[&str] = if program == "cat" { &["scp"] } else { &[] };
        let mut computer = with_a_program(program, script).await;
        if program == "cat" {
            let mut kind = computer.world.kind.clone();
            kind.broken = broken;
            computer = Computer::start(kind).await;
        }
        std::fs::write(computer.home().join("old"), "old").unwrap();
        let store = computer.store();
        let result = store
            .write(
                &p("old"),
                Body::from_bytes(Bytes::from(vec![b'n'; 100_000])),
                WriteOptions::new(),
            )
            .await;
        // scp changes it only when it ends, which is after it was looked at
        // and given its name or before: what counts is that what is said to
        // be done is right.
        if program == "cat" {
            let error = result.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Corrupt, "{error:?}");
            assert_eq!(content(&store, "old").await, b"old");
            assert_eq!(computer.names(), ["old"]);
        } else if result.is_ok() {
            assert_eq!(content(&store, "old").await, vec![b'n'; 100_000]);
        }
    }
}

/// A server allows only so many sessions on a connection, and a terminal
/// wants one too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn few_channels_are_enough() {
    for channels in [1, 2, 3] {
        let computer = Computer::start(Kind {
            channels,
            ..Kind::default()
        })
        .await;
        let store = Arc::new(computer.store());
        let writes = (0..12).map(|number| {
            let store = Arc::clone(&store);
            async move {
                let size = if number % 2 == 0 { 10 } else { 50_000 };
                store
                    .write(
                        &p(&format!("{number}")),
                        Body::from_bytes(Bytes::from(vec![1; size])),
                        WriteOptions::new(),
                    )
                    .await
                    .unwrap();
            }
        });
        // As many at a time as the layers let through.
        let began = Instant::now();
        futures_util::stream::iter(writes)
            .buffer_unordered(4)
            .collect::<Vec<_>>()
            .await;
        eprintln!("{channels} channels: 12 files in {:?}", began.elapsed());
        assert_eq!(
            names(&*store, &RelPath::root()).await.len(),
            12,
            "{channels}"
        );
    }
}

/// Large folders need no program for each file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_thousand_files_are_listed_in_one_go() {
    for broken in [&[][..], &["stat"][..]] {
        let computer = Computer::start(Kind {
            broken,
            ..Kind::default()
        })
        .await;
        for name in 0..10_000 {
            std::fs::write(computer.home().join(format!("file {name}.txt")), "x").unwrap();
        }
        let store = computer.store();
        store.stat(&RelPath::root()).await.unwrap();
        let told = computer.world.told.load(Ordering::SeqCst);
        let began = Instant::now();
        assert_eq!(names(&store, &RelPath::root()).await.len(), 10_000);
        eprintln!(
            "measured: 10,000 files listed, {broken:?}: {:?}",
            began.elapsed()
        );
        assert!(computer.world.told.load(Ordering::SeqCst) - told < 10);
        // A range from the middle of a file, and one beyond it.
        let whole: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(computer.home().join("ranges"), &whole).unwrap();
        for (from, length) in [(0, 10), (65_535, 3), (100_000, 150_000), (299_999, 1)] {
            let range = ByteRange::new(from, length);
            let part = collect_bytes(store.read(&p("ranges"), Some(range)).await.unwrap())
                .await
                .unwrap();
            let from = usize::try_from(from).unwrap();
            assert!(part[..] == whole[from..from + usize::try_from(length).unwrap()]);
        }
        assert!(computer.world.commands.lock().unwrap().len() < 12);
    }
}
