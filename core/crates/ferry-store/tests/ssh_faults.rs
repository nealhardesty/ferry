//! The SSH backend against a computer made for the test, in this process
//! (ARCHITECTURE §7.10, §13.3): one that writes down everything it is told,
//! and can die before or after any single request.
//!
//! It needs nothing, so a plain `cargo test` runs it. What a real OpenSSH
//! does is in `tests/ssh.rs`.

#![cfg(all(feature = "ssh", unix))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, missing_docs)]

use std::borrow::Cow;
use std::collections::HashMap;
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use ferry_store::backend::ssh::{self, SshConfig, SshCredentials, SshServer, SshStore};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::{Ability, Body, ErrorKind, Reason, RelPath, Store, WriteOptions};
use russh::keys::PrivateKey;
use russh::server::{Auth, ChannelOpenHandle, Msg, Response, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use russh_sftp::protocol::{
    Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle, SftpString,
    Status, StatusCode, Version,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Notify;

const USER: &str = "ann-of-the-test";
const PASSWORD: &str = "a-password-of-the-test";
const POSIX_RENAME: &str = "posix-rename@openssh.com";

/// How the computer lets somebody in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Door {
    Password,
    KeysOnly,
    /// Asks in its own words: this many hidden questions at once.
    Asks(usize),
    /// Cuts the line when a password arrives.
    Cuts,
}

/// When the computer dies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Death {
    /// Never does what this request asks.
    Before(usize),
    /// Does it, and never says so.
    After(usize),
}

struct World {
    door: Door,
    files: bool,
    replaces: bool,
    root: PathBuf,
    /// Everything that was asked, in order.
    told: Mutex<Vec<String>>,
    /// Everything that came, as it came over the line.
    raw: Mutex<Vec<u8>>,
    connections: AtomicUsize,
    /// File requests, counted from when the death was planned.
    requests: AtomicUsize,
    death: Mutex<Option<Death>>,
}

impl World {
    fn tell(&self, what: impl Into<String>) {
        self.told.lock().unwrap().push(what.into());
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }

    fn plan(&self, death: Death) {
        *self.death.lock().unwrap() = Some(death);
        self.requests.store(0, Ordering::SeqCst);
    }

    /// Whether the planned death is still to come, and there is none any
    /// more.
    fn call_off(&self) -> bool {
        self.death.lock().unwrap().take().is_some()
    }

    fn dies(&self, death: Death) -> bool {
        let mut planned = self.death.lock().unwrap();
        let now = *planned == Some(death);
        if now {
            *planned = None;
        }
        now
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
    async fn start(door: Door, files: bool, replaces: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let world = Arc::new(World {
            door,
            files,
            replaces,
            root: dir.path().to_owned(),
            told: Mutex::default(),
            raw: Mutex::default(),
            connections: AtomicUsize::new(0),
            requests: AtomicUsize::new(0),
            death: Mutex::new(None),
        });
        let key = ssh::make_key("").unwrap();
        let mut config = russh::server::Config::default();
        config.keys = vec![PrivateKey::from_openssh(key.private_key.as_str()).unwrap()];
        config.auth_rejection_time = Duration::from_millis(5);
        config.auth_rejection_time_initial = Some(Duration::ZERO);
        let kind = match door {
            Door::Password | Door::Cuts => MethodKind::Password,
            Door::KeysOnly => MethodKind::PublicKey,
            Door::Asks(_) => MethodKind::KeyboardInteractive,
        };
        config.methods = MethodSet::from(&[kind][..]);
        let config = Arc::new(config);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let all = Arc::clone(&world);
        let task = tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                all.connections.fetch_add(1, Ordering::SeqCst);
                let (inside, outside) = tokio::io::duplex(1 << 20);
                let gone = Arc::new(Notify::new());
                let guest = Guest {
                    world: Arc::clone(&all),
                    gone: Arc::clone(&gone),
                    channels: HashMap::new(),
                };
                let config = Arc::clone(&config);
                tokio::spawn(async move {
                    if let Ok(session) = russh::server::run_stream(config, inside, guest).await {
                        let _ = session.await;
                    }
                });
                let world = Arc::clone(&all);
                tokio::spawn(async move {
                    let (mut from, mut to) = client.into_split();
                    let (mut out, mut into) = tokio::io::split(outside);
                    let coming = async {
                        let mut buffer = vec![0; 32 * 1024];
                        while let Ok(n) = from.read(&mut buffer).await
                            && n > 0
                        {
                            world.raw.lock().unwrap().extend_from_slice(&buffer[..n]);
                            if into.write_all(&buffer[..n]).await.is_err() {
                                break;
                            }
                        }
                    };
                    tokio::select! {
                        () = gone.notified() => {}
                        () = coming => {}
                        _ = tokio::io::copy(&mut out, &mut to) => {}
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

    fn config(&self) -> SshConfig {
        SshConfig::new("127.0.0.1", USER, SshCredentials::password(PASSWORD))
            .with_port(self.port)
            .with_host_key(self.key.as_str())
            .with_timeouts(
                Duration::from_secs(5),
                Duration::from_secs(5),
                Duration::from_secs(5),
            )
    }

    fn server(&self) -> SshServer {
        SshServer::new(self.config()).unwrap()
    }

    fn store(&self) -> SshStore {
        self.server().store_at(RelPath::root())
    }

    fn connections(&self) -> usize {
        self.world.connections.load(Ordering::SeqCst)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.world.root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

struct Guest {
    world: Arc<World>,
    gone: Arc<Notify>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl russh::server::Handler for Guest {
    type Error = russh::Error;

    async fn auth_none(&mut self, user: &str) -> Result<Auth, Self::Error> {
        self.world.tell(format!("none {user}"));
        Ok(Auth::reject())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.world.tell(format!("password {user} {password}"));
        match self.world.door {
            Door::Cuts => {
                self.gone.notify_one();
                std::future::pending().await
            }
            Door::Password if password == PASSWORD => Ok(Auth::Accept),
            _ => Ok(Auth::reject()),
        }
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Door::Asks(questions) = self.world.door else {
            return Ok(Auth::reject());
        };
        let Some(response) = response else {
            let questions = vec![(Cow::Borrowed("Code: "), false); questions];
            return Ok(Auth::Partial {
                name: Cow::Borrowed(""),
                instructions: Cow::Borrowed(""),
                prompts: Cow::Owned(questions),
            });
        };
        let answers: Vec<Bytes> = response.collect();
        for answer in &answers {
            self.world
                .tell(format!("answer {}", String::from_utf8_lossy(answer)));
        }
        Ok(if answers == [Bytes::from_static(PASSWORD.as_bytes())] {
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
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    /// It runs no commands.
    async fn exec_request(
        &mut self,
        id: ChannelId,
        _command: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(id)
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp" || !self.world.files {
            return session.channel_failure(id);
        }
        let channel = self.channels.remove(&id).unwrap();
        session.channel_success(id)?;
        let disk = Disk {
            world: Arc::clone(&self.world),
            gone: Arc::clone(&self.gone),
            open: HashMap::new(),
            next: 0,
        };
        russh_sftp::server::run(channel.into_stream(), disk).await;
        Ok(())
    }
}

/// The computer's files: a folder of this one.
struct Disk {
    world: Arc<World>,
    gone: Arc<Notify>,
    open: HashMap<Vec<u8>, Opened>,
    next: u32,
}

enum Opened {
    File(std::fs::File),
    Folder(Option<Vec<File>>),
}

fn code(error: &std::io::Error) -> StatusCode {
    match error.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

fn done(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: String::new(),
        language_tag: String::new(),
    }
}

impl Disk {
    fn place(&self, path: &SftpString) -> PathBuf {
        let path = String::from_utf8(path.as_bytes().to_vec()).unwrap();
        let mut path = path.as_str();
        while let Some(rest) = path.strip_prefix("./").or_else(|| path.strip_prefix('/')) {
            path = rest;
        }
        self.world.root.join(if path == "." { "" } else { path })
    }

    /// Does one thing, unless the computer dies before or after it.
    async fn act<T>(
        &mut self,
        what: &str,
        act: impl FnOnce(&mut Self) -> std::io::Result<T>,
    ) -> Result<T, StatusCode> {
        let number = self.world.requests.fetch_add(1, Ordering::SeqCst);
        self.world.tell(what);
        if self.world.dies(Death::Before(number)) {
            self.gone.notify_one();
            std::future::pending::<()>().await;
        }
        let answer = act(self);
        if self.world.dies(Death::After(number)) {
            self.gone.notify_one();
            std::future::pending::<()>().await;
        }
        answer.map_err(|error| code(&error))
    }

    fn keep(&mut self, opened: Opened) -> SftpHandle {
        self.next += 1;
        let handle = self.next.to_be_bytes().to_vec();
        self.open.insert(handle.clone(), opened);
        SftpHandle::from(handle)
    }

    fn file(&self, handle: &SftpHandle) -> std::io::Result<&std::fs::File> {
        match self.open.get(handle.as_bytes()) {
            Some(Opened::File(file)) => Ok(file),
            _ => Err(std::io::Error::other("no such handle")),
        }
    }
}

fn set(file: &std::fs::File, attrs: &FileAttributes) -> std::io::Result<()> {
    if let Some(mode) = attrs.permissions {
        file.set_permissions(std::fs::Permissions::from_mode(mode & 0o777))?;
    }
    if let Some(time) = attrs.mtime {
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(u64::from(time)))?;
    }
    Ok(())
}

impl russh_sftp::server::Handler for Disk {
    type Error = StatusCode;

    fn unimplemented(&self) -> StatusCode {
        StatusCode::OpUnsupported
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, StatusCode> {
        let mut version = Version::new();
        if self.world.replaces {
            version
                .extensions
                .insert(POSIX_RENAME.to_owned(), "1".to_owned());
        }
        Ok(version)
    }

    async fn open(
        &mut self,
        id: u32,
        path: SftpString,
        flags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, StatusCode> {
        let handle = self
            .act("open", |disk| {
                let file = std::fs::OpenOptions::new()
                    .read(flags.contains(OpenFlags::READ))
                    .write(flags.contains(OpenFlags::WRITE))
                    .create_new(flags.contains(OpenFlags::EXCLUDE))
                    .open(disk.place(&path))?;
                Ok(disk.keep(Opened::File(file)))
            })
            .await?;
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, StatusCode> {
        self.act("close", |disk| {
            disk.open.remove(handle.as_bytes());
            Ok(done(id))
        })
        .await
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, StatusCode> {
        let data = self
            .act("read", |disk| {
                let mut data = vec![0; len as usize];
                let read = disk.file(&handle)?.read_at(&mut data, offset)?;
                data.truncate(read);
                Ok(data)
            })
            .await?;
        if data.is_empty() {
            return Err(StatusCode::Eof);
        }
        Ok(Data { id, data })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, StatusCode> {
        self.act("write", |disk| {
            disk.file(&handle)?.write_all_at(&data, offset)?;
            Ok(done(id))
        })
        .await
    }

    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.act("lstat", |disk| {
            let found = std::fs::symlink_metadata(disk.place(&path))?;
            Ok(Attrs {
                id,
                attrs: FileAttributes::from(&found),
            })
        })
        .await
    }

    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, StatusCode> {
        self.act("stat", |disk| {
            let found = std::fs::metadata(disk.place(&path))?;
            Ok(Attrs {
                id,
                attrs: FileAttributes::from(&found),
            })
        })
        .await
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, StatusCode> {
        self.act("fstat", |disk| {
            let found = disk.file(&handle)?.metadata()?;
            Ok(Attrs {
                id,
                attrs: FileAttributes::from(&found),
            })
        })
        .await
    }

    async fn realpath(&mut self, id: u32, _path: SftpString) -> Result<Name, StatusCode> {
        Ok(Name {
            id,
            files: vec![File::dummy("/")],
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: SftpString,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.act("setstat", |disk| {
            set(&std::fs::File::open(disk.place(&path))?, &attrs)?;
            Ok(done(id))
        })
        .await
    }

    async fn fsetstat(
        &mut self,
        id: u32,
        handle: SftpHandle,
        attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.act("fsetstat", |disk| {
            set(disk.file(&handle)?, &attrs)?;
            Ok(done(id))
        })
        .await
    }

    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, StatusCode> {
        let handle = self
            .act("opendir", |disk| {
                let mut files = Vec::new();
                for entry in std::fs::read_dir(disk.place(&path))? {
                    let entry = entry?;
                    files.push(File::new(
                        entry.file_name().into_string().unwrap(),
                        FileAttributes::from(&entry.metadata()?),
                    ));
                }
                Ok(disk.keep(Opened::Folder(Some(files))))
            })
            .await?;
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, StatusCode> {
        let files = match self.open.get_mut(handle.as_bytes()) {
            Some(Opened::Folder(files)) => files.take(),
            _ => None,
        };
        files
            .filter(|files| !files.is_empty())
            .map(|files| Name { id, files })
            .ok_or(StatusCode::Eof)
    }

    async fn remove(&mut self, id: u32, path: SftpString) -> Result<Status, StatusCode> {
        self.act("remove", |disk| {
            std::fs::remove_file(disk.place(&path))?;
            Ok(done(id))
        })
        .await
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: SftpString,
        _attrs: FileAttributes,
    ) -> Result<Status, StatusCode> {
        self.act("mkdir", |disk| {
            std::fs::create_dir(disk.place(&path))?;
            Ok(done(id))
        })
        .await
    }

    /// As OpenSSH's: it does not replace.
    async fn rename(
        &mut self,
        id: u32,
        from: SftpString,
        to: SftpString,
    ) -> Result<Status, StatusCode> {
        self.act("rename", |disk| {
            let (from, to) = (disk.place(&from), disk.place(&to));
            if to.symlink_metadata().is_ok() {
                return Err(std::io::Error::other("there is something"));
            }
            std::fs::rename(from, to)?;
            Ok(done(id))
        })
        .await
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, StatusCode> {
        if request != POSIX_RENAME || !self.world.replaces {
            return Err(StatusCode::OpUnsupported);
        }
        self.act("replace", |disk| {
            let (from, rest) = text(&data);
            let (to, _) = text(rest);
            std::fs::rename(disk.place(&from), disk.place(&to))?;
            Ok(Packet::Status(done(id)))
        })
        .await
    }
}

/// A string as SFTP writes it, and what follows it.
fn text(data: &[u8]) -> (SftpString, &[u8]) {
    let (length, rest) = data.split_at(4);
    let length = u32::from_be_bytes(length.try_into().unwrap()) as usize;
    let text = String::from_utf8(rest[..length].to_vec()).unwrap();
    (text.into(), &rest[length..])
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn body(text: &'static str) -> Body {
    Body::from_bytes(Bytes::from_static(text.as_bytes()))
}

fn holds(root: &Path, name: &str, text: &str) -> bool {
    std::fs::read_to_string(root.join(name)).is_ok_and(|found| found == text)
}

// ---- who it is ----------------------------------------------------------------

#[tokio::test]
async fn nobody_is_named_before_the_computers_key_is_accepted() {
    let computer = Computer::start(Door::Password, true, true).await;
    let none = SshConfig::new("127.0.0.1", USER, SshCredentials::password(PASSWORD))
        .with_port(computer.port);
    let error = SshServer::new(none).unwrap().sign_in().await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::HostKeyUnknown));
    assert_eq!(computer.connections(), 0);

    // Asking for the key, and meeting another one than the accepted.
    let found = ssh::host_key("127.0.0.1", computer.port, Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(found.key, computer.key);
    let other = ssh::make_key("").unwrap().public_key;
    let changed = SshServer::new(computer.config().with_host_key(other)).unwrap();
    let error = changed.sign_in().await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::HostKeyChanged));
    assert!(!error.is_retryable());
    assert!(changed.sign_in().await.is_err());
    assert_eq!(
        computer.connections(),
        2,
        "a changed key is not tried again"
    );

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(computer.world.told(), Vec::<String>::new());
    let raw = String::from_utf8_lossy(&computer.world.raw.lock().unwrap()).into_owned();
    assert!(raw.starts_with("SSH-2.0-"), "something was recorded");
    assert!(!raw.contains(USER) && !raw.contains(PASSWORD));

    // And with the right one the same recorder hears both.
    computer.server().sign_in().await.unwrap();
    let told = computer.world.told();
    assert!(
        told.contains(&format!("password {USER} {PASSWORD}")),
        "{told:?}"
    );
}

#[tokio::test]
async fn a_password_is_not_sent_where_it_is_not_taken() {
    let computer = Computer::start(Door::KeysOnly, true, true).await;
    let server = computer.server();
    for _ in 0..3 {
        let error = server.sign_in().await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert_eq!(error.reason(), Some(Reason::SignInMethod), "{error:?}");
    }
    assert_eq!(computer.world.told(), [format!("none {USER}")]);
}

#[tokio::test]
async fn one_question_gets_the_password_and_two_get_nothing() {
    let one = Computer::start(Door::Asks(1), true, true).await;
    one.server().sign_in().await.unwrap();
    assert!(one.world.told().contains(&format!("answer {PASSWORD}")));

    let two = Computer::start(Door::Asks(2), true, true).await;
    let error = two.server().sign_in().await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Auth);
    assert_eq!(error.reason(), Some(Reason::SignInMore), "{error:?}");
    let told = two.world.told().concat();
    assert!(!told.contains(PASSWORD), "{told}");
}

#[tokio::test]
async fn a_line_cut_at_the_password_twice_is_a_refusal() {
    let computer = Computer::start(Door::Cuts, true, true).await;
    let server = computer.server();
    let error = server.sign_in().await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable, "{error:?}");
    for _ in 0..4 {
        let error = server.sign_in().await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth, "{error:?}");
    }
    assert_eq!(computer.connections(), 2);
}

#[tokio::test]
async fn a_computer_without_files_says_so() {
    let computer = Computer::start(Door::Password, false, true).await;
    let error = computer.store().stat(&RelPath::root()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert_eq!(error.reason(), Some(Reason::NoFiles), "{error:?}");
}

// ---- a computer that dies -----------------------------------------------------

/// Replaces a file while the computer dies before, and after, each single
/// request in turn: the whole of what a cut line can do to a write.
async fn a_replacement_cut_anywhere(replaces: bool) {
    let mut finished = false;
    for number in 0..60 {
        for death in [Death::Before(number), Death::After(number)] {
            let computer = Computer::start(Door::Password, true, replaces).await;
            let root = computer.world.root.clone();
            std::fs::write(root.join("a.txt"), "the old one").unwrap();
            let store = computer.store();
            store.stat(&p("a.txt")).await.unwrap();
            assert_eq!(store.abilities().has(Ability::AtomicWrites), replaces);

            computer.world.plan(death);
            let options = WriteOptions::new();
            let written = store.write(&p("a.txt"), body("the new one"), options).await;
            let never_died = computer.world.call_off();
            match &written {
                Ok(_) => assert!(holds(&root, "a.txt", "the new one"), "{death:?}"),
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::Unreachable, "{death:?} {error:?}");
                }
            }
            let names = computer.names();
            let whole =
                holds(&root, "a.txt", "the old one") || holds(&root, "a.txt", "the new one");
            let aside = names
                .iter()
                .any(|name| name.contains(".~old-") && holds(&root, name, "the old one"));
            assert!(
                whole || (!replaces && !root.join("a.txt").exists() && aside),
                "{death:?} left {names:?}"
            );

            // With the computer back, what was begun is cleared away. The
            // old file under its other name is not: it may be all there is.
            store.stat(&RelPath::root()).await.unwrap();
            for _ in 0..50 {
                if !computer.names().iter().any(|name| name.contains(".~tmp-")) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let names = computer.names();
            assert!(
                !names.iter().any(|name| name.contains(".~tmp-")),
                "{death:?} left {names:?}"
            );
            if never_died {
                assert!(written.is_ok(), "{death:?} {written:?}");
                assert_eq!(names, ["a.txt"]);
                finished = true;
            }
        }
        if finished {
            assert!(number > 4, "a write takes more requests than {number}");
            return;
        }
    }
    panic!("a write of a few bytes takes more than sixty requests");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replacement_cut_anywhere_leaves_a_whole_file() {
    a_replacement_cut_anywhere(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn so_does_one_on_a_computer_that_cannot_replace() {
    a_replacement_cut_anywhere(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rename_without_an_answer_is_not_called_done() {
    let mut unanswered_once = false;
    for layered in [false, true] {
        for number in 0..12 {
            let computer = Computer::start(Door::Password, true, true).await;
            let root = computer.world.root.clone();
            std::fs::write(root.join("a.txt"), "text").unwrap();
            let store: Arc<dyn Store> = if layered {
                layer::stack(Arc::new(computer.store()), &LayerConfig::default())
            } else {
                Arc::new(computer.store())
            };
            store.stat(&p("a.txt")).await.unwrap();
            computer.world.plan(Death::After(number));
            let renamed = store.rename(&p("a.txt"), &p("b.txt")).await;
            let never_died = computer.world.call_off();
            if renamed.is_ok() {
                assert!(holds(&root, "b.txt", "text"));
            }
            // The rename itself was the last thing the computer heard. With
            // its answer come, what is lost later changes nothing.
            let unanswered = computer
                .world
                .told()
                .last()
                .is_some_and(|last| last == "rename");
            unanswered_once |= unanswered && !layered && !never_died;
            if !layered && !never_died && unanswered {
                let error = renamed.as_ref().unwrap_err();
                assert_eq!(error.kind(), ErrorKind::Unreachable, "{number}: {error:?}");
            }
            assert_eq!(computer.names().len(), 1, "one file, under one name");
            if never_died {
                renamed.unwrap();
                break;
            }
        }
    }
    assert!(unanswered_once, "the case was met");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_file_never_replaces_one_that_came_meanwhile() {
    for replaces in [true, false] {
        let computer = Computer::start(Door::Password, true, replaces).await;
        let root = computer.world.root.clone();
        let store = computer.store();
        let there = root.join("a.txt");
        // Another program puts a file there while the content is on its way.
        let content = futures_util::stream::once(async move {
            std::fs::write(there, "theirs").unwrap();
            Ok(Bytes::from_static(b"ours"))
        });
        let error = store
            .write(
                &p("a.txt"),
                Body::from_stream(content),
                WriteOptions::new().if_absent(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Conflict, "{error:?}");
        assert!(holds(&root, "a.txt", "theirs"));
        assert_eq!(computer.names(), ["a.txt"]);
    }
}
