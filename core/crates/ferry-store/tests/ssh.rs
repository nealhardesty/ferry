//! The SSH backend against real servers (ARCHITECTURE §7.10, §13.2):
//! OpenSSH in the containers of `make stores-up`.
//!
//! Every test here is ignored by default and says what it needs; `make
//! test-stores` runs them. What needs a server that misbehaves on purpose is
//! in `tests/ssh_faults.rs`, against one made for it.
//!
//! Each test works in a folder of its own and removes it.

#![cfg(feature = "ssh")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    clippy::panic,
    missing_docs
)]

mod net_support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::ssh::{
    self, FilesWay, SshConfig, SshCredentials, SshServer, SshStore, TerminalEvent, TerminalInput,
    TerminalOutput,
};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::testing::conformance;
use ferry_store::{
    Ability, Body, ByteRange, Entry, EntryKind, ErrorKind, NameViolation, Reason, RelPath, Store,
    Timestamp, WriteOptions, remove_tree,
};
use futures_util::{StreamExt, stream};
use net_support::{setting, unique};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const PATIENCE: Duration = Duration::from_secs(10);

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn port(name: &str) -> u16 {
    setting(name).parse().unwrap()
}

fn host() -> String {
    setting("FERRY_TEST_SSH_HOST")
}

/// The account of a server, its key accepted.
async fn config_for(port: u16, user: &str, credentials: SshCredentials) -> SshConfig {
    let key = ssh::host_key(&host(), port, PATIENCE).await.unwrap();
    assert!(key.fingerprint.starts_with("SHA256:"), "{key:?}");
    SshConfig::new(host(), user, credentials)
        .with_port(port)
        .with_host_key(key.key)
}

fn password() -> SshCredentials {
    SshCredentials::password(setting("FERRY_TEST_SSH_PASSWORD"))
}

async fn config(port_name: &str) -> SshConfig {
    config_for(port(port_name), &setting("FERRY_TEST_SSH_USER"), password()).await
}

async fn server(port_name: &str) -> SshServer {
    SshServer::new(config(port_name).await).unwrap()
}

async fn folder_on(server: &SshServer, name: &str) -> (String, SshStore) {
    let name = unique(name);
    let top = server.store_at(RelPath::root());
    top.create_dir(&p(&name)).await.unwrap();
    let store = server.store_at(p(&name));
    (name, store)
}

async fn remove(server: &SshServer, name: &str) {
    remove_tree(&server.store_at(RelPath::root()), &p(name))
        .await
        .unwrap();
}

/// What a command printed.
async fn run(server: &SshServer, folder: &str, command: &str) -> String {
    let output = server
        .run_in(Some(&p(folder)), command)
        .await
        .unwrap()
        .expect("a shell");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn text(body: &'static str) -> Body {
    Body::from_bytes(Bytes::from_static(body.as_bytes()))
}

async fn content(store: &dyn Store, path: &str) -> String {
    let bytes = ferry_store::collect_bytes(store.read(&p(path), None).await.unwrap())
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn names(store: &dyn Store, dir: &str) -> BTreeSet<String> {
    let dir = if dir.is_empty() {
        RelPath::root()
    } else {
        p(dir)
    };
    let entries: Vec<Entry> = ferry_store::collect_entries(store.list(&dir).await.unwrap())
        .await
        .unwrap();
    entries.iter().map(|e| e.name().to_owned()).collect()
}

/// A TCP relay that can be cut or silenced while it is in use.
struct Wire {
    port: u16,
    /// 0 passes, 1 cuts what there is and refuses what comes, 2 is silent.
    state: Arc<AtomicU8>,
    connections: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Wire {
    async fn to(target: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(AtomicU8::new(0));
        let connections = Arc::new(AtomicUsize::new(0));
        let (flag, count) = (Arc::clone(&state), Arc::clone(&connections));
        let upstream = format!("{}:{target}", host());
        let task = tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                if flag.load(Ordering::SeqCst) == 1 {
                    continue;
                }
                let server = tokio::net::TcpStream::connect(&upstream).await.unwrap();
                let flag = Arc::clone(&flag);
                tokio::spawn(async move {
                    let (mut cr, mut cw) = client.into_split();
                    let (mut sr, mut sw) = server.into_split();
                    let (one, two) = (Arc::clone(&flag), flag);
                    tokio::select! {
                        () = relay(&mut cr, &mut sw, &one) => {}
                        () = relay(&mut sr, &mut cw, &two) => {}
                    }
                });
            }
        });
        Self {
            port,
            state,
            connections,
            task,
        }
    }

    fn pass(&self) {
        self.state.store(0, Ordering::SeqCst);
    }

    fn cut(&self) {
        self.state.store(1, Ordering::SeqCst);
    }

    fn silence(&self) {
        self.state.store(2, Ordering::SeqCst);
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn relay(
    from: &mut (impl AsyncReadExt + Unpin),
    to: &mut (impl AsyncWriteExt + Unpin),
    state: &AtomicU8,
) {
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let read = tokio::time::timeout(Duration::from_millis(20), from.read(&mut buffer)).await;
        match state.load(Ordering::SeqCst) {
            1 => return,
            // Silent for good: this connection never speaks again.
            2 => {
                std::future::pending::<()>().await;
            }
            _ => {}
        }
        match read {
            Err(_) => {}
            Ok(Ok(0) | Err(_)) => return,
            Ok(Ok(n)) => {
                if to.write_all(&buffer[..n]).await.is_err() {
                    return;
                }
            }
        }
    }
}

// ---- conformance --------------------------------------------------------------

async fn conforms(name: &str, port_name: &str) -> SshStore {
    let server = server(port_name).await;
    let (folder, store) = folder_on(&server, "conf").await;
    let probed = store.probe().await.unwrap();
    for check in &probed.checks {
        eprintln!(
            "  {:<24} declared {:<5} {:?}: {}",
            check.ability.code(),
            check.declared,
            check.outcome,
            check.note
        );
    }
    let store = store.with_probed(&probed);
    let again = store.probe().await.unwrap();
    let surprises: Vec<_> = again.surprises().collect();
    assert!(surprises.is_empty(), "{surprises:?}");
    let report = conformance::run(&store).await;
    eprintln!("--- conformance: {name}\n{report}");
    report.assert_passed();
    let stacked = layer::stack(Arc::new(store.clone()), &LayerConfig::default());
    let report = conformance::run(&*stacked).await;
    eprintln!("--- conformance: {name}, through the layers\n{report}");
    report.assert_passed();
    assert_eq!(names(&store, "").await, BTreeSet::new(), "left behind");
    assert_eq!(server.connects(), 1, "one connection for all of it");
    remove(&server, &folder).await;
    store
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn openssh_passes_the_conformance_suite() {
    let store = conforms("OpenSSH", "FERRY_TEST_SSH_PORT").await;
    for ability in [
        Ability::AtomicWrites,
        Ability::WriteIfAbsent,
        Ability::Copy,
        Ability::Usage,
        Ability::CaseSensitive,
    ] {
        assert!(store.abilities().has(ability), "{ability:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_server_without_openssh_s_additions_passes_it_and_promises_less() {
    let store = conforms("no additions", "FERRY_TEST_SSH_PLAIN_PORT").await;
    for ability in [Ability::AtomicWrites, Ability::Copy, Ability::Usage] {
        assert!(!store.abilities().has(ability), "{ability:?}");
    }
    assert!(store.abilities().has(Ability::WriteIfAbsent));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_server_for_files_only_passes_it_and_gives_no_terminal() {
    conforms("files only", "FERRY_TEST_SSH_FILES_PORT").await;
    let server = server("FERRY_TEST_SSH_FILES_PORT").await;
    assert!(!server.has_shell().await.unwrap());
    let error = server.terminal(None, 80, 24).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert_eq!(error.reason(), Some(Reason::NoShell));
    // And its files still work on the same connection.
    server
        .store_at(RelPath::root())
        .stat(&RelPath::root())
        .await
        .unwrap();
    assert_eq!(server.connects(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_server_without_files_says_so_and_still_gives_a_terminal() {
    let server = server("FERRY_TEST_SSH_NOFILES_PORT").await;
    let store = server.store_at(RelPath::root());
    for _ in 0..2 {
        let began = Instant::now();
        let error = store.stat(&RelPath::root()).await.unwrap_err();
        assert_eq!(error.reason(), Some(Reason::NoFiles), "{error:?}");
        assert!(!error.is_retryable());
        assert!(began.elapsed() < Duration::from_secs(5), "said at once");
    }
    let (mut output, input) = server.terminal(None, 80, 24).await.unwrap();
    type_in(&input, "echo here-$((40+2))").await;
    until(&mut output, "here-42").await;
}

/// Two disks under one home folder, as a Raspberry Pi has with one on USB.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_place_on_another_disk_is_said_to_be() {
    for name in ["FERRY_TEST_SSH_PORT", "FERRY_TEST_SSH_PLAIN_PORT"] {
        let server = server(name).await;
        let store = server.store_at(p("disks"));
        let (here, there) = (unique("here"), format!("usb/{}", unique("there")));
        store.create_dir(&p(&here)).await.unwrap();
        let file = p(&here).join("a.txt").unwrap();
        store
            .write(&file, text("content"), WriteOptions::new())
            .await
            .unwrap();
        for (from, to) in [
            (&file, format!("{there}/a.txt")),
            (&p(&here), format!("{there}/folder")),
        ] {
            let error = store.rename(from, &p(&to)).await.unwrap_err();
            assert!(error.is_another_disk(), "{name}: {error:?}");
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            assert!(!error.is_retryable());
        }
        assert_eq!(content(&store, file.as_str()).await, "content");
        // The disk's own folder stays, whatever the server says about it.
        let moved = p(&unique("moved"));
        store.rename(&p("usb"), &moved).await.unwrap_err();
        assert!(names(&store, "").await.contains("usb"), "{name}");
        // A name that is taken is that, and not another disk.
        let taken = p(&format!("{there}/a.txt"));
        store
            .write(&taken, text("other"), WriteOptions::new())
            .await
            .unwrap();
        let error = store.rename(&file, &taken).await.unwrap_err();
        assert_eq!(error.reason(), Some(Reason::AlreadyExists));
        for folder in [&here, &there] {
            remove_tree(&store, &p(folder)).await.unwrap();
        }
    }
}

// ---- who it is, and signing in ------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn without_the_accepted_key_nothing_is_used() {
    let port = port("FERRY_TEST_SSH_PORT");
    let wire = Wire::to(port).await;
    let none = SshConfig::new(host(), "ferry", password()).with_port(wire.port);
    let error = SshServer::new(none).unwrap().sign_in().await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::HostKeyUnknown));
    assert_eq!(error.kind(), ErrorKind::Auth);
    assert_eq!(wire.connections(), 0, "not even connected to");

    let other = ssh::make_key("").unwrap().public_key;
    let away = Wire::to(port).await;
    let changed = SshConfig::new(host(), "ferry", password())
        .with_port(wire.port)
        .with_away_host("localhost")
        .with_host_key(other);
    let server = SshServer::new(changed).unwrap();
    for _ in 0..3 {
        let error = server.sign_in().await.unwrap_err();
        assert_eq!(error.reason(), Some(Reason::HostKeyChanged));
        assert_eq!(error.kind(), ErrorKind::Auth);
        assert!(!error.is_retryable());
    }
    assert_eq!(wire.connections(), 1, "asked once, and no other address");
    assert_eq!(away.connections(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_wrong_password_is_tried_once_until_a_person_asks_again() {
    for name in ["FERRY_TEST_SSH_PORT", "FERRY_TEST_SSH_ASK_PORT"] {
        let wire = Wire::to(port(name)).await;
        let config = config_for(
            wire.port,
            "ferry",
            SshCredentials::password("not-the-password"),
        )
        .await;
        let before = wire.connections();
        let server = SshServer::new(config).unwrap();
        let store = layer::stack(
            Arc::new(server.store_at(RelPath::root())),
            &LayerConfig::default(),
        );
        for _ in 0..4 {
            let error = store.stat(&RelPath::root()).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Auth, "{error:?}");
            assert!(!format!("{error:?}{error}").contains("not-the-password"));
        }
        assert_eq!(wire.connections() - before, 1, "{name}");
        server.ask_again().await;
        assert!(server.sign_in().await.is_err());
        assert_eq!(wire.connections() - before, 2, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_server_that_asks_in_its_own_words_gets_the_password() {
    let server = server("FERRY_TEST_SSH_ASK_PORT").await;
    let info = server.sign_in().await.unwrap();
    assert!(!info.away);
    assert!(info.peer.ip().is_loopback());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn keys_sign_in_and_an_unknown_one_is_refused() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let store = server.store_at(RelPath::root());
    let mut keys = vec![ssh::make_key("ferry test").unwrap()];
    let dir = tempfile::tempdir().unwrap();
    for (kind, bits) in [("rsa", "3072"), ("ecdsa", "256")] {
        let made = std::process::Command::new("ssh-keygen")
            .current_dir(dir.path())
            .args(["-q", "-t", kind, "-b", bits, "-N", "", "-f", kind])
            .status();
        if !made.is_ok_and(|status| status.success()) {
            eprintln!("skipped: no ssh-keygen to make a key of kind {kind}");
            continue;
        }
        let text = std::fs::read_to_string(dir.path().join(kind)).unwrap();
        keys.push(ssh::read_key(&text, None).unwrap());
    }
    let port = port("FERRY_TEST_SSH_PORT");
    for key in &keys {
        let credentials = SshCredentials::key(key.private_key.as_str());
        let config = config_for(port, "ferry", credentials).await;
        let _ = store.delete(&p(".ssh/authorized_keys")).await;
        let error = SshServer::new(config.clone())
            .unwrap()
            .sign_in()
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Auth, "{}", key.kind);
        store
            .write(
                &p(".ssh/authorized_keys"),
                Body::from_bytes(format!("{}\n", key.public_key)),
                WriteOptions::new(),
            )
            .await
            .unwrap();
        SshServer::new(config)
            .unwrap()
            .sign_in()
            .await
            .unwrap_or_else(|error| panic!("{}: {error:?}", key.kind));
    }
    // A server that takes passwords only is not shown a key.
    let config = config_for(
        self::port("FERRY_TEST_SSH_ASK_PORT"),
        "ferry",
        SshCredentials::key(keys[0].private_key.as_str()),
    )
    .await;
    let error = SshServer::new(config).unwrap().sign_in().await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Auth, "{error:?}");
    remove(&server, ".ssh").await;
}

// ---- writing, and what goes wrong ---------------------------------------------

/// A body of `size` bytes that says when a part of it was asked for.
fn slow_body(size: usize, half: Arc<tokio::sync::Notify>) -> Body {
    let pieces = size / 65_536;
    Body::from_stream(stream::unfold(0_usize, move |at| {
        let half = Arc::clone(&half);
        async move {
            if at == pieces {
                return None;
            }
            if at == pieces / 2 {
                half.notify_one();
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Some((Ok(Bytes::from(vec![b'n'; 65_536])), at + 1))
        }
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_line_cut_in_the_middle_of_a_write_leaves_the_old_file_whole() {
    for name in ["FERRY_TEST_SSH_PORT", "FERRY_TEST_SSH_PLAIN_PORT"] {
        let direct = server(name).await;
        let (folder, looking) = folder_on(&direct, "cut").await;
        let wire = Wire::to(port(name)).await;
        let through = SshServer::new(config(name).await.with_port(wire.port)).unwrap();
        let store = through.store_at(p(&folder));
        store
            .write(&p("a.txt"), text("the old one"), WriteOptions::new())
            .await
            .unwrap();

        let half = Arc::new(tokio::sync::Notify::new());
        let body = slow_body(4 * 1024 * 1024, Arc::clone(&half));
        let path = p("a.txt");
        let writing = store.write(&path, body, WriteOptions::new());
        let cutting = async {
            half.notified().await;
            wire.cut();
        };
        let (written, ()) = tokio::join!(writing, cutting);
        let error = written.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unreachable, "{error:?}");
        assert_eq!(content(&looking, "a.txt").await, "the old one");

        // While the line is down that is what is said, and when it is back
        // the store works again and what was left is taken away.
        let error = store.stat(&p("a.txt")).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Unreachable);
        wire.pass();
        assert_eq!(content(&store, "a.txt").await, "the old one");
        let only = BTreeSet::from(["a.txt".to_owned()]);
        for _ in 0..50 {
            if names(&looking, "").await == only {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(names(&looking, "").await, only, "{name}");
        remove(&direct, &folder).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn silence_is_a_timeout_and_the_next_call_connects_again() {
    let wire = Wire::to(port("FERRY_TEST_SSH_PORT")).await;
    let config = config("FERRY_TEST_SSH_PORT")
        .await
        .with_port(wire.port)
        .with_timeouts(
            Duration::from_secs(3),
            Duration::from_secs(3),
            Duration::from_secs(2),
        );
    let server = SshServer::new(config).unwrap();
    let store = server.store_at(RelPath::root());
    store.stat(&RelPath::root()).await.unwrap();
    wire.silence();
    let began = Instant::now();
    let error = store.stat(&RelPath::root()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unreachable);
    assert_eq!(error.reason(), Some(Reason::Timeout));
    assert!(began.elapsed() < Duration::from_secs(6));
    wire.pass();
    store.stat(&RelPath::root()).await.unwrap();
    assert_eq!(server.connects(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_full_disk_is_quota_and_the_old_file_stays() {
    let server = server("FERRY_TEST_SSH_FULL_PORT").await;
    let (folder, store) = folder_on(&server, "full").await;
    store
        .write(&p("a.txt"), text("the old one"), WriteOptions::new())
        .await
        .unwrap();
    let big = || Body::from_bytes(vec![7_u8; 9 * 1024 * 1024]);
    for options in [
        WriteOptions::new(),
        WriteOptions::new().expect_size(9 * 1024 * 1024),
    ] {
        let error = store.write(&p("a.txt"), big(), options).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Quota, "{error:?}");
        assert!(!error.is_retryable());
    }
    assert_eq!(content(&store, "a.txt").await, "the old one");
    assert_eq!(names(&store, "").await.len(), 1, "what was begun is gone");
    // A copy on the computer meets the same wall.
    store
        .write(
            &p("half"),
            Body::from_bytes(vec![1_u8; 5 * 1024 * 1024]),
            WriteOptions::new(),
        )
        .await
        .unwrap();
    let error = store.copy(&p("half"), &p("other")).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Quota, "{error:?}");
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn what_the_account_may_not_do_is_permission() {
    let config = config("FERRY_TEST_SSH_PORT").await.with_folder("/");
    let server = SshServer::new(config).unwrap();
    let store = server.store_at(RelPath::root());
    assert!(names(&store, "").await.contains("etc"));
    let refused = |error: ferry_store::Error| {
        assert_eq!(error.kind(), ErrorKind::Permission, "{error:?}");
        assert!(!error.is_retryable());
    };
    refused(store.list(&p("root")).await.err().unwrap());
    refused(store.read(&p("etc/shadow"), None).await.err().unwrap());
    refused(
        store
            .write(&p("etc/ferry"), text("x"), WriteOptions::new())
            .await
            .unwrap_err(),
    );
    refused(
        store
            .write(&p("etc/passwd"), text("x"), WriteOptions::new())
            .await
            .unwrap_err(),
    );
    refused(store.create_dir(&p("etc/ferry")).await.unwrap_err());
    refused(store.delete(&p("etc/passwd")).await.unwrap_err());
    refused(
        store
            .rename(&p("etc/passwd"), &p("tmp/passwd"))
            .await
            .unwrap_err(),
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_folder_that_is_not_there_is_not_found() {
    let config = config("FERRY_TEST_SSH_PORT").await.with_folder("no/such");
    let store = SshServer::new(config).unwrap().store_at(RelPath::root());
    let error = store.stat(&RelPath::root()).await.unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound, "{error:?}");
    let error = store
        .write(&p("a"), text("x"), WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound, "{error:?}");
}

// ---- names, links, and what is no file ----------------------------------------

const NAMES: [&str; 14] = [
    "two words",
    " lead and trail ",
    "it's",
    "a\"b",
    "$(touch pwned)",
    "`touch pwned`",
    "-rf",
    "--",
    "a;touch pwned",
    "back\\slash",
    "new\nline",
    "ends in a line break\n",
    "*?[a]{b,c}~",
    "grüße 日本 🙂",
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn any_name_is_kept_and_reaches_the_shell_whole() {
    for user in [
        "ferry",
        "ferry-zsh",
        "ferry-fish",
        "ferry-tcsh",
        "ferry-dash",
    ] {
        let config = config_for(port("FERRY_TEST_SSH_PORT"), user, password()).await;
        let server = SshServer::new(config).unwrap();
        let (folder, store) = folder_on(&server, "names").await;
        for name in NAMES {
            store.create_dir(&p(name)).await.unwrap();
            let inside = p(name).join("f").unwrap();
            store
                .write(&inside, text("here"), WriteOptions::new())
                .await
                .unwrap();
            let shown = run(&server, &format!("{folder}/{name}"), "cat f").await;
            assert_eq!(shown, "here", "{user} {name:?}");
        }
        let expected: BTreeSet<String> = NAMES.iter().map(|&name| name.to_owned()).collect();
        assert_eq!(names(&store, "").await, expected, "{user}");
        for name in NAMES {
            let moved = p(name).join(name).unwrap();
            store
                .rename(&p(name).join("f").unwrap(), &moved)
                .await
                .unwrap();
            assert_eq!(content(&store, moved.as_str()).await, "here");
        }
        remove(&server, &folder).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_name_that_is_not_utf_8_is_left_out_and_not_lost() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "bytes").await;
    run(
        &server,
        &folder,
        "mkdir d; echo x > \"d/a$(echo /w== | base64 -d)b\"; echo y > d/good",
    )
    .await;
    assert_eq!(
        names(&store, "d").await,
        BTreeSet::from(["good".to_owned()])
    );
    store.delete(&p("d/good")).await.unwrap();
    let error = store.delete(&p("d")).await.unwrap_err();
    assert_eq!(error.reason(), Some(Reason::FolderNotEmpty));
    run(&server, &folder, "rm -r d").await;
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_name_too_long_is_said_to_be() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "long").await;
    let most = "m".repeat(255);
    store
        .write(&p(&most), text("x"), WriteOptions::new())
        .await
        .unwrap();
    let error = store
        .write(&p(&"m".repeat(256)), text("x"), WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(
        error.reason(),
        Some(Reason::Name(NameViolation::NameTooLong)),
        "{error:?}"
    );
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn links_are_shown_and_never_followed() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "links").await;
    run(
        &server,
        &folder,
        "ln -s /etc out; ln -s /etc/passwd file; ln -s nowhere dead; mkdir d; ln -s ../.. d/up; mkfifo pipe",
    )
    .await;
    for name in ["out", "file", "dead", "d/up"] {
        let entry = store.stat(&p(name)).await.unwrap();
        assert_eq!(entry.kind, EntryKind::Link, "{name}");
    }
    let link = |error: ferry_store::Error| {
        assert_eq!(error.reason(), Some(Reason::IsALink), "{error:?}");
    };
    link(store.list(&p("out")).await.err().unwrap());
    link(store.stat(&p("out/passwd")).await.unwrap_err());
    link(store.read(&p("file"), None).await.err().unwrap());
    link(store.read(&p("out/passwd"), None).await.err().unwrap());
    link(store.read(&p("d/up/x"), None).await.err().unwrap());
    link(store.create_dir(&p("out/x")).await.unwrap_err());
    link(
        store
            .write(&p("out/x"), text("x"), WriteOptions::new())
            .await
            .unwrap_err(),
    );
    link(
        store
            .write(&p("file"), text("x"), WriteOptions::new())
            .await
            .unwrap_err(),
    );
    link(
        store
            .set_modified(&p("file"), Timestamp::from_secs(1))
            .await
            .unwrap_err(),
    );
    link(store.rename(&p("d"), &p("out/d")).await.unwrap_err());

    // A pipe would keep whoever opens it waiting.
    let read = tokio::time::timeout(Duration::from_secs(5), store.read(&p("pipe"), None))
        .await
        .expect("does not wait at a pipe");
    assert_eq!(read.err().unwrap().kind(), ErrorKind::Unsupported);

    // A link can be renamed and deleted, and what it points to stays.
    store.rename(&p("dead"), &p("dead2")).await.unwrap();
    for name in ["out", "file", "dead2", "d/up", "pipe"] {
        store.delete(&p(name)).await.unwrap();
    }
    assert_eq!(
        run(&server, &folder, "test -s /etc/passwd && echo yes").await,
        "yes\n"
    );
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_replaced_file_keeps_its_permissions() {
    for name in ["FERRY_TEST_SSH_PORT", "FERRY_TEST_SSH_PLAIN_PORT"] {
        let server = server(name).await;
        let (folder, store) = folder_on(&server, "modes").await;
        run(
            &server,
            &folder,
            "echo a > f; chmod 640 f; echo b > g; chmod 777 g",
        )
        .await;
        for file in ["f", "g"] {
            store
                .write(&p(file), text("new"), WriteOptions::new())
                .await
                .unwrap();
        }
        let modes = run(&server, &folder, "ls -l f g | cut -c 1-10").await;
        assert_eq!(modes, "-rw-r-----\n-rwxrwxrwx\n", "{name}");
        remove(&server, &folder).await;
    }
}

// ---- one connection, two addresses --------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn everything_at_once_uses_one_connection() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let calls = (0..12).map(|index| {
        let server = server.clone();
        async move {
            let store = server.store_at(RelPath::root());
            if index % 3 == 0 {
                assert!(server.has_shell().await.unwrap());
            }
            store.stat(&RelPath::root()).await.unwrap();
        }
    });
    futures_util::future::join_all(calls).await;
    assert_eq!(server.connects(), 1);
    server.close().await;
    server
        .store_at(RelPath::root())
        .stat(&RelPath::root())
        .await
        .unwrap();
    assert_eq!(server.connects(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn the_away_address_is_used_when_home_does_not_answer() {
    let key = ssh::host_key(&host(), port("FERRY_TEST_SSH_PORT"), PATIENCE)
        .await
        .unwrap();
    // An address of documentation (RFC 5737), where nothing answers.
    let config = SshConfig::new("192.0.2.1", "ferry", password())
        .with_port(port("FERRY_TEST_SSH_PORT"))
        .with_host_key(key.key)
        .with_away_host(host())
        .with_timeouts(
            Duration::from_millis(800),
            Duration::from_secs(10),
            Duration::from_secs(30),
        );
    let server = SshServer::new(config).unwrap();
    let info = server.sign_in().await.unwrap();
    assert!(info.away);
    assert_eq!(info.host, host());
    // The one that answered goes first the next time.
    server.close().await;
    let began = Instant::now();
    assert!(server.sign_in().await.unwrap().away);
    assert!(began.elapsed() < Duration::from_millis(700));
}

// ---- the terminal -------------------------------------------------------------

/// Reads until the text was shown, and returns everything up to there.
async fn until(output: &mut TerminalOutput, wanted: &str) -> String {
    let mut shown = String::new();
    let reading = async {
        while !shown.contains(wanted) {
            match output.next().await {
                Some(TerminalEvent::Output(bytes)) => {
                    shown.push_str(&String::from_utf8_lossy(&bytes));
                }
                other => panic!("{other:?} before {wanted:?}"),
            }
        }
    };
    let done = tokio::time::timeout(Duration::from_secs(15), reading).await;
    assert!(done.is_ok(), "{wanted:?} was never shown");
    shown
}

async fn type_in(input: &TerminalInput, line: &str) {
    input.send(Bytes::from(format!("{line}\n"))).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_terminal_has_a_size_a_folder_and_an_end() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "term").await;
    store.create_dir(&p("it's $(here)")).await.unwrap();
    let place = p(&format!("{folder}/it's $(here)"));
    let (mut output, input) = server.terminal(Some(&place), 101, 31).await.unwrap();
    type_in(&input, "stty size; basename \"$PWD\"; echo T=$TERM").await;
    let shown = until(&mut output, "T=xterm-256color\r").await;
    assert!(shown.contains("31 101"), "{shown}");
    assert!(shown.contains("it's $(here)\r"), "{shown}");
    input.resize(77, 22).await.unwrap();
    type_in(&input, "stty size").await;
    until(&mut output, "22 77").await;
    type_in(&input, "exit 7").await;
    let end = async {
        loop {
            match output.next().await {
                Some(TerminalEvent::Output(_)) => {}
                other => return other,
            }
        }
    };
    let end = tokio::time::timeout(Duration::from_secs(10), end)
        .await
        .unwrap();
    assert!(
        matches!(end, Some(TerminalEvent::Ended(Some(7)))),
        "{end:?}"
    );
    assert_eq!(server.connects(), 1, "files and terminal share it");
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn closing_a_terminal_ends_what_runs_in_it() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    // A number nothing else on the computer sleeps for.
    let mark = 100_000 + std::process::id();
    let count = async || {
        run(
            &server,
            ".ferry-none",
            &format!("pgrep -f \"[s]leep {mark}\" | wc -l"),
        )
        .await
        .trim()
        .to_owned()
    };
    let (mut output, input) = server.terminal(None, 80, 24).await.unwrap();
    type_in(&input, &format!("sleep {mark}")).await;
    until(&mut output, &mark.to_string()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_ne!(count().await, "0");
    drop(input);
    drop(output);
    for _ in 0..50 {
        if count().await == "0" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(count().await, "0", "still running");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_terminal_nobody_reads_makes_the_computer_wait() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "flood").await;
    let place = p(&folder);
    let (mut output, input) = server.terminal(Some(&place), 80, 24).await.unwrap();
    // 40 MB would come; the program notes when it is through.
    type_in(
        &input,
        "head -c 40000000 /dev/zero | tr '\\0' x; touch through",
    )
    .await;
    until(&mut output, "xxxxxxxx").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        !names(&store, "").await.contains("through"),
        "the computer did not wait"
    );
    // Files go on meanwhile, on the same connection.
    store
        .write(&p("meanwhile"), text("x"), WriteOptions::new())
        .await
        .unwrap();
    let mut came = 0;
    let reading = async {
        while came < 39_000_000 {
            match output.next().await {
                Some(TerminalEvent::Output(bytes)) => came += bytes.len(),
                other => panic!("{other:?} after {came}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), reading)
        .await
        .expect("goes on when read");
    input.hang_up().await;
    remove(&server, &folder).await;
}

// ---- sizes and times ----------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn a_large_file_round_trips() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "large").await;
    let size = 128 * 1024 * 1024 + 12_345_usize;
    let block: Bytes = (0..1_048_576_u32)
        .map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect::<Vec<u8>>()
        .into();
    let mut sum = Sha256::new();
    let mut pieces = Vec::new();
    let mut left = size;
    while left > 0 {
        let piece = block.slice(..left.min(block.len()));
        sum.update(&piece);
        left -= piece.len();
        pieces.push(Ok(piece));
    }
    let wanted = sum.finalize();
    let began = Instant::now();
    let entry = store
        .write(
            &p("big"),
            Body::from_stream(stream::iter(pieces)),
            WriteOptions::new().expect_size(size as u64),
        )
        .await
        .unwrap();
    let wrote = began.elapsed();
    assert_eq!(entry.size, Some(size as u64));
    let began = Instant::now();
    let mut reading = store.read(&p("big"), None).await.unwrap();
    let mut sum = Sha256::new();
    while let Some(piece) = reading.next().await {
        sum.update(piece.unwrap());
    }
    let read = began.elapsed();
    assert!(sum.finalize() == wanted, "other bytes came back");
    let began = Instant::now();
    store.copy(&p("big"), &p("copy")).await.unwrap();
    eprintln!(
        "measured: 128 MiB written in {wrote:?}, read in {read:?}, copied in {:?}",
        began.elapsed()
    );
    let middle = ferry_store::collect_bytes(
        store
            .read(&p("copy"), Some(ByteRange::new(1_048_570, 12)))
            .await
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(&middle[..6], &block[1_048_570..]);
    assert_eq!(&middle[6..], &block[..6]);
    // A read that is given up half-way leaves the connection fit for more.
    let mut given_up = store.read(&p("big"), None).await.unwrap();
    given_up.next().await.unwrap().unwrap();
    drop(given_up);
    store.delete(&p("big")).await.unwrap();
    remove(&server, &folder).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn ten_thousand_files_are_listed() {
    let server = server("FERRY_TEST_SSH_PORT").await;
    let (folder, store) = folder_on(&server, "many").await;
    run(
        &server,
        &folder,
        "seq 10000 | sed \"s/.*/file-&.txt/\" | xargs touch",
    )
    .await;
    let began = Instant::now();
    let mut listing = store.list(&RelPath::root()).await.unwrap();
    let mut count = 0;
    let mut first = None;
    while let Some(entry) = listing.next().await {
        assert!(entry.unwrap().is_file());
        first.get_or_insert_with(|| began.elapsed());
        count += 1;
    }
    eprintln!(
        "measured: 10,000 files listed in {:?}, the first after {:?}",
        began.elapsed(),
        first.unwrap()
    );
    assert_eq!(count, 10_000);
    run(&server, &folder, "find . -type f -delete").await;
    remove(&server, &folder).await;
}

// ---- without SFTP ---------------------------------------------------------------

/// The computers that offer no SFTP, and the way to the files of each.
const WITHOUT_SFTP: [(&str, FilesWay); 4] = [
    ("FERRY_TEST_SSH_PROGRAM_PORT", FilesWay::SftpProgram),
    ("FERRY_TEST_SSH_GNU_PORT", FilesWay::Commands),
    ("FERRY_TEST_SSH_BUSYBOX_PORT", FilesWay::Commands),
    ("FERRY_TEST_SSH_BARE_PORT", FilesWay::Commands),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn without_sftp_the_conformance_suite_passes_by_another_way() {
    assert_eq!(
        server("FERRY_TEST_SSH_PORT")
            .await
            .files_way()
            .await
            .unwrap(),
        FilesWay::Sftp
    );
    for (name, way) in WITHOUT_SFTP {
        let server = server(name).await;
        assert_eq!(server.files_way().await.unwrap(), way, "{name}");
        let store = conforms(name, name).await;
        for ability in [
            Ability::AtomicWrites,
            Ability::WriteIfAbsent,
            Ability::Copy,
            Ability::Usage,
            Ability::CaseSensitive,
            Ability::ModifiedTimes,
            Ability::SetModified,
        ] {
            assert!(store.abilities().has(ability), "{name}: {ability:?}");
        }
    }
}

/// A disk that is full, one that can only be read, and another disk.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn without_sftp_a_disk_s_troubles_are_said() {
    for (name, _) in WITHOUT_SFTP {
        let server = server(name).await;
        let disks = server.store_at(p("disks"));
        let place = p(&format!("small/{}", unique("full")));
        disks.create_dir(&place).await.unwrap();
        let store = server.store_at(p(&format!("disks/{}", place.as_str())));
        store
            .write(&p("a.txt"), text("the old one"), WriteOptions::new())
            .await
            .unwrap();
        let size = 9 * 1024 * 1024;
        for options in [WriteOptions::new(), WriteOptions::new().expect_size(size)] {
            let body = Body::from_bytes(vec![7_u8; usize::try_from(size).unwrap()]);
            let error = store.write(&p("a.txt"), body, options).await.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Quota, "{name}: {error:?}");
            assert!(!error.is_retryable());
        }
        assert_eq!(content(&store, "a.txt").await, "the old one");
        assert_eq!(
            names(&store, "").await.len(),
            1,
            "{name}: what was begun is gone"
        );
        let half = Body::from_bytes(vec![1_u8; 5 * 1024 * 1024]);
        store
            .write(&p("half"), half, WriteOptions::new())
            .await
            .unwrap();
        let error = store.copy(&p("half"), &p("other")).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Quota, "{name}: {error:?}");
        assert_eq!(names(&store, "").await.len(), 2, "{name}");

        let error = disks
            .rename(&place, &p(&format!("usb/{}", place.name())))
            .await
            .unwrap_err();
        assert!(error.is_another_disk(), "{name}: {error:?}");
        remove_tree(&disks, &place).await.unwrap();

        for error in [
            disks
                .write(&p("fixed/new"), text("x"), WriteOptions::new())
                .await
                .unwrap_err(),
            disks.create_dir(&p("fixed/new")).await.unwrap_err(),
        ] {
            assert_eq!(error.kind(), ErrorKind::Permission, "{name}: {error:?}");
            assert!(!error.is_retryable());
        }
    }
}

/// How long the same work takes each way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the SSH test servers: make stores-up, then make test-stores"]
async fn without_sftp_many_files_are_still_quick() {
    let ways = [("FERRY_TEST_SSH_PORT", FilesWay::Sftp)];
    for (name, _) in ways.into_iter().chain(WITHOUT_SFTP) {
        let server = server(name).await;
        let (folder, store) = folder_on(&server, "quick").await;
        let store = Arc::new(store);
        store.create_dir(&p("many")).await.unwrap();
        run(
            &server,
            &format!("{folder}/many"),
            "seq 10000 | sed \"s/.*/file-&.txt/\" | xargs touch",
        )
        .await;
        let began = Instant::now();
        assert_eq!(names(&*store, "many").await.len(), 10_000, "{name}");
        let listed = began.elapsed();
        store.create_dir(&p("small")).await.unwrap();
        let began = Instant::now();
        stream::iter(0..1_000)
            .for_each_concurrent(4, |number| {
                let store = Arc::clone(&store);
                async move {
                    let body = Body::from_bytes(vec![b'x'; 1_000]);
                    store
                        .write(&p(&format!("small/{number}")), body, WriteOptions::new())
                        .await
                        .unwrap();
                }
            })
            .await;
        let wrote = began.elapsed();
        let began = Instant::now();
        stream::iter(0..1_000)
            .for_each_concurrent(4, |number| {
                let store = Arc::clone(&store);
                async move {
                    assert_eq!(
                        content(&*store, &format!("small/{number}")).await.len(),
                        1_000
                    );
                }
            })
            .await;
        let read = began.elapsed();
        let size = 64 * 1024 * 1024;
        let began = Instant::now();
        store
            .write(
                &p("large"),
                Body::from_bytes(vec![5_u8; size]),
                WriteOptions::new().expect_size(size as u64),
            )
            .await
            .unwrap();
        let large = began.elapsed();
        let began = Instant::now();
        let back = ferry_store::collect_bytes(store.read(&p("large"), None).await.unwrap())
            .await
            .unwrap();
        assert!(back.len() == size && back.iter().all(|&byte| byte == 5));
        eprintln!(
            "measured, {name}: 10,000 files listed in {listed:?}; 1,000 small files written in \
             {wrote:?}, read in {read:?}; 64 MiB written in {large:?}, read in {:?}",
            began.elapsed()
        );
        run(&server, &folder, "rm -r many small").await;
        remove(&server, &folder).await;
    }
}
