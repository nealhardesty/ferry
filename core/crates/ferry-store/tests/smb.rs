//! The SMB backend against a real server (ARCHITECTURE §7.3, §13.2).
//!
//! Every test here is ignored by default and says what it needs; a plain
//! `cargo test` lists them as skipped with that reason. `make test-stores`
//! starts nothing but exports the containers' settings and runs them; `make
//! test-smb` runs only these, against whatever `FERRY_TEST_SMB_*` describe,
//! which is how the same tests are pointed at a real NAS (ROADMAP §2: Samba
//! in a container is one SMB server among several, and passing here is
//! necessary and not sufficient).
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `FERRY_TEST_SMB_HOST` | Name or address | required |
//! | `FERRY_TEST_SMB_SHARE` | A share the account can write to | required |
//! | `FERRY_TEST_SMB_USER`, `_PASSWORD` | The account. An empty or absent user means guest | guest |
//! | `FERRY_TEST_SMB_PORT` | TCP port | 445 |
//! | `FERRY_TEST_SMB_DOMAIN` | Domain or workgroup | none |
//! | `FERRY_TEST_SMB_ROOT` | A folder in the share to work under | the top |
//! | `FERRY_TEST_SMB_AWAY_HOST` | A second address for the same server (SPEC §8.8) | none |
//! | `FERRY_TEST_SMB_READONLY_SHARE` | A share the account can only read | test skipped |
//! | `FERRY_TEST_SMB_ENCRYPTED_SHARE` | A share that demands encryption | test skipped |
//! | `FERRY_TEST_SMB_GUEST_SHARE` | A share that admits guests | test skipped |
//! | `FERRY_TEST_SMB_LOCKED_SHARE` | A share the server lists and the account cannot open | test skipped |
//! | `FERRY_TEST_SMB_OLD_PORT` | The same share from a server held to SMB 2.1 | test skipped |
//! | `FERRY_TEST_SMB_BIG_MIB` | Size of the large-file test | 64 |
//!
//! Each test works inside a folder of its own, `ferry-test-<id>`, and
//! removes it. Nothing else in the share is touched.

#![cfg(feature = "smb")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    clippy::panic,
    missing_docs
)]

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ferry_store::backend::smb::{
    SmbAddress, SmbConfig, SmbCredentials, SmbEncryption, SmbServer, SmbStore, list_shares,
};
use ferry_store::layer::{self, LayerConfig};
use ferry_store::testing::conformance;
use ferry_store::{
    Ability, Body, ByteRange, ByteStream, Entry, EntryKind, ErrorKind, NameViolation, Reason,
    RelPath, Store, StoreExt, Timestamp, WriteOptions, remove_tree,
};
use futures_util::{StreamExt, stream};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

// --- settings ----------------------------------------------------------------

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// A required setting. Asked to run without it, a test fails here, naming
/// the variable: it never passes quietly (ARCHITECTURE §13.4).
fn setting(name: &str) -> String {
    optional(name).unwrap_or_else(|| {
        panic!(
            "{name} is not set. These tests need an SMB server: run `make stores-up`, then \
             `make test-stores`; or set FERRY_TEST_SMB_HOST, _SHARE, _USER and _PASSWORD for a \
             server of your own and run `make test-smb`."
        )
    })
}

/// A setting only some servers can supply. Without it the test says so,
/// loudly, and stops: it has proven nothing and must not look as if it had.
macro_rules! need {
    ($name:literal) => {
        match optional($name) {
            Some(value) => value,
            None => {
                eprintln!(
                    "\n*** SKIPPED: {} is not set, so this test proved nothing. ***\n",
                    $name
                );
                return;
            }
        }
    };
}

fn port() -> u16 {
    optional("FERRY_TEST_SMB_PORT").map_or(445, |port| port.parse().expect("a port number"))
}

fn credentials() -> SmbCredentials {
    match optional("FERRY_TEST_SMB_USER") {
        Some(user) => SmbCredentials::account_in(
            optional("FERRY_TEST_SMB_DOMAIN").unwrap_or_default(),
            user,
            optional("FERRY_TEST_SMB_PASSWORD").unwrap_or_default(),
        ),
        None => SmbCredentials::Guest,
    }
}

/// The share under test, at the folder the tests may work in.
fn base_config() -> SmbConfig {
    let mut config = SmbConfig::new(
        setting("FERRY_TEST_SMB_HOST"),
        setting("FERRY_TEST_SMB_SHARE"),
    )
    .with_port(port())
    .with_credentials(credentials());
    if let Some(root) = optional("FERRY_TEST_SMB_ROOT") {
        config = config.with_root(p(&root));
    }
    config
}

fn p(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn unique(prefix: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{prefix}-{}-{nanos:x}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A folder of the test's own in the share, removed when the test ends
/// well. (A test that fails leaves it, named `ferry-test-…`, to look at.)
struct Scratch {
    base: SmbStore,
    folder: RelPath,
    config: SmbConfig,
}

impl Scratch {
    async fn new() -> Self {
        Self::on(base_config()).await
    }

    async fn on(config: SmbConfig) -> Self {
        let base = SmbStore::connect(config.clone())
            .await
            .expect("the SMB server answers and the sign-in is right");
        let folder = p(&unique("ferry-test"));
        base.create_dir(&folder).await.unwrap();
        let config = config.clone().with_root(config.root().join_path(&folder));
        Self {
            base,
            folder,
            config,
        }
    }

    /// The settings for a store rooted in the scratch folder.
    fn config(&self) -> SmbConfig {
        self.config.clone()
    }

    /// A new store, on a connection of its own, rooted in the scratch
    /// folder and declaring what a probe found.
    async fn store(&self) -> SmbStore {
        SmbStore::connect(self.config())
            .await
            .unwrap()
            .probed()
            .await
            .unwrap()
    }

    async fn finish(self) {
        let started = Instant::now();
        if let Err(failure) = remove_tree(&self.base, &self.folder).await {
            eprintln!(
                "--- could not remove {}: {failure} (after {:?})",
                self.folder,
                started.elapsed()
            );
            for left in self.base.walk_all(&self.folder).await.unwrap_or_default() {
                let stat = self.base.stat(&left.path).await;
                eprintln!(
                    "---   left behind: {} ({:?})",
                    left.path,
                    stat.map(|e| e.size)
                );
            }
            panic!("the test's folder could not be removed: {failure}");
        }
        self.base.disconnect().await;
    }
}

fn show(name: &str, report: &conformance::Report) {
    eprintln!(
        "--- conformance: {name}: {} passed, {} skipped, {} failed\n{report}",
        report.passed(),
        report.skipped().count(),
        report.failures().count()
    );
}

fn pattern(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect()
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// --- a proxy that breaks the network on command --------------------------------

const PASS: u8 = 0;
/// Hold every byte, in both directions, without closing anything: a Wi-Fi
/// network left behind with no reset, or a relay that has gone quiet.
const STALL: u8 = 1;

/// Requests by their number in the protocol, for [`Wire::hold`].
const CREATE: u16 = 5;
const CLOSE: u16 = 6;
const IOCTL: u16 = 11;

/// The next message of a client, with the length before it. `None` at the
/// end.
async fn message(from: &mut (impl AsyncReadExt + Unpin)) -> Option<Vec<u8>> {
    let mut whole = vec![0u8; 4];
    from.read_exact(&mut whole).await.ok()?;
    let length = u32::from_be_bytes([0, whole[1], whole[2], whole[3]]) as usize;
    whole.resize(4 + length, 0);
    from.read_exact(&mut whole[4..]).await.ok()?;
    Some(whole)
}

/// Whether a message that is not encrypted asks for one of `held`, a set
/// of bits.
fn asks_for(message: &[u8], held: u64) -> bool {
    message.get(4..8) == Some(b"\xfeSMB")
        && message
            .get(16..18)
            .is_some_and(|command| held & (1 << u16::from_le_bytes([command[0], command[1]])) != 0)
}

/// A TCP proxy in front of the server. Unlike a proxy that fails *new*
/// connections, this one can cut or freeze a connection that is in use,
/// which is the failure an SMB client meets: it holds one connection for a
/// long time.
struct Wire {
    addr: SocketAddr,
    mode: Arc<AtomicU8>,
    held: Arc<AtomicU64>,
    cut: watch::Sender<u64>,
    accepted: Arc<AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl Wire {
    async fn to(upstream: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mode = Arc::new(AtomicU8::new(PASS));
        let held = Arc::new(AtomicU64::new(0));
        let (cut, cuts) = watch::channel(0u64);
        let accepted = Arc::new(AtomicU64::new(0));
        let task = tokio::spawn({
            let (mode, accepted) = (Arc::clone(&mode), Arc::clone(&accepted));
            let held = Arc::clone(&held);
            async move {
                while let Ok((client, _)) = listener.accept().await {
                    accepted.fetch_add(1, Ordering::SeqCst);
                    let Ok(server) = TcpStream::connect(&upstream).await else {
                        continue;
                    };
                    let (client_read, client_write) = client.into_split();
                    let (server_read, server_write) = server.into_split();
                    for (mut from, mut to, asks) in [
                        (client_read, server_write, true),
                        (server_read, client_write, false),
                    ] {
                        let mode = Arc::clone(&mode);
                        let held = Arc::clone(&held);
                        let mut cuts = cuts.clone();
                        cuts.borrow_and_update();
                        tokio::spawn(async move {
                            let mut buffer = vec![0u8; 64 * 1024];
                            // Whole messages from the client, so that one
                            // kind can be held back and the rest let by.
                            let (tell, mut messages) = tokio::sync::mpsc::channel(1);
                            if asks {
                                let mut from = from;
                                let mut waiting: Vec<Vec<u8>> = Vec::new();
                                tokio::spawn(async move {
                                    while let Some(next) = message(&mut from).await {
                                        if tell.send(next).await.is_err() {
                                            break;
                                        }
                                    }
                                });
                                loop {
                                    let next = tokio::select! {
                                        _ = cuts.changed() => return,
                                        next = messages.recv() => match next {
                                            Some(next) => Some(next),
                                            None => return,
                                        },
                                        () = tokio::time::sleep(Duration::from_millis(10)) => None,
                                    };
                                    while mode.load(Ordering::SeqCst) == STALL {
                                        tokio::select! {
                                            _ = cuts.changed() => return,
                                            () = tokio::time::sleep(Duration::from_millis(10)) => {}
                                        }
                                    }
                                    waiting.extend(next);
                                    let held = held.load(Ordering::SeqCst);
                                    let (stay, go): (Vec<_>, Vec<_>) =
                                        waiting.drain(..).partition(|one| asks_for(one, held));
                                    waiting = stay;
                                    for one in go {
                                        if to.write_all(&one).await.is_err() {
                                            return;
                                        }
                                    }
                                }
                            }
                            loop {
                                let read = tokio::select! {
                                    _ = cuts.changed() => break,
                                    read = from.read(&mut buffer) => read,
                                };
                                let Ok(count @ 1..) = read else { break };
                                while mode.load(Ordering::SeqCst) == STALL {
                                    tokio::select! {
                                        _ = cuts.changed() => return,
                                        () = tokio::time::sleep(Duration::from_millis(10)) => {}
                                    }
                                }
                                if to.write_all(&buffer[..count]).await.is_err() {
                                    break;
                                }
                            }
                        });
                    }
                }
            }
        });
        Self {
            addr,
            mode,
            held,
            cut,
            accepted,
            task,
        }
    }

    /// In front of the server under test.
    async fn new() -> Self {
        Self::to(format!("{}:{}", setting("FERRY_TEST_SMB_HOST"), port())).await
    }

    /// The settings of `config`, by way of this proxy.
    fn route(&self, config: SmbConfig) -> SmbConfig {
        let root = config.root().clone();
        let mut routed = SmbConfig::new("127.0.0.1", config.share())
            .with_port(self.addr.port())
            .with_credentials(config.credentials().clone())
            .with_root(root);
        // Short enough that a stalled link is noticed within a test.
        routed = routed
            .with_connect_timeout(Duration::from_secs(5))
            .with_response_timeout(Duration::from_secs(2));
        routed
    }

    /// Closes every connection now open. New ones are accepted.
    fn cut(&self) {
        self.cut.send_modify(|count| *count += 1);
    }

    fn stall(&self, stalled: bool) {
        self.mode
            .store(if stalled { STALL } else { PASS }, Ordering::SeqCst);
    }

    /// Holds back every request of the kind `command` until `after` is
    /// over, and lets the others by. The connection must not be encrypted.
    fn hold(&self, command: u16, after: Duration) {
        self.held.fetch_or(1 << command, Ordering::SeqCst);
        let held = Arc::clone(&self.held);
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            held.fetch_and(!(1 << command), Ordering::SeqCst);
        });
    }

    fn accepted(&self) -> u64 {
        self.accepted.load(Ordering::SeqCst)
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.task.abort();
        self.cut();
    }
}

// --- the conformance suite (ARCHITECTURE §7.7) ---------------------------------

/// The order ARCHITECTURE §6.3 gives: construct, probe, declare what the
/// probe found, and only then hold the store to its declaration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn the_share_passes_the_conformance_suite() {
    let scratch = Scratch::new().await;
    let store = SmbStore::connect(scratch.config()).await.unwrap();
    let probe = store.probe().await.unwrap();
    eprintln!("--- session: {:?}", store.session().await.unwrap());
    for check in &probe.checks {
        eprintln!(
            "--- probe: {:<24} declared={:<5} {:?}: {}",
            check.ability.code(),
            check.declared,
            check.outcome,
            check.note
        );
    }
    eprintln!("--- probe notes: {:?}", probe.notes);
    let store = store.with_abilities(probe.abilities);
    let report = conformance::run(&store).await;
    show("the share", &report);
    report.assert_passed();
    assert!(
        report.passed() >= 40,
        "the suite ran almost nothing: {report}"
    );
    scratch.finish().await;
}

/// The same suite through the four layers every backend is wrapped in
/// (ARCHITECTURE §6.4): name rules, the limit of four calls at once,
/// retry and timeout.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn the_share_passes_the_conformance_suite_through_the_layers() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let stacked = layer::stack(Arc::new(store), &LayerConfig::default());
    let report = conformance::run(&stacked).await;
    show("through the layers", &report);
    report.assert_passed();
    scratch.finish().await;
}

/// An old NAS: SMB 2.1 has no encryption to offer and signs with
/// HMAC-SHA256.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn an_smb_2_server_passes_the_conformance_suite() {
    let old: u16 = need!("FERRY_TEST_SMB_OLD_PORT").parse().unwrap();
    let scratch = Scratch::on(base_config().with_port(old)).await;
    let store = scratch.store().await;
    let session = store.session().await.unwrap();
    eprintln!("--- session: {session:?}");
    assert!(session.dialect.starts_with("SMB 2"), "{session:?}");
    assert!(session.signed, "an SMB 2 session is still signed");
    assert!(
        !session.encrypted,
        "SMB 2 cannot encrypt; the default goes on signed"
    );
    let report = conformance::run(&store).await;
    show("SMB 2.1", &report);
    report.assert_passed();

    // Asked to encrypt or fail, it fails, and says the server cannot.
    let strict = SmbStore::connect(scratch.config().with_encryption(SmbEncryption::Required))
        .await
        .unwrap_err();
    assert_eq!(strict.kind(), ErrorKind::Unsupported, "{strict}");
    scratch.finish().await;
}

/// A share the account may only read: the probe finds that out, the store
/// then declares it, and every change is refused as `Permission`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_read_only_share_is_found_out_and_respected() {
    let share = need!("FERRY_TEST_SMB_READONLY_SHARE");
    // The container shows the writable share's folder again, read-only.
    let scratch = Scratch::new().await;
    let writable = scratch.store().await;
    writable
        .write_bytes(&p("kept/file.txt"), Bytes::from_static(b"read me"))
        .await
        .unwrap();

    let store = SmbStore::connect(scratch.config().with_share(&share))
        .await
        .unwrap();
    assert!(
        store.abilities().has(Ability::Write),
        "declared, not yet probed"
    );
    let probe = store.probe().await.unwrap();
    assert!(!probe.abilities.has(Ability::Write), "{:?}", probe.checks);
    let store = store.with_abilities(probe.abilities);

    assert_eq!(
        store.read_all(&p("kept/file.txt")).await.unwrap(),
        "read me"
    );
    let listed = store.list_all(&p("kept")).await.unwrap();
    assert_eq!(listed.len(), 1);

    for refused in [
        store
            .write_bytes(&p("new.txt"), Bytes::from_static(b"x"))
            .await
            .map(|_| ()),
        store
            .write_bytes(&p("kept/file.txt"), Bytes::from_static(b"x"))
            .await
            .map(|_| ()),
        store.create_dir(&p("new-folder")).await,
        store.delete(&p("kept/file.txt")).await,
        store
            .rename(&p("kept/file.txt"), &p("kept/renamed.txt"))
            .await
            .map(|_| ()),
        store
            .set_modified(&p("kept/file.txt"), Timestamp::from_secs(1_600_000_000))
            .await
            .map(|_| ()),
    ] {
        let refused = refused.unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
        assert!(!refused.is_retryable(), "{refused}");
    }
    assert_eq!(
        store.read_all(&p("kept/file.txt")).await.unwrap(),
        "read me"
    );

    let report = conformance::run(&store).await;
    show("read-only", &report);
    report.assert_passed();
    scratch.finish().await;
}

// --- signing in (SPEC §8.3, ARCHITECTURE §5.1) ----------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_wrong_password_is_auth_and_never_a_guest_session() {
    let user = need!("FERRY_TEST_SMB_USER");
    let wrong = base_config().with_credentials(SmbCredentials::account(&user, "not-the-password"));
    let refused = SmbStore::connect(wrong.clone()).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth, "{refused}");
    assert!(!refused.is_retryable(), "{refused}");
    assert!(
        !refused.message().contains("not-the-password"),
        "a message never carries a credential: {refused}"
    );
    // The share list is behind the same door.
    assert_eq!(
        list_shares(&wrong).await.unwrap_err().kind(),
        ErrorKind::Auth
    );
    // A lazy store says so at first use.
    let lazy = SmbStore::new(wrong);
    assert_eq!(
        lazy.stat(&RelPath::root()).await.unwrap_err().kind(),
        ErrorKind::Auth
    );

    // An account that does not exist. A server set to map failed sign-ins
    // to guest (Samba's `map to guest = bad user`, the container's setting
    // and many a NAS's) answers this with a guest session. That must still
    // be a failed sign-in, or a typo in the user name would quietly show
    // the guest's view of the server.
    let nobody = base_config()
        .with_credentials(SmbCredentials::account("ferry-no-such-account", "whatever"));
    let refused = SmbStore::connect(nobody).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Auth, "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_missing_share_is_not_found() {
    let missing = base_config().with_share("ferry-no-such-share");
    let refused = SmbStore::connect(missing).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::NotFound, "{refused}");
    assert!(!refused.is_retryable());

    // So is a root folder that is not there, and it names the folder.
    let root = p("ferry-no-such-folder/below");
    let refused = SmbStore::connect(base_config().with_root(root.clone()))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::NotFound, "{refused}");
    assert_eq!(refused.path(), Some(&root));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_root_that_is_a_file_is_refused() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    store
        .write_bytes(&p("a-file"), Bytes::from_static(b"x"))
        .await
        .unwrap();
    let root = scratch.config().root().join("a-file").unwrap();
    let refused = SmbStore::connect(scratch.config().with_root(root))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict, "{refused}");
    assert_eq!(refused.reason(), Some(Reason::NotAFolder));
    scratch.finish().await;
}

/// SPEC §8.3: guest access is wanted. Both forms of it, on a share that
/// admits guests and on one that does not.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_guest_can_use_a_guest_share_and_nothing_else() {
    let share = need!("FERRY_TEST_SMB_GUEST_SHARE");
    for credentials in [SmbCredentials::Guest, SmbCredentials::Anonymous] {
        let config = base_config()
            .with_root(RelPath::root())
            .with_share(&share)
            .with_credentials(credentials.clone());
        let store = SmbStore::connect(config.clone())
            .await
            .unwrap_or_else(|error| panic!("{credentials:?} was refused: {error}"));
        let session = store.session().await.unwrap();
        eprintln!("--- guest session as {credentials:?}: {session:?}");
        assert!(session.guest);
        assert!(
            !session.signed && !session.encrypted,
            "the protocol gives a guest session no key: {session:?}"
        );

        let folder = p(&unique("ferry-test-guest"));
        let file = folder.join("hello.txt").unwrap();
        let written = store
            .write_bytes(&file, Bytes::from_static(b"from a guest"))
            .await
            .unwrap();
        assert_eq!(written.size, Some(12));
        assert_eq!(store.read_all(&file).await.unwrap(), "from a guest");
        assert_eq!(store.list_all(&folder).await.unwrap().len(), 1);
        remove_tree(&store, &folder).await.unwrap();

        // A guest may list the shares on this server.
        let shares = list_shares(&config).await.unwrap();
        assert!(shares.iter().any(|s| s.name == share), "{shares:?}");

        // A share that wants an account: that is a sign-in problem, so the
        // app asks for credentials instead of reporting a file permission.
        let protected = base_config().with_credentials(credentials.clone());
        let refused = SmbStore::connect(protected).await.unwrap_err();
        assert_eq!(
            refused.kind(),
            ErrorKind::Auth,
            "{credentials:?}: {refused}"
        );

        // Demanding encryption of a guest cannot work, and says so.
        let strict = SmbStore::connect(config.with_encryption(SmbEncryption::Required))
            .await
            .unwrap_err();
        assert_eq!(strict.kind(), ErrorKind::Unsupported, "{strict}");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn the_servers_shares_are_listed() {
    let config = base_config();
    let shares = list_shares(&config).await.unwrap();
    eprintln!("--- shares: {shares:?}");
    let names: Vec<&str> = shares.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&config.share()), "{names:?}");
    assert!(
        names.iter().all(|name| !name.ends_with('$')),
        "administrative shares are left out: {names:?}"
    );
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "in name order");
    for extra in [
        "FERRY_TEST_SMB_READONLY_SHARE",
        "FERRY_TEST_SMB_ENCRYPTED_SHARE",
        "FERRY_TEST_SMB_GUEST_SHARE",
    ] {
        if let Some(share) = optional(extra) {
            assert!(names.contains(&share.as_str()), "{share} in {names:?}");
        }
    }
}

// --- signing and encryption (SPEC §8.3, §14) ------------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn an_account_session_is_signed_and_encrypted_when_the_server_can() {
    need!("FERRY_TEST_SMB_USER");
    let scratch = Scratch::new().await;

    // The default: encrypt when offered.
    let store = SmbStore::connect(scratch.config()).await.unwrap();
    let session = store.session().await.unwrap();
    eprintln!("--- default session: {session:?}");
    assert!(!session.guest);
    assert!(session.signed, "{session:?}");
    assert!(session.dialect.starts_with("SMB "), "{session:?}");
    assert!(session.max_read >= 64 * 1024 && session.max_write >= 64 * 1024);
    if session.dialect.starts_with("SMB 3") {
        assert!(
            session.encrypted,
            "an SMB 3 server offers encryption and the default takes it: {session:?}"
        );
    }
    let secret = pattern(300_000, 7);
    store
        .write_bytes(&p("sealed.bin"), Bytes::from(secret.clone()))
        .await
        .unwrap();
    assert_eq!(store.read_all(&p("sealed.bin")).await.unwrap(), secret);

    // Only when demanded: on an ordinary share that is "not encrypted",
    // and the session is still signed.
    let relaxed = SmbStore::connect(
        scratch
            .config()
            .with_encryption(SmbEncryption::WhenDemanded),
    )
    .await
    .unwrap();
    let session = relaxed.session().await.unwrap();
    eprintln!("--- when-demanded session: {session:?}");
    assert!(session.signed);
    assert_eq!(relaxed.read_all(&p("sealed.bin")).await.unwrap(), secret);

    // Required: the same data, encrypted or not at all.
    if session.dialect.starts_with("SMB 3") {
        let strict = SmbStore::connect(scratch.config().with_encryption(SmbEncryption::Required))
            .await
            .unwrap();
        assert!(strict.session().await.unwrap().encrypted);
        assert_eq!(strict.read_all(&p("sealed.bin")).await.unwrap(), secret);
    }
    scratch.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_share_that_demands_encryption_gets_it_whatever_was_asked() {
    let share = need!("FERRY_TEST_SMB_ENCRYPTED_SHARE");
    let scratch = Scratch::on(base_config().with_share(&share)).await;
    for policy in [
        SmbEncryption::WhenDemanded,
        SmbEncryption::WhenOffered,
        SmbEncryption::Required,
    ] {
        let store = SmbStore::connect(scratch.config().with_encryption(policy))
            .await
            .unwrap();
        let session = store.session().await.unwrap();
        assert!(session.encrypted, "{policy:?}: {session:?}");
        let file = p(&format!("{policy:?}.txt"));
        store
            .write_bytes(&file, Bytes::from_static(b"sealed"))
            .await
            .unwrap();
        assert_eq!(store.read_all(&file).await.unwrap(), "sealed");
    }
    scratch.finish().await;
}

// --- stable IDs (SPEC §8.3, V-17) ------------------------------------------------

fn id(entry: &Entry) -> String {
    entry
        .store_id
        .as_ref()
        .unwrap_or_else(|| panic!("{:?} has no stable ID", entry.path))
        .as_str()
        .to_owned()
}

/// V-17: is the index number plus the volume serial a stable ID? This
/// asserts what rename detection needs (SPEC §6.4) and prints what it
/// observes about the rest.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn stable_ids_survive_renames_moves_and_reconnection() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    if !store.abilities().has(Ability::StableIds) {
        eprintln!("\n*** This server gives no index numbers: there are no stable IDs here. ***\n");
        assert!(
            store
                .write_bytes(&p("x"), Bytes::from_static(b"x"))
                .await
                .unwrap()
                .store_id
                .is_none()
        );
        scratch.finish().await;
        return;
    }
    let session = store.session().await.unwrap();
    eprintln!("--- V-17: volume serial {:#010x}", session.volume_serial);

    let written = store
        .write_bytes(&p("a/one.txt"), Bytes::from_static(b"one"))
        .await
        .unwrap();
    let original = id(&written);
    eprintln!("--- V-17: a new file's ID is {original}");
    assert!(original.starts_with(&format!("{:08x}-", session.volume_serial)));

    // The same answer from every call that returns an entry.
    assert_eq!(id(&store.stat(&p("a/one.txt")).await.unwrap()), original);
    let listed = store.list_all(&p("a")).await.unwrap();
    assert_eq!(id(&listed[0]), original, "a listing and a stat agree");
    let walked = store.walk_all(&RelPath::root()).await.unwrap();
    let found = walked.iter().find(|e| e.path == p("a/one.txt")).unwrap();
    assert_eq!(id(found), original, "a walk agrees");

    // Other things have other IDs.
    let other = store
        .write_bytes(&p("a/two.txt"), Bytes::from_static(b"two"))
        .await
        .unwrap();
    assert_ne!(id(&other), original);
    let folder = store.stat(&p("a")).await.unwrap();
    assert_ne!(id(&folder), original);
    assert_ne!(id(&folder), id(&other));

    // A rename in place, a move to another folder, and both at once.
    let renamed = store
        .rename(&p("a/one.txt"), &p("a/uno.txt"))
        .await
        .unwrap();
    assert_eq!(id(&renamed), original, "after a rename");
    let moved = store
        .rename(&p("a/uno.txt"), &p("b/c/uno.txt"))
        .await
        .unwrap();
    assert_eq!(id(&moved), original, "after a move to another folder");
    // A folder keeps its ID, and so does what is inside it.
    let folder_moved = store.rename(&p("b"), &p("moved")).await.unwrap();
    let inside = store.stat(&p("moved/c/uno.txt")).await.unwrap();
    assert_eq!(id(&inside), original, "after its folder was renamed");
    assert_ne!(id(&folder_moved), original);

    // Writing new content to the same path keeps the identity.
    let rewritten = store
        .write_bytes(&p("moved/c/uno.txt"), Bytes::from_static(b"uno, again"))
        .await
        .unwrap();
    assert_eq!(id(&rewritten), original, "after an overwrite in place");
    // So does setting its time.
    let stamped = store
        .set_modified(&p("moved/c/uno.txt"), Timestamp::from_secs(1_500_000_000))
        .await
        .unwrap();
    assert_eq!(id(&stamped), original, "after its time was set");

    // After the connection was closed and opened again.
    store.disconnect().await;
    let again = store.stat(&p("moved/c/uno.txt")).await.unwrap();
    assert_eq!(id(&again), original, "after reconnecting");
    assert_eq!(store.connections_made(), 2);
    // From a store that never saw the first connection.
    let fresh = scratch.store().await;
    let seen = fresh.stat(&p("moved/c/uno.txt")).await.unwrap();
    assert_eq!(id(&seen), original, "from another connection");
    // And from the share's top, by its full path: the ID belongs to the
    // file, not to where the location is rooted.
    let from_top = scratch
        .base
        .stat(&scratch.folder.join_path(&p("moved/c/uno.txt")))
        .await
        .unwrap();
    assert_eq!(id(&from_top), original, "from a location rooted elsewhere");

    // A copy is a new file.
    if store.abilities().has(Ability::Copy) {
        let copy = store
            .copy(&p("moved/c/uno.txt"), &p("copy.txt"))
            .await
            .unwrap();
        assert_ne!(id(&copy), original, "a copy is a different file");
    }

    // What SPEC §6.6 does on every sync: write a temporary file, then
    // rename it over the name. The name then holds a *different* file, so
    // its ID changes. That is correct, and the engine must expect it.
    let temporary = store
        .write_bytes(&p("moved/c/.uno.txt.~tmp-1"), Bytes::from_static(b"v2"))
        .await
        .unwrap();
    store.delete(&p("moved/c/uno.txt")).await.unwrap();
    let replaced = store
        .rename(&p("moved/c/.uno.txt.~tmp-1"), &p("moved/c/uno.txt"))
        .await
        .unwrap();
    assert_eq!(id(&replaced), id(&temporary));
    eprintln!(
        "--- V-17: replacing a file through a temporary name changes the ID at that path: {}",
        id(&replaced) != original
    );

    // Not asserted, because it is the server's file system that decides:
    // can an ID come back for a different file once the first is deleted?
    // On a POSIX server the index number is the inode number, and inode
    // numbers are reused. A rename is therefore only ever *inferred* from
    // an ID together with size and time (SPEC §6.4), never from the ID
    // alone.
    let mut seen = BTreeSet::new();
    let mut reused = false;
    for round in 0..20 {
        let path = p(&format!("reuse-{round}.txt"));
        let entry = store
            .write_bytes(&path, Bytes::from(format!("round {round}")))
            .await
            .unwrap();
        reused |= !seen.insert(id(&entry));
        store.delete(&path).await.unwrap();
    }
    eprintln!(
        "--- V-17: an ID was given to a different file after a delete: {reused} \
         (20 create-and-delete rounds)"
    );
    scratch.finish().await;
}

// --- times and flags (SPEC §8.3) --------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn modified_times_are_set_and_kept() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let step = i64::from(store.abilities().modified_precision_ms);
    eprintln!("--- times: the probe found a step of {step} ms");
    let close = |a: Timestamp, b: Timestamp| (a.as_millis() - b.as_millis()).abs() < step.max(1);

    // Set as part of the write (SPEC §8.3: "set after each upload").
    let asked = Timestamp::from_millis(1_600_000_000_123);
    let written = store
        .write(
            &p("photo.jpg"),
            Body::from("pixels"),
            WriteOptions::new().modified(asked),
        )
        .await
        .unwrap();
    assert!(close(written.modified.unwrap(), asked), "{written:?}");
    assert!(close(
        store.stat(&p("photo.jpg")).await.unwrap().modified.unwrap(),
        asked
    ));

    // Set afterwards, to the past and to the future, and on a folder.
    for millis in [86_400_000, 946_684_800_000, 4_102_444_800_999] {
        let asked = Timestamp::from_millis(millis);
        let entry = store.set_modified(&p("photo.jpg"), asked).await.unwrap();
        assert!(close(entry.modified.unwrap(), asked), "{millis}: {entry:?}");
    }
    store.create_dir(&p("album")).await.unwrap();
    let asked = Timestamp::from_secs(1_234_567_890);
    let folder = store.set_modified(&p("album"), asked).await.unwrap();
    assert!(close(folder.modified.unwrap(), asked), "{folder:?}");

    // A set time survives a reconnect, and reading does not disturb it.
    let asked = Timestamp::from_millis(1_700_000_000_500);
    store.set_modified(&p("photo.jpg"), asked).await.unwrap();
    assert_eq!(store.read_all(&p("photo.jpg")).await.unwrap(), "pixels");
    store.disconnect().await;
    let after = store.stat(&p("photo.jpg")).await.unwrap();
    assert!(close(after.modified.unwrap(), asked), "{after:?}");

    // A listing shows the same time as a stat.
    let listed = store.list_all(&RelPath::root()).await.unwrap();
    let photo = listed.iter().find(|e| e.name() == "photo.jpg").unwrap();
    assert_eq!(photo.modified, after.modified);

    let missing = store.set_modified(&p("nothing"), asked).await.unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    scratch.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn hidden_and_read_only_flags_are_read_and_set() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let file = p("flags.txt");
    let plain = store
        .write_bytes(&file, Bytes::from_static(b"x"))
        .await
        .unwrap();
    assert!(!plain.hidden && !plain.read_only, "{plain:?}");

    let hidden = store.set_flags(&file, Some(true), None).await.unwrap();
    assert!(hidden.hidden && !hidden.read_only, "{hidden:?}");
    // A listing shows the flag too.
    let listed = store.list_all(&RelPath::root()).await.unwrap();
    assert!(listed.iter().find(|e| e.path == file).unwrap().hidden);

    let both = store.set_flags(&file, None, Some(true)).await.unwrap();
    assert!(
        both.hidden && both.read_only,
        "one flag leaves the other: {both:?}"
    );

    // The server guards a read-only file: Ferry reports that as it is.
    let refused = store
        .write_bytes(&file, Bytes::from_static(b"y"))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
    assert_eq!(refused.path(), Some(&file));
    let delete_refused = store.delete(&file).await;
    eprintln!(
        "--- flags: deleting a read-only file: {:?}",
        delete_refused.as_ref().map_err(ErrorKind::clone_from_error)
    );
    if let Err(refused) = &delete_refused {
        assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
    } else {
        // Samba lets the owner delete one (`delete readonly`); put it back.
        store
            .write_bytes(&file, Bytes::from_static(b"x"))
            .await
            .unwrap();
        store
            .set_flags(&file, Some(true), Some(true))
            .await
            .unwrap();
    }
    assert_eq!(
        store.read_all(&file).await.unwrap(),
        "x",
        "reading is allowed"
    );

    let cleared = store
        .set_flags(&file, Some(false), Some(false))
        .await
        .unwrap();
    assert!(!cleared.hidden && !cleared.read_only, "{cleared:?}");
    store
        .write_bytes(&file, Bytes::from_static(b"z"))
        .await
        .unwrap();

    // A name beginning with a dot is hidden whatever the server's flag.
    let dot = store
        .write_bytes(&p(".dotfile"), Bytes::from_static(b"x"))
        .await
        .unwrap();
    assert!(dot.hidden);
    // Flags on a folder.
    store.create_dir(&p("folder")).await.unwrap();
    let folder = store
        .set_flags(&p("folder"), Some(true), None)
        .await
        .unwrap();
    assert!(folder.hidden && folder.is_folder(), "{folder:?}");
    store
        .set_flags(&p("folder"), Some(false), None)
        .await
        .unwrap();

    let missing = store
        .set_flags(&p("nothing"), Some(true), None)
        .await
        .unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    scratch.finish().await;
}

trait KindOf {
    fn clone_from_error(error: &ferry_store::Error) -> ErrorKind;
}

impl KindOf for ErrorKind {
    fn clone_from_error(error: &ferry_store::Error) -> ErrorKind {
        error.kind()
    }
}

// --- names (SPEC §6.5) -------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn names_are_kept_to_the_letter() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let names = [
        "plain.txt",
        "UPPER and lower.TXT",
        "sp ace  s.txt",
        "ünïcödé-日本語-🙂.txt",
        "e\u{301}-decomposed.txt",
        "many.dots.in.a.name.tar.gz",
        ".leading-dot",
        "-leading-dash",
        "semi;colon,comma&and=equals+plus%percent#hash@at!bang'quote.txt",
        // What a Mac leaves behind for "What?.txt": stored, listed and
        // found exactly so, never as a question mark.
        "What\u{F025}.txt",
        "trailing-space-as-a-mac-writes-it\u{F028}",
    ];
    for name in names {
        store
            .write_bytes(&p(&format!("n/{name}")), Bytes::from(name.to_owned()))
            .await
            .unwrap_or_else(|error| panic!("{name:?}: {error}"));
    }
    let listed: BTreeSet<String> = store
        .list_all(&p("n"))
        .await
        .unwrap()
        .iter()
        .map(|e| e.name().to_owned())
        .collect();
    let expected: BTreeSet<String> = names.iter().map(|n| (*n).to_owned()).collect();
    assert_eq!(listed, expected);
    for name in names {
        let path = p(&format!("n/{name}"));
        assert_eq!(store.read_all(&path).await.unwrap(), name, "{name:?}");
        assert_eq!(store.stat(&path).await.unwrap().name(), name);
    }

    // A name SMB cannot carry is refused, with the rule it breaks, and
    // nothing is created under some other name.
    for (name, violation) in [
        ("what?.txt", NameViolation::ForbiddenCharacter),
        ("a:b.txt", NameViolation::ForbiddenCharacter),
        ("ends-with-dot.", NameViolation::TrailingDot),
        ("ends-with-space ", NameViolation::TrailingSpace),
    ] {
        let refused = store
            .write_bytes(&p(&format!("bad/{name}")), Bytes::from_static(b"x"))
            .await
            .unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::Unsupported, "{name:?}");
        assert_eq!(refused.reason(), Some(Reason::Name(violation)), "{name:?}");
    }
    assert!(!store.exists(&p("bad")).await.unwrap(), "nothing was made");

    // A name of 255 UTF-16 units is the longest SPEC §6.5 allows.
    let long = "x".repeat(251) + ".txt";
    match store
        .write_bytes(&p(&long), Bytes::from_static(b"long"))
        .await
    {
        Ok(entry) => assert_eq!(entry.name(), long),
        Err(refused) => eprintln!("--- names: a 255-unit name was refused here: {refused}"),
    }
    // One longer is refused by the server, as a name problem.
    let too_long = "x".repeat(300);
    let refused = store
        .write_bytes(&p(&too_long), Bytes::from_static(b"x"))
        .await
        .unwrap_err();
    eprintln!("--- names: a 300-unit name: {refused}");
    assert!(
        matches!(refused.kind(), ErrorKind::Unsupported | ErrorKind::NotFound),
        "{refused}"
    );
    scratch.finish().await;
}

// --- failures name their kind (ARCHITECTURE §5.1) ----------------------------------

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn each_failure_has_the_right_kind_and_path() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    store
        .write_bytes(&p("d/file.txt"), Bytes::from_static(b"x"))
        .await
        .unwrap();
    store
        .write_bytes(&p("d/other.txt"), Bytes::from_static(b"y"))
        .await
        .unwrap();

    type Case = (
        &'static str,
        ferry_store::Error,
        ErrorKind,
        Option<Reason>,
        &'static str,
    );
    let cases: Vec<Case> = vec![
        (
            "stat of nothing",
            store.stat(&p("none")).await.unwrap_err(),
            ErrorKind::NotFound,
            None,
            "none",
        ),
        (
            "read below nothing",
            store.read(&p("no/such/file"), None).await.err().unwrap(),
            ErrorKind::NotFound,
            None,
            "no/such/file",
        ),
        (
            "stat through a file",
            store.stat(&p("d/file.txt/below")).await.unwrap_err(),
            ErrorKind::NotFound,
            None,
            "d/file.txt/below",
        ),
        (
            "list of nothing",
            store.list(&p("none")).await.err().unwrap(),
            ErrorKind::NotFound,
            None,
            "none",
        ),
        (
            "list through a file",
            store.list(&p("d/file.txt/below")).await.err().unwrap(),
            ErrorKind::NotFound,
            None,
            "d/file.txt/below",
        ),
        (
            "list of a file",
            store.list(&p("d/file.txt")).await.err().unwrap(),
            ErrorKind::Conflict,
            Some(Reason::NotAFolder),
            "d/file.txt",
        ),
        (
            "read of a folder",
            store.read(&p("d"), None).await.err().unwrap(),
            ErrorKind::Conflict,
            Some(Reason::IsAFolder),
            "d",
        ),
        (
            "write onto a folder",
            store
                .write_bytes(&p("d"), Bytes::from_static(b"x"))
                .await
                .unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::IsAFolder),
            "d",
        ),
        (
            "write below a file",
            store
                .write_bytes(&p("d/file.txt/a/b"), Bytes::from_static(b"x"))
                .await
                .unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::NotAFolder),
            "d/file.txt",
        ),
        (
            "folder below a file",
            store.create_dir(&p("d/file.txt/sub")).await.unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::NotAFolder),
            "d/file.txt",
        ),
        (
            "folder where a file is",
            store.create_dir(&p("d/file.txt")).await.unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::NotAFolder),
            "d/file.txt",
        ),
        (
            "delete of nothing",
            store.delete(&p("none")).await.unwrap_err(),
            ErrorKind::NotFound,
            None,
            "none",
        ),
        (
            "delete of a full folder",
            store.delete(&p("d")).await.unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::FolderNotEmpty),
            "d",
        ),
        (
            "rename of nothing",
            store.rename(&p("none"), &p("else")).await.unwrap_err(),
            ErrorKind::NotFound,
            None,
            "none",
        ),
        (
            "rename onto a file",
            store
                .rename(&p("d/file.txt"), &p("d/other.txt"))
                .await
                .unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::AlreadyExists),
            "d/other.txt",
        ),
        (
            "write that requires absence",
            store
                .write(
                    &p("d/file.txt"),
                    Body::from("z"),
                    WriteOptions::new().if_absent(),
                )
                .await
                .unwrap_err(),
            ErrorKind::Conflict,
            Some(Reason::AlreadyExists),
            "d/file.txt",
        ),
        (
            "a body shorter than promised",
            store
                .write(
                    &p("short"),
                    Body::from("abc"),
                    WriteOptions::new().expect_size(9),
                )
                .await
                .unwrap_err(),
            ErrorKind::Corrupt,
            Some(Reason::SizeMismatch),
            "short",
        ),
    ];
    for (what, error, kind, reason, path) in cases {
        assert_eq!(error.kind(), kind, "{what}: {error}");
        assert_eq!(error.reason(), reason, "{what}: {error}");
        assert_eq!(error.path(), Some(&p(path)), "{what}: {error}");
        assert!(!error.is_retryable(), "{what}: {error}");
    }
    if store.abilities().has(Ability::Copy) {
        let onto = store
            .copy(&p("d/file.txt"), &p("d/other.txt"))
            .await
            .unwrap_err();
        assert_eq!(onto.reason(), Some(Reason::AlreadyExists), "{onto}");
        assert_eq!(store.read_all(&p("d/other.txt")).await.unwrap(), "y");
        let folder = store.copy(&p("d"), &p("e")).await.unwrap_err();
        assert_eq!(folder.reason(), Some(Reason::IsAFolder), "{folder}");
        let nothing = store.copy(&p("none"), &p("e")).await.unwrap_err();
        assert_eq!(nothing.kind(), ErrorKind::NotFound, "{nothing}");
        assert!(
            !store.exists(&p("e")).await.unwrap(),
            "a failed copy leaves nothing"
        );
    }
    // Nothing above changed what was there.
    assert_eq!(store.read_all(&p("d/file.txt")).await.unwrap(), "x");
    assert_eq!(store.read_all(&p("d/other.txt")).await.unwrap(), "y");
    scratch.finish().await;
}

// --- the connection drops (ARCHITECTURE §6.4, SPEC §8.8) ---------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_dropped_connection_is_unreachable_once_and_then_redialled() {
    let scratch = Scratch::new().await;
    let wire = Wire::new().await;
    let store = SmbStore::connect(wire.route(scratch.config()))
        .await
        .unwrap();
    store
        .write_bytes(&p("kept.txt"), Bytes::from_static(b"still here"))
        .await
        .unwrap();
    let before = store.stat(&p("kept.txt")).await.unwrap();
    assert_eq!(store.connections_made(), 1);

    wire.cut();
    tokio::time::sleep(Duration::from_millis(100)).await;

    // The call that meets the dead connection says so, as "waiting".
    let lost = store.stat(&p("kept.txt")).await.unwrap_err();
    assert_eq!(lost.kind(), ErrorKind::Unreachable, "{lost}");
    assert!(lost.is_retryable() && lost.kind().is_waiting());
    // The next call dials again by itself, and finds the same file.
    let after = store.stat(&p("kept.txt")).await.unwrap();
    assert_eq!(after, before, "the same entry, the same stable ID");
    assert_eq!(store.connections_made(), 2);
    assert_eq!(store.read_all(&p("kept.txt")).await.unwrap(), "still here");

    // Through the layers the drop is invisible: the retry layer repeats a
    // read (ARCHITECTURE §6.4).
    let stacked = layer::stack(Arc::new(store.clone()), &LayerConfig::default());
    for round in 0..3 {
        wire.cut();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let entry = stacked.stat(&p("kept.txt")).await.unwrap();
        assert_eq!(entry, before, "round {round}");
        let listed = stacked.list_all(&RelPath::root()).await.unwrap();
        assert_eq!(listed.len(), 1, "round {round}");
    }
    assert_eq!(store.connections_made(), 5);
    assert_eq!(wire.accepted(), 5);

    // Several calls in flight when the wire is cut: each fails or
    // succeeds, none hangs, and one new connection serves them all.
    wire.cut();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let path = p("kept.txt");
    let results = tokio::time::timeout(
        Duration::from_secs(30),
        futures_util::future::join_all((0..8).map(|_| stacked.stat(&path))),
    )
    .await
    .expect("no call hangs");
    for result in results {
        assert_eq!(result.unwrap(), before);
    }
    assert_eq!(store.connections_made(), 6, "one redial, shared");
    scratch.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_link_that_goes_quiet_times_out_as_unreachable_and_recovers() {
    let scratch = Scratch::new().await;
    let wire = Wire::new().await;
    // The proxy's settings give up after two seconds without an answer.
    let store = SmbStore::connect(wire.route(scratch.config()))
        .await
        .unwrap();
    store
        .write_bytes(&p("kept.txt"), Bytes::from_static(b"still here"))
        .await
        .unwrap();

    // The network goes away without a word: no reset, no close.
    wire.stall(true);
    let started = Instant::now();
    let quiet = store.stat(&p("kept.txt")).await.unwrap_err();
    let waited = started.elapsed();
    eprintln!("--- quiet link: gave up after {waited:?}: {quiet}");
    assert_eq!(quiet.kind(), ErrorKind::Unreachable, "{quiet}");
    assert_eq!(quiet.reason(), Some(Reason::Timeout), "{quiet}");
    assert!(quiet.is_retryable());
    assert!(
        waited >= Duration::from_millis(1500) && waited < Duration::from_secs(10),
        "{waited:?}"
    );
    // Still quiet: the redial times out too, and is still "waiting".
    let still = store.stat(&p("kept.txt")).await.unwrap_err();
    assert_eq!(still.kind(), ErrorKind::Unreachable, "{still}");

    // The network comes back. Nothing needs telling.
    wire.stall(false);
    wire.cut();
    assert_eq!(store.read_all(&p("kept.txt")).await.unwrap(), "still here");
    scratch.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_transfer_cut_in_the_middle_fails_cleanly_and_can_be_repeated() {
    let scratch = Scratch::new().await;
    let wire = Wire::new().await;
    let store = SmbStore::connect(wire.route(scratch.config()))
        .await
        .unwrap();
    let content = pattern(8 * 1024 * 1024, 99);
    let expected = digest(&content);
    store
        .write_bytes(&p("big.bin"), Bytes::from(content.clone()))
        .await
        .unwrap();

    // A download cut after its first piece: the stream ends with one
    // error, of the waiting kind, and the bytes before it are true.
    let mut reading = store.read(&p("big.bin"), None).await.unwrap();
    let first = reading.next().await.unwrap().unwrap();
    assert_eq!(first[..], content[..first.len()]);
    wire.cut();
    let mut got = first.len();
    let mut failure = None;
    while let Some(piece) = reading.next().await {
        match piece {
            Ok(bytes) => {
                assert_eq!(bytes[..], content[got..got + bytes.len()], "no torn piece");
                got += bytes.len();
            }
            Err(error) => {
                failure = Some(error);
                break;
            }
        }
    }
    let failure = failure.expect("a cut download does not look complete");
    assert_eq!(failure.kind(), ErrorKind::Unreachable, "{failure}");
    assert!(got < content.len());
    assert!(reading.next().await.is_none(), "one error, then the end");
    // A ranged read picks up where it stopped (SPEC §8.3: offset reads).
    let rest = store
        .read_range(&p("big.bin"), ByteRange::from_offset(got as u64))
        .await
        .unwrap();
    assert_eq!(rest[..], content[got..]);

    // An upload cut in the middle: `Unreachable`. The file may be partly
    // there (this store's writes are not atomic, which is why the engine
    // uses a temporary name).
    let slow = {
        let content = content.clone();
        let wire_cut = wire.cut.clone();
        Body::from_stream(stream::iter(
            content
                .chunks(256 * 1024)
                .enumerate()
                .map(move |(index, chunk)| {
                    if index == 8 {
                        wire_cut.send_modify(|count| *count += 1);
                    }
                    Ok(Bytes::copy_from_slice(chunk))
                })
                .collect::<Vec<_>>(),
        ))
    };
    let cut = store
        .write(&p("upload.bin"), slow, WriteOptions::new())
        .await
        .unwrap_err();
    assert_eq!(cut.kind(), ErrorKind::Unreachable, "{cut}");
    if let Some(partial) = store.try_stat(&p("upload.bin")).await.unwrap() {
        eprintln!(
            "--- cut upload: a partial file of {:?} bytes was left",
            partial.size
        );
        assert!(partial.size.unwrap() < content.len() as u64);
    }

    // Through the layers, an upload whose content can be produced again
    // is repeated from the beginning and arrives whole.
    let stacked = layer::stack(Arc::new(store.clone()), &LayerConfig::default());
    let cuts = Arc::new(AtomicUsize::new(0));
    let body = {
        let (content, cuts, wire_cut) = (content.clone(), Arc::clone(&cuts), wire.cut.clone());
        Body::restartable(move || -> ByteStream {
            let attempt = cuts.fetch_add(1, Ordering::SeqCst);
            let wire_cut = wire_cut.clone();
            let chunks: Vec<_> = content
                .chunks(256 * 1024)
                .map(Bytes::copy_from_slice)
                .collect();
            Box::pin(stream::iter(chunks.into_iter().enumerate().map(
                move |(index, chunk)| {
                    // The first attempt loses its connection part-way.
                    if attempt == 0 && index == 8 {
                        wire_cut.send_modify(|count| *count += 1);
                    }
                    Ok(chunk)
                },
            )))
        })
    };
    let written = stacked
        .write(
            &p("upload.bin"),
            body,
            WriteOptions::new().expect_size(content.len() as u64),
        )
        .await
        .unwrap();
    assert_eq!(written.size, Some(content.len() as u64));
    assert!(cuts.load(Ordering::SeqCst) >= 2, "the write was repeated");
    assert_eq!(
        digest(&stacked.read_all(&p("upload.bin")).await.unwrap()),
        expected
    );
    scratch.finish().await;
}

/// A file the server thinks is open cannot really be deleted: the delete is
/// only marked, and the folder around it stays "not empty". So a read gives
/// its handle back as soon as it can, and deleting a folder allows for a
/// handle that is on its way to being closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_finished_or_abandoned_read_does_not_hold_the_file() {
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let content = pattern(6 * 1024 * 1024, 5);
    // Another client of the same server, on a connection of its own.
    let other = scratch.store().await;

    for round in 0..6 {
        let folder = p(&format!("round-{round}"));
        let file = folder.join("big.bin").unwrap();
        store
            .write_bytes(&file, Bytes::from(content.clone()))
            .await
            .unwrap();
        let mut reading = store.read(&file, None).await.unwrap();
        let mut listing = store.list(&folder).await.unwrap();
        match round % 3 {
            // Read to the end, and the stream kept (not dropped) after it.
            0 => {
                let mut total = 0;
                while let Some(piece) = reading.next().await {
                    total += piece.unwrap().len();
                }
                assert_eq!(total, content.len());
                while let Some(entry) = listing.next().await {
                    entry.unwrap();
                }
            }
            // Abandoned after the first piece, with more already asked for.
            1 => {
                reading.next().await.unwrap().unwrap();
                listing.next().await.unwrap().unwrap();
                drop(reading);
                drop(listing);
                reading = Box::pin(stream::empty());
                listing = Box::pin(stream::empty());
            }
            // Abandoned before anything was read.
            _ => {
                drop(reading);
                drop(listing);
                reading = Box::pin(stream::empty());
                listing = Box::pin(stream::empty());
            }
        }
        // Straight away, by the store that read (even rounds) or by another
        // connection, which cannot know a close is on its way (odd rounds).
        let remover = if round % 2 == 0 { &store } else { &other };
        let started = Instant::now();
        remover.delete(&file).await.unwrap();
        remover
            .delete(&folder)
            .await
            .unwrap_or_else(|error| panic!("round {round}: {error}"));
        eprintln!(
            "--- handles: round {round}: file and folder deleted in {:?}",
            started.elapsed()
        );
        assert!(!store.exists(&folder).await.unwrap());
        drop((reading, listing));
    }

    // A folder with something real in it is still refused, and at once.
    store
        .write_bytes(&p("full/file.txt"), Bytes::from_static(b"x"))
        .await
        .unwrap();
    let started = Instant::now();
    let refused = store.delete(&p("full")).await.unwrap_err();
    assert_eq!(refused.reason(), Some(Reason::FolderNotEmpty), "{refused}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a full folder is not waited for: {:?}",
        started.elapsed()
    );
    scratch.finish().await;
}

/// A write whose content never ends.
fn unfinished() -> Body {
    let first = stream::iter([Ok(Bytes::from_static(b"never "))]);
    Body::from_stream(first.chain(stream::pending()))
}

/// Runs `call` for a moment, which must not be enough for it, and drops it.
async fn begun_and_dropped<T>(call: impl Future<Output = T>) {
    let moment = Duration::from_millis(300);
    assert!(tokio::time::timeout(moment, call).await.is_err());
}

/// A store whose requests can be held back one kind at a time.
async fn held_store(scratch: &Scratch, wire: &Wire) -> SmbStore {
    let config = wire
        .route(scratch.config())
        .with_encryption(SmbEncryption::WhenDemanded);
    let store = SmbStore::connect(config).await.unwrap();
    store.probed().await.unwrap()
}

/// A write that is dropped leaves its handle open on the server until the
/// close has got there. Whoever begins the same write again at once (a copy
/// that was cancelled and started again) must not be told that somebody has
/// the file open. The close is held back for longer than a call waits for
/// handles in general.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_write_waits_for_the_handle_of_one_that_was_dropped() {
    let (scratch, wire) = (Scratch::new().await, Wire::new().await);
    let store = held_store(&scratch, &wire).await;
    let path = p("again.txt");
    begun_and_dropped(store.write(&path, unfinished(), WriteOptions::new())).await;
    let long = Duration::from_secs(3);
    wire.hold(CLOSE, long);
    let started = Instant::now();
    let again = store.write_bytes(&path, Bytes::from_static(b"again"));
    again.await.unwrap();
    assert!(started.elapsed() >= long, "{:?}", started.elapsed());
    assert_eq!(store.read_all(&path).await.unwrap(), "again");
    scratch.finish().await;
}

/// The same, dropped before the server had opened the file.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_write_waits_for_one_that_was_dropped_while_it_opened() {
    let (scratch, wire) = (Scratch::new().await, Wire::new().await);
    let store = held_store(&scratch, &wire).await;
    let path = p("again.txt");
    wire.hold(CREATE, Duration::from_millis(1000));
    wire.hold(CLOSE, Duration::from_millis(1500));
    begun_and_dropped(store.write(&path, unfinished(), WriteOptions::new())).await;
    let again = store.write_bytes(&path, Bytes::from_static(b"again"));
    again.await.unwrap();
    assert_eq!(store.read_all(&path).await.unwrap(), "again");
    scratch.finish().await;
}

/// The same, dropped while the finished file was being closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_write_waits_for_one_that_was_dropped_while_it_closed() {
    let (scratch, wire) = (Scratch::new().await, Wire::new().await);
    let store = held_store(&scratch, &wire).await;
    let path = p("again.txt");
    wire.hold(CLOSE, Duration::from_millis(1500));
    begun_and_dropped(store.write_bytes(&path, Bytes::from_static(b"first"))).await;
    let again = store.write_bytes(&path, Bytes::from_static(b"again"));
    again.await.unwrap();
    assert_eq!(store.read_all(&path).await.unwrap(), "again");
    scratch.finish().await;
}

/// A copy inside the share, dropped half-way: it leaves nothing behind, and
/// can be begun again at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_copy_on_the_server_that_was_dropped_can_be_begun_again() {
    let (scratch, wire) = (Scratch::new().await, Wire::new().await);
    let store = held_store(&scratch, &wire).await;
    if !store.abilities().has(Ability::Copy) {
        eprintln!("\n*** SKIPPED: this server does not copy inside a share. ***\n");
        scratch.finish().await;
        return;
    }
    let (from, to) = (p("from.txt"), p("to.txt"));
    let content = Bytes::from_static(b"content");
    store.write_bytes(&from, content).await.unwrap();
    wire.hold(IOCTL, Duration::from_millis(1000));
    begun_and_dropped(store.copy(&from, &to)).await;
    wire.hold(CLOSE, Duration::from_millis(1500));
    store.copy(&from, &to).await.unwrap();
    assert_eq!(store.read_all(&to).await.unwrap(), "content");
    // Not begun again: nothing is left of it.
    let other = p("other.txt");
    wire.hold(IOCTL, Duration::from_millis(1000));
    begun_and_dropped(store.copy(&from, &other)).await;
    let until = Instant::now() + Duration::from_secs(10);
    while store.exists(&other).await.unwrap() {
        assert!(Instant::now() < until, "the unfinished copy stays");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(store.read_all(&from).await.unwrap(), "content");
    scratch.finish().await;
}

/// Another program that has the file open is not waited for, and its lock
/// not hidden: the caller hears of it at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_file_that_another_program_has_open_is_said_at_once() {
    let scratch = Scratch::new().await;
    let (store, other) = (scratch.store().await, scratch.store().await);
    let path = p("theirs.txt");
    let mut theirs = Box::pin(other.write(&path, unfinished(), WriteOptions::new()));
    let moment = Duration::from_millis(300);
    assert!(tokio::time::timeout(moment, &mut theirs).await.is_err());
    let started = Instant::now();
    let ours = store.write_bytes(&path, Bytes::from_static(b"no"));
    let refused = ours.await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Conflict, "{refused}");
    assert!(refused.is_retryable(), "{refused}");
    assert!(started.elapsed() < Duration::from_secs(1));
    drop(theirs);
    other.delete(&path).await.unwrap();
    scratch.finish().await;
}

/// SPEC §8.8: the home address is tried first and the away one after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn the_away_address_is_used_when_home_does_not_answer() {
    let scratch = Scratch::new().await;
    // "Home" is a port on this machine with nothing behind it; "away" is
    // the real server by way of a proxy that counts connections.
    let home = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        listener.local_addr().unwrap().port()
    };
    let wire = Wire::new().await;
    let away = SmbAddress::new("127.0.0.1").with_port(wire.addr.port());
    let config = wire
        .route(scratch.config())
        .with_port(home)
        .with_away_address(away.clone());
    let store = SmbStore::connect(config).await.unwrap();
    let session = store.session().await.unwrap();
    assert!(session.away, "{session:?}");
    assert_eq!(session.address, away);
    store
        .write_bytes(&p("from-away.txt"), Bytes::from_static(b"hello"))
        .await
        .unwrap();

    // After a drop, the address that worked is tried first.
    wire.cut();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        store.stat(&p("from-away.txt")).await.unwrap_err().kind(),
        ErrorKind::Unreachable
    );
    assert_eq!(store.read_all(&p("from-away.txt")).await.unwrap(), "hello");
    assert!(store.session().await.unwrap().away);
    assert_eq!(wire.accepted(), 2);

    // Home answering is preferred from the start.
    let both = wire
        .route(scratch.config())
        .with_away_address(SmbAddress::new("127.0.0.1").with_port(home));
    let store = SmbStore::connect(both).await.unwrap();
    assert!(!store.session().await.unwrap().away);

    // An optional real second address for the same server.
    if let Some(host) = optional("FERRY_TEST_SMB_AWAY_HOST") {
        let real = scratch
            .config()
            .with_port(home)
            .with_connect_timeout(Duration::from_secs(3));
        // Home is this machine's closed port; away is the given host.
        let real = SmbConfig::new("127.0.0.1", real.share())
            .with_port(home)
            .with_root(real.root().clone())
            .with_credentials(real.credentials().clone())
            .with_away_address(SmbAddress::new(&host).with_port(port()));
        let store = SmbStore::connect(real).await.unwrap();
        let session = store.session().await.unwrap();
        eprintln!("--- away address {host}: {session:?}");
        assert!(session.away);
        assert_eq!(store.read_all(&p("from-away.txt")).await.unwrap(), "hello");
    }
    scratch.finish().await;
}

// --- size and number (SPEC §8.3, §23) ---------------------------------------------

/// A large file, written and read as a stream, with ranged reads that
/// serve seeking (SPEC §8.3). Prints throughput; asserts only correctness,
/// because a container on the loopback address says nothing about a NAS.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_large_file_round_trips_as_a_stream() {
    let mib: usize = optional("FERRY_TEST_SMB_BIG_MIB").map_or(64, |n| n.parse().unwrap());
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    let content = Arc::new(pattern(mib * 1024 * 1024, 4242));
    let expected = digest(&content);
    let size = content.len() as u64;

    // Written from a stream of 1 MB pieces (SPEC §9.1), never held twice.
    let body = {
        let content = Arc::clone(&content);
        Body::restartable(move || -> ByteStream {
            let content = Arc::clone(&content);
            Box::pin(stream::iter(
                (0..content.len())
                    .step_by(1024 * 1024)
                    .map(move |at| {
                        let end = (at + 1024 * 1024).min(content.len());
                        Ok(Bytes::copy_from_slice(&content[at..end]))
                    })
                    .collect::<Vec<_>>(),
            ))
        })
    };
    let started = Instant::now();
    let asked = Timestamp::from_millis(1_650_000_000_000);
    let written = store
        .write(
            &p("big.bin"),
            body,
            WriteOptions::new().expect_size(size).modified(asked),
        )
        .await
        .unwrap();
    let wrote = started.elapsed();
    assert_eq!(written.size, Some(size));
    assert!(written.modified.unwrap().same_as(asked));

    // Read back as a stream, hashing as it arrives.
    let started = Instant::now();
    let mut hasher = Sha256::new();
    let mut reading = store.read(&p("big.bin"), None).await.unwrap();
    let (mut total, mut largest) = (0u64, 0usize);
    while let Some(piece) = reading.next().await {
        let piece = piece.unwrap();
        total += piece.len() as u64;
        largest = largest.max(piece.len());
        hasher.update(&piece);
    }
    let read = started.elapsed();
    assert_eq!(total, size);
    let got: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(got, expected, "every byte came back");
    assert!(
        largest <= 1024 * 1024,
        "pieces of at most 1 MB, got {largest}"
    );
    eprintln!(
        "--- large file: {mib} MiB written at {:.1} MiB/s, read at {:.1} MiB/s",
        mib as f64 / wrote.as_secs_f64(),
        mib as f64 / read.as_secs_f64()
    );

    // Ranged reads: the start, across a piece boundary, the tail, past
    // the end, and nothing at all.
    let cases: [(u64, Option<u64>); 7] = [
        (0, Some(10)),
        (1024 * 1024 - 5, Some(10)),
        (size / 2, Some(3 * 1024 * 1024 + 17)),
        (size - 100, None),
        (size - 100, Some(1000)),
        (size, Some(10)),
        (size + 5, None),
    ];
    for (offset, length) in cases {
        let range = ByteRange { offset, length };
        let (start, end) = range.clamp(size);
        let started = Instant::now();
        let bytes = store.read_range(&p("big.bin"), range).await.unwrap();
        assert_eq!(
            bytes[..],
            content[start as usize..end as usize],
            "range {offset}+{length:?}"
        );
        eprintln!(
            "--- large file: range {offset}+{length:?} ({} bytes) in {:?}",
            bytes.len(),
            started.elapsed()
        );
    }

    // Several seeks at once, as a video player makes them.
    let started = Instant::now();
    let seeks = futures_util::future::join_all((0..8u64).map(|k| {
        let store = store.clone();
        let content = Arc::clone(&content);
        async move {
            let offset = k * (size / 8);
            let bytes = store
                .read_range(&p("big.bin"), ByteRange::new(offset, 256 * 1024))
                .await
                .unwrap();
            assert_eq!(
                bytes[..],
                content[offset as usize..offset as usize + bytes.len()]
            );
        }
    }));
    seeks.await;
    eprintln!(
        "--- large file: 8 seeks of 256 KiB at once in {:?}",
        started.elapsed()
    );

    // A copy inside the share does not come through the phone.
    if store.abilities().has(Ability::Copy) {
        let started = Instant::now();
        let copy = store.copy(&p("big.bin"), &p("copy.bin")).await.unwrap();
        eprintln!(
            "--- large file: server-side copy in {:?}",
            started.elapsed()
        );
        assert_eq!(copy.size, Some(size));
        assert!(
            copy.modified.unwrap().same_as(asked),
            "a copy keeps the time"
        );
        let tail = store
            .read_range(&p("copy.bin"), ByteRange::from_offset(size - 4096))
            .await
            .unwrap();
        assert_eq!(tail[..], content[content.len() - 4096..]);
    }

    // Stopping a download early costs nothing more.
    let mut partial = store.read(&p("big.bin"), None).await.unwrap();
    let first = partial.next().await.unwrap().unwrap();
    assert_eq!(first[..], content[..first.len()]);
    drop(partial);
    assert!(
        store.exists(&p("big.bin")).await.unwrap(),
        "the connection is fine"
    );

    let usage = store.usage().await.unwrap();
    eprintln!("--- usage: {usage:?}");
    assert!(usage.total.unwrap() >= usage.available.unwrap());
    scratch.finish().await;
}

/// Many small files: the shape of a real sync. Prints rates.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn many_small_files_are_written_listed_and_removed() {
    const COUNT: usize = 600;
    let scratch = Scratch::new().await;
    let store = scratch.store().await;
    // As the engine does it: four at a time (ARCHITECTURE §6.4).
    let stacked: Arc<dyn Store> = layer::stack(Arc::new(store.clone()), &LayerConfig::default());

    let started = Instant::now();
    stream::iter(0..COUNT)
        .for_each_concurrent(8, |index| {
            let stacked = Arc::clone(&stacked);
            async move {
                let path = p(&format!("many/sub-{}/file-{index:04}.txt", index % 7));
                let entry = stacked
                    .write(
                        &path,
                        Body::from(format!("file number {index}")),
                        WriteOptions::new()
                            .modified(Timestamp::from_secs(1_600_000_000 + index as i64)),
                    )
                    .await
                    .unwrap();
                assert!(entry.store_id.is_some() || !stacked.abilities().has(Ability::StableIds));
            }
        })
        .await;
    let wrote = started.elapsed();

    let started = Instant::now();
    let walked = store.walk_all(&p("many")).await.unwrap();
    let walk = started.elapsed();
    let files: Vec<&Entry> = walked.iter().filter(|e| e.is_file()).collect();
    assert_eq!(files.len(), COUNT);
    assert_eq!(walked.iter().filter(|e| e.is_folder()).count(), 7);
    // Every entry is whole: size, time, and an identity unlike any other.
    let ids: BTreeSet<_> = files.iter().filter_map(|e| e.store_id.clone()).collect();
    if store.abilities().has(Ability::StableIds) {
        assert_eq!(ids.len(), COUNT, "every file has an ID of its own");
    }
    for entry in &files {
        let index: i64 = entry.name()[5..9].parse().unwrap();
        assert_eq!(
            entry.size,
            Some(format!("file number {index}").len() as u64)
        );
        assert!(
            entry
                .modified
                .unwrap()
                .same_as(Timestamp::from_secs(1_600_000_000 + index)),
            "{entry:?}"
        );
        assert_eq!(entry.kind, EntryKind::File);
    }

    // One folder of many entries, listed lazily: the first entry arrives
    // without the rest, and dropping the listing is fine.
    store.create_dir(&p("flat")).await.unwrap();
    stream::iter(0..COUNT)
        .for_each_concurrent(8, |index| {
            let stacked = Arc::clone(&stacked);
            async move {
                stacked
                    .write_bytes(&p(&format!("flat/{index:04}")), Bytes::from_static(b"."))
                    .await
                    .unwrap();
            }
        })
        .await;
    let started = Instant::now();
    let mut listing = store.list(&p("flat")).await.unwrap();
    assert!(listing.next().await.unwrap().is_ok());
    drop(listing);
    let first = started.elapsed();
    let started = Instant::now();
    let flat = store.list_all(&p("flat")).await.unwrap();
    let list = started.elapsed();
    assert_eq!(flat.len(), COUNT);
    let names: BTreeSet<_> = flat.iter().map(|e| e.name().to_owned()).collect();
    assert_eq!(names.len(), COUNT, "no entry twice, none missing");

    let started = Instant::now();
    stream::iter(files.iter().map(|e| e.path.clone()))
        .for_each_concurrent(8, |path| {
            let stacked = Arc::clone(&stacked);
            async move {
                assert!(!stacked.read_all(&path).await.unwrap().is_empty());
            }
        })
        .await;
    let read = started.elapsed();

    let started = Instant::now();
    remove_tree(&store, &p("many")).await.unwrap();
    let removed = started.elapsed();
    assert!(!store.exists(&p("many")).await.unwrap());

    let rate = |elapsed: Duration| COUNT as f64 / elapsed.as_secs_f64();
    eprintln!(
        "--- {COUNT} small files: written {:.0}/s, walked in {walk:?}, read {:.0}/s, removed {:.0}/s; \
         a folder of {COUNT} listed in {list:?} (first entry after {first:?})",
        rate(wrote),
        rate(read),
        rate(removed),
    );
    assert_eq!(store.connections_made(), 1, "all of it on one connection");
    scratch.finish().await;
}

// --- all of a server's shares (SPEC §8.11) -------------------------------------

/// The server under test with no share named: all of its shares.
fn server_config() -> SmbConfig {
    SmbConfig::server(setting("FERRY_TEST_SMB_HOST"))
        .with_port(port())
        .with_credentials(credentials())
}

/// A share's name as the first name of a path on the server.
fn in_share(share: &str, rest: &RelPath) -> RelPath {
    p(share).join_path(rest)
}

/// The top of the server lists the shares this account can open, opens
/// each once to find out, and keeps them: one connection, one session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn the_top_of_a_server_lists_the_shares_the_account_can_open() {
    let share = setting("FERRY_TEST_SMB_SHARE");
    let server = SmbServer::connect(server_config()).await.unwrap();
    // Signed in, and nothing opened yet.
    assert_eq!((server.connections_made(), server.shares_opened()), (1, 0));
    assert!(!server.abilities().has(Ability::Usage));

    let top = server.list_all(&RelPath::root()).await.unwrap();
    let names: Vec<&str> = top.iter().map(Entry::name).collect();
    eprintln!("--- all shares: the top lists {names:?}");
    assert!(names.contains(&share.as_str()), "{names:?}");
    for entry in &top {
        assert!(entry.is_folder() && entry.share, "{entry:?}");
        assert_eq!(entry.hidden, entry.name().ends_with('$'), "{entry:?}");
    }
    for extra in [
        "FERRY_TEST_SMB_READONLY_SHARE",
        "FERRY_TEST_SMB_ENCRYPTED_SHARE",
        "FERRY_TEST_SMB_GUEST_SHARE",
    ] {
        if let Some(extra) = optional(extra) {
            assert!(names.contains(&extra.as_str()), "{extra} in {names:?}");
        }
    }
    // Every share the server offered was opened to find out, once.
    let opened = server.shares_opened();
    eprintln!(
        "--- all shares: {opened} tree connects for {} listed",
        top.len()
    );
    assert!(opened >= top.len() as u64);
    // Looking again, and going into the shares, opens nothing more.
    let again = server.list_all(&RelPath::root()).await.unwrap();
    assert_eq!(again.len(), top.len());
    for entry in &top {
        server.list_all(&entry.path).await.unwrap();
    }
    assert_eq!(
        (server.connections_made(), server.shares_opened()),
        (1, top.len() as u64),
        "a share is opened once and kept, a refused one is not knocked on again"
    );
    // The top is a folder; a share that does not exist is not found.
    assert!(server.stat(&RelPath::root()).await.unwrap().is_folder());
    assert!(server.stat(&p(&share)).await.unwrap().share);
    let missing = server
        .stat(&p("ferry-no-such-share/a.txt"))
        .await
        .unwrap_err();
    assert!(missing.is_not_found(), "{missing}");
    // It is the share that is not there, and the error names it.
    assert_eq!(missing.path(), Some(&p("ferry-no-such-share")));
    server.disconnect().await;
}

/// A share the server lists and this account cannot open is left out of
/// the list, without failing it, and says `Permission` when it is named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_share_the_account_cannot_open_is_left_out_of_the_list() {
    let locked = need!("FERRY_TEST_SMB_LOCKED_SHARE");
    let share = setting("FERRY_TEST_SMB_SHARE");
    // The server does list it: this is not "access based share
    // enumeration" doing the work.
    let offered = list_shares(&server_config()).await.unwrap();
    assert!(offered.iter().any(|s| s.name == locked), "{offered:?}");

    let server = SmbServer::connect(server_config()).await.unwrap();
    let top = server.list_all(&RelPath::root()).await.unwrap();
    let names: Vec<&str> = top.iter().map(Entry::name).collect();
    eprintln!("--- locked share: offered {offered:?}, listed {names:?}");
    assert!(names.contains(&share.as_str()), "{names:?}");
    assert!(!names.contains(&locked.as_str()), "{names:?}");

    let refused = server.list_all(&p(&locked)).await.unwrap_err();
    eprintln!("--- locked share: named in a path: {refused}");
    assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
    let refused = server
        .write_bytes(&p(&locked).join("a.txt").unwrap(), Bytes::from_static(b"x"))
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
    // The refusal did not hurt the connection or the other shares.
    server.list_all(&p(&share)).await.unwrap();
    assert_eq!(server.connections_made(), 1);
    server.disconnect().await;
}

/// The same rule seen by a guest: of everything the server lists, only
/// the share that admits guests is at the top, and a share that wants an
/// account answers `Permission`, which says nothing about the connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_guest_sees_only_the_shares_that_admit_guests() {
    let guest_share = need!("FERRY_TEST_SMB_GUEST_SHARE");
    let share = setting("FERRY_TEST_SMB_SHARE");
    if optional("FERRY_TEST_SMB_USER").is_none() {
        eprintln!("\n*** SKIPPED: the account under test is the guest itself. ***\n");
        return;
    }
    let config = server_config().with_credentials(SmbCredentials::Guest);
    let offered = list_shares(&config).await.unwrap();
    assert!(offered.iter().any(|s| s.name == share), "{offered:?}");

    let server = SmbServer::connect(config).await.unwrap();
    let top = server.list_all(&RelPath::root()).await.unwrap();
    let names: Vec<&str> = top.iter().map(Entry::name).collect();
    eprintln!(
        "--- guest: offered {:?}, listed {names:?}",
        offered.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    assert!(names.contains(&guest_share.as_str()), "{names:?}");
    assert!(!names.contains(&share.as_str()), "{names:?}");
    let refused = server.list_all(&p(&share)).await.unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Permission, "{refused}");
    server.list_all(&p(&guest_share)).await.unwrap();
    assert_eq!(server.connections_made(), 1);
    server.disconnect().await;
}

/// A share is opened when it is first used and not before, and all of
/// them share one connection, which is brought back as one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn shares_are_opened_when_first_used_on_one_connection() {
    let second = need!("FERRY_TEST_SMB_GUEST_SHARE");
    let share = setting("FERRY_TEST_SMB_SHARE");
    let server = SmbServer::new(server_config());
    assert_eq!((server.connections_made(), server.shares_opened()), (0, 0));

    server.list_all(&p(&share)).await.unwrap();
    assert_eq!((server.connections_made(), server.shares_opened()), (1, 1));
    server.list_all(&p(&second)).await.unwrap();
    assert_eq!((server.connections_made(), server.shares_opened()), (1, 2));
    // Another spelling of a share is the same share.
    server.list_all(&p(&share.to_uppercase())).await.unwrap();
    server.stat(&p(&second)).await.unwrap();
    assert_eq!((server.connections_made(), server.shares_opened()), (1, 2));

    // A store of one share's folder, as a sync's side has, is on the same
    // connection and the same open share.
    let side = server.share_store(&share, RelPath::root());
    side.list_all(&RelPath::root()).await.unwrap();
    assert_eq!((side.connections_made(), side.shares_opened()), (1, 2));
    let first = side.session().await.unwrap();
    let other = server
        .share_store(&second, RelPath::root())
        .session()
        .await
        .unwrap();
    eprintln!(
        "--- one connection: {share} serial {:#x}, {second} serial {:#x}",
        first.volume_serial, other.volume_serial
    );

    // Both shares at once, many calls: one connection carries them.
    let calls = (0..16).map(|n| {
        let server = server.clone();
        let path = p(if n % 2 == 0 { &share } else { &second });
        async move { server.list_all(&path).await.map(|_| ()) }
    });
    for done in futures_util::future::join_all(calls).await {
        done.unwrap();
    }
    assert_eq!((server.connections_made(), server.shares_opened()), (1, 2));

    // After the connection is gone, the next call brings it back, and
    // each share is opened again when it is next used.
    server.disconnect().await;
    server.list_all(&p(&second)).await.unwrap();
    assert_eq!((server.connections_made(), server.shares_opened()), (2, 3));
    side.list_all(&RelPath::root()).await.unwrap();
    assert_eq!((server.connections_made(), server.shares_opened()), (2, 4));
    server.disconnect().await;
}

/// The same file through the server and through its share is the same
/// file: the same bytes, the same identity. And the top holds shares
/// only, on a real server as on the stand-in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_path_on_the_server_is_the_same_file_as_in_its_share() {
    let scratch = Scratch::new().await;
    let share = setting("FERRY_TEST_SMB_SHARE");
    // Where the scratch folder is, seen from the top of the server.
    let here = in_share(&share, scratch.config().root());
    let server = SmbServer::connect(server_config()).await.unwrap();

    let file = here.join("sub").unwrap().join("a.txt").unwrap();
    let written = server
        .write_bytes(&file, Bytes::from_static(b"through the server"))
        .await
        .unwrap();
    assert_eq!(written.path, file);
    let listed = server.list_all(&here.join("sub").unwrap()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].path, file);
    assert!(!listed[0].share);

    // A connection to the one share sees it, with the same identity.
    let single = scratch.store().await;
    let seen = single.stat(&p("sub/a.txt")).await.unwrap();
    assert_eq!(
        single.read_all(&p("sub/a.txt")).await.unwrap(),
        "through the server"
    );
    assert!(seen.store_id.is_some());
    assert_eq!(seen.store_id, written.store_id);
    // So does the share's store on the server's own connection: what a
    // sync's side is.
    let side = server.share_store(&share, scratch.config().root().clone());
    assert_eq!(
        side.stat(&p("sub/a.txt")).await.unwrap().store_id,
        seen.store_id
    );
    let usage = side.usage().await.unwrap();
    assert!(usage.total.is_some_and(|total| total > 0), "{usage:?}");

    // A rename inside a share is the share's own: the identity survives.
    let renamed = server
        .rename(&file, &here.join("b.txt").unwrap())
        .await
        .unwrap();
    assert_eq!(renamed.path, here.join("b.txt").unwrap());
    assert_eq!(renamed.store_id, written.store_id);

    // Nothing is made, renamed or deleted at the top.
    for refused in [
        server
            .create_dir(&p("ferry-test-no-such-share"))
            .await
            .unwrap_err(),
        server.delete(&p(&share)).await.unwrap_err(),
        server
            .rename(&p(&share), &p("ferry-test-other-name"))
            .await
            .map(|_| ())
            .unwrap_err(),
        server
            .write_bytes(&p("ferry-test-file.txt"), Bytes::from_static(b"x"))
            .await
            .map(|_| ())
            .unwrap_err(),
    ] {
        assert_eq!(refused.kind(), ErrorKind::Unsupported, "{refused}");
        assert_eq!(refused.reason(), Some(Reason::ShareLevel), "{refused}");
    }
    server.create_dir(&p(&share)).await.unwrap();
    server.disconnect().await;
    single.disconnect().await;
    scratch.finish().await;
}

/// A share's folder taken from the server's connection is a whole store:
/// it passes the suite every backend passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn a_shares_folder_on_the_servers_connection_passes_the_conformance_suite() {
    let scratch = Scratch::new().await;
    let share = setting("FERRY_TEST_SMB_SHARE");
    let server = SmbServer::connect(server_config()).await.unwrap();
    // Busy the connection with another share first, as a person browsing
    // would have.
    server.list_all(&RelPath::root()).await.unwrap();
    let side = server
        .share_store(&share, scratch.config().root().clone())
        .probed()
        .await
        .unwrap();
    let report = conformance::run(&side).await;
    show("a share's folder on the server's connection", &report);
    report.assert_passed();
    assert!(
        report.passed() >= 40,
        "the suite ran almost nothing: {report}"
    );
    assert_eq!(server.connections_made(), 1);
    server.disconnect().await;
    scratch.finish().await;
}

/// Between two shares a copy is read and written, and a move is that and
/// then a delete (SPEC §8.11).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs an SMB server: make stores-up, then make test-stores (or make test-smb against a NAS)"]
async fn files_are_copied_and_moved_between_two_shares() {
    let second = need!("FERRY_TEST_SMB_GUEST_SHARE");
    let share = setting("FERRY_TEST_SMB_SHARE");
    let server = SmbServer::connect(server_config()).await.unwrap();
    let name = unique("ferry-test-across");
    let here = p(&share).join(&name).unwrap();
    let there = p(&second).join(&name).unwrap();

    // Larger than one read, so that it crosses in pieces.
    let content = pattern(3 * 1024 * 1024 + 17, 7);
    let when = Timestamp::from_millis(1_600_000_000_000);
    let source = here.join("big.bin").unwrap();
    server
        .write(
            &source,
            Body::from(Bytes::from(content.clone())),
            WriteOptions::new().modified(when),
        )
        .await
        .unwrap();

    let started = Instant::now();
    let copied = server
        .copy(&source, &there.join("copy.bin").unwrap())
        .await
        .unwrap();
    eprintln!("--- across shares: 3 MiB copied in {:?}", started.elapsed());
    assert_eq!(copied.path, there.join("copy.bin").unwrap());
    assert_eq!(copied.size, Some(content.len() as u64));
    assert_eq!(copied.modified, Some(when));
    let read = server.read_all(&copied.path).await.unwrap();
    assert_eq!(digest(&read), digest(&content));
    assert!(server.exists(&source).await.unwrap());
    // A copy never replaces.
    let clash = server.copy(&source, &copied.path).await.unwrap_err();
    assert_eq!(clash.reason(), Some(Reason::AlreadyExists), "{clash}");

    // A file moves: there afterwards, not here.
    let moved = server
        .rename(&source, &there.join("moved.bin").unwrap())
        .await
        .unwrap();
    assert_eq!(moved.size, Some(content.len() as u64));
    assert_eq!(moved.modified, Some(when));
    assert!(!server.exists(&source).await.unwrap());
    assert_eq!(
        digest(&server.read_all(&moved.path).await.unwrap()),
        digest(&content)
    );

    // A folder moves with everything in it.
    let album = here.join("album").unwrap();
    for (file, bytes) in [
        ("1.jpg", "one"),
        ("raw/2.dng", "two"),
        ("raw/deep/3.txt", "three"),
    ] {
        server
            .write_bytes(&album.join_path(&p(file)), Bytes::from(bytes))
            .await
            .unwrap();
    }
    server
        .create_dir(&album.join("empty").unwrap())
        .await
        .unwrap();
    let target = there.join("album").unwrap();
    let moved = server.rename(&album, &target).await.unwrap();
    assert!(moved.is_folder());
    assert_eq!(moved.path, target);
    assert!(!server.exists(&album).await.unwrap());
    let arrived: BTreeSet<String> = server
        .walk_all(&target)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| {
            entry
                .path
                .strip_prefix(&target)
                .unwrap()
                .as_str()
                .to_owned()
        })
        .collect();
    let expected: BTreeSet<String> = [
        "1.jpg",
        "empty",
        "raw",
        "raw/2.dng",
        "raw/deep",
        "raw/deep/3.txt",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(arrived, expected);
    assert_eq!(
        server
            .read_all(&target.join_path(&p("raw/deep/3.txt")))
            .await
            .unwrap(),
        "three"
    );
    // A move never replaces either.
    server
        .write_bytes(&here.join("x.txt").unwrap(), Bytes::from("x"))
        .await
        .unwrap();
    let clash = server
        .rename(&here.join("x.txt").unwrap(), &moved.path)
        .await
        .unwrap_err();
    assert_eq!(clash.reason(), Some(Reason::AlreadyExists), "{clash}");
    assert!(server.exists(&here.join("x.txt").unwrap()).await.unwrap());

    assert_eq!(server.connections_made(), 1, "all of it on one connection");
    remove_tree(&server, &here).await.unwrap();
    remove_tree(&server, &there).await.unwrap();
    server.disconnect().await;
}
