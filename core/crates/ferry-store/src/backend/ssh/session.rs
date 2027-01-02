//! One connection to one computer: reached, checked, signed in to, shared
//! by everything that uses the computer, and brought back.
//!
//! The order is fixed and is what keeps a person's secrets safe: the
//! computer proves which one it is, its key is compared with the accepted
//! one, and only then is anything sent that says who is asking.
//!
//! As with SMB, this backend never repeats a request by itself. When the
//! connection dies, the call that noticed fails as `Unreachable` and the
//! next call connects again (ARCHITECTURE §6.4).

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use russh::client::{self, AuthResult, DisconnectReason, KeyboardInteractiveAuthResponse};
use russh::keys::{PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, Disconnect, MethodKind, MethodSet};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use super::config::{SshConfig, SshCredentials};
use super::heard::{Heard, Listened};
use super::keys::{self, HostKey};
use super::quote;
use super::shell::Shell;
use super::ways::{Files, Opened};
use crate::error::{Error, ErrorKind, Reason, Result};

/// How many connections in a row may break between sending the password or
/// key and the answer, before that counts as a refusal. Some servers say no
/// by hanging up, and asking on and on is what gets an address banned.
const CUT_SHORT_LIMIT: u32 = 2;

/// How long the answer "another key than the accepted one" is given from
/// memory. Asking again sends nothing about the person, so it is only a
/// matter of not knocking at a stranger's door all the time.
const CHANGED_KEY_PAUSE: Duration = Duration::from_secs(60);

/// How much output of a command is read at most.
const OUTPUT_LIMIT: usize = 64 * 1024;

/// What the connection in use is.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SshSessionInfo {
    /// The address that answered, as configured.
    pub host: String,
    /// Whether that was the away address.
    pub away: bool,
    /// The IP address and port it turned out to be.
    pub peer: SocketAddr,
}

/// What a command printed. `Debug` shows how much and not what: it may be
/// a secret, as mosh-server's key is.
pub struct Output {
    /// What it wrote, at most 64 KB.
    pub stdout: Zeroizing<Vec<u8>>,
    /// What it ended with, when the computer said.
    pub exit_status: Option<u32>,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Output")
            .field("bytes", &self.stdout.len())
            .field("exit_status", &self.exit_status)
            .finish()
    }
}

/// What the library tells us about a connection while it lives.
#[derive(Default)]
struct Seen {
    host_key: Option<PublicKey>,
    /// The computer ended the connection with a message of its own.
    said_goodbye: bool,
}

type Shared = Arc<StdMutex<Seen>>;

fn seen(shared: &Shared) -> std::sync::MutexGuard<'_, Seen> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Compares the computer's key with the accepted one. The library calls it
/// after the computer has proven that it holds the key and before anything
/// else is sent.
struct Guard {
    /// `None`: the key is only being asked for, and is never accepted.
    accepted: Option<PublicKey>,
    seen: Shared,
}

impl client::Handler for Guard {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        shown: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        // Certificates are not asked for, so none is accepted.
        let PublicKeyOrCertificate::PublicKey { key, .. } = shown else {
            return Ok(false);
        };
        let same = self
            .accepted
            .as_ref()
            .is_some_and(|accepted| accepted.key_data() == key.key_data());
        seen(&self.seen).host_key = Some(key.clone());
        Ok(same)
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> std::result::Result<(), Self::Error> {
        match reason {
            DisconnectReason::ReceivedDisconnect(_) => {
                seen(&self.seen).said_goodbye = true;
                Ok(())
            }
            DisconnectReason::Error(error) => Err(error),
        }
    }
}

fn library_config(accepted: Option<&PublicKey>, keep_alive: Duration) -> client::Config {
    let mut config = client::Config::default();
    config.nodelay = true;
    config.keepalive_interval = Some(keep_alive);
    config.keepalive_max = 2;
    config.preferred.key = keys::ordered(&config.preferred.key, accepted).into();
    config
}

/// What a failure of the SSH library means here. Its text is not used: it
/// may name what the other side sent.
fn map(error: &russh::Error) -> Error {
    use russh::Error as Ssh;
    match error {
        Ssh::NoCommonAlgo { .. } => {
            Error::unsupported("no way of encrypting in common with this computer")
                .with_reason(Reason::NoCommonEncryption)
        }
        Ssh::IO(io) => Error::unreachable(format!("the connection failed ({})", io.kind())),
        Ssh::Version => Error::unreachable("what answers at this address does not speak SSH"),
        Ssh::ConnectionTimeout | Ssh::KeepaliveTimeout | Ssh::InactivityTimeout => {
            Error::unreachable("the computer stopped answering").with_reason(Reason::Timeout)
        }
        _ => Error::unreachable("the connection to the computer was lost"),
    }
}

fn host_key_changed() -> Error {
    Error::auth("the computer shows another key than the accepted one")
        .with_reason(Reason::HostKeyChanged)
}

fn host_key_unknown() -> Error {
    Error::auth("nobody has accepted this computer's key yet").with_reason(Reason::HostKeyUnknown)
}

fn refused() -> Error {
    Error::auth("the computer refused the sign-in")
}

fn wrong_method() -> Error {
    Error::auth("the computer does not take this way of signing in")
        .with_reason(Reason::SignInMethod)
}

fn no_files() -> Error {
    Error::unsupported("the computer does not give this account its files")
        .with_reason(Reason::NoFiles)
}

/// The files can be reached, but not in the way the connection knows.
fn another_way() -> Error {
    Error::unsupported(
        "the computer no longer gives its files as before, and another way may show other folders",
    )
    .with_reason(Reason::FilesAnotherWay)
}

fn asks_for_more() -> Error {
    Error::auth("the computer asks for more than one thing to sign in")
        .with_reason(Reason::SignInMore)
}

/// Opens the TCP connection.
async fn dial(host: &str, port: u16, patience: Duration) -> Result<(TcpStream, SocketAddr)> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let socket = match tokio::time::timeout(patience, TcpStream::connect((host, port))).await {
        Ok(Ok(socket)) => socket,
        Ok(Err(error)) => {
            return Err(Error::unreachable(format!(
                "the computer could not be reached ({})",
                error.kind()
            ))
            .with_source(error));
        }
        Err(_) => return Err(Error::timeout(patience)),
    };
    let _ = socket.set_nodelay(true);
    let peer = socket
        .peer_addr()
        .map_err(|error| Error::unreachable("the connection closed at once").with_source(error))?;
    Ok((socket, peer))
}

/// Asks a computer for its key. Nothing but the protocol's own opening is
/// sent: no user name, no secret, no path.
///
/// # Errors
///
/// `Unreachable`, or `Unsupported` with [`Reason::NoCommonEncryption`].
pub async fn host_key(host: &str, port: u16, patience: Duration) -> Result<HostKey> {
    let (socket, _) = dial(host.trim(), port, patience).await?;
    let shared = Shared::default();
    let guard = Guard {
        accepted: None,
        seen: Arc::clone(&shared),
    };
    let config = Arc::new(library_config(None, SshConfig::KEEP_ALIVE));
    let met = tokio::time::timeout(patience, client::connect_stream(config, socket, guard)).await;
    if let Some(key) = seen(&shared).host_key.take() {
        return HostKey::of(&key);
    }
    match met {
        Ok(Ok(_)) => Err(Error::internal("a computer's key was not checked")),
        Ok(Err(error)) => Err(map(&error)),
        Err(_) => Err(Error::timeout(patience)),
    }
}

/// The way to a computer's files that was found.
#[derive(Default)]
enum Found {
    #[default]
    NotTried,
    Files(Files),
    /// No way, or only another than the known one, at this time.
    None(Instant, Error),
}

/// How long "no files", or "only another way", is given from memory.
const NO_FILES_PAUSE: Duration = Duration::from_secs(30);

pub(super) fn lost() -> Error {
    Error::unreachable("the connection to the computer was lost")
}

/// A connection that is signed in.
pub(super) struct Link {
    generation: u64,
    dead: Arc<AtomicU64>,
    heard: Heard,
    handle: client::Handle<Guard>,
    pub(super) info: SshSessionInfo,
    /// The way to its files, found on first use.
    files: Mutex<Found>,
    /// Whether a command can be run, once it was tried.
    shell: Mutex<Option<bool>>,
    /// Who keeps channels that wait for nothing.
    keeper: OnceLock<Weak<Shell>>,
}

impl Link {
    /// Opens a channel. A computer allows only so many at a time: one that
    /// refuses gets back those that wait for nothing, and a moment.
    pub(super) async fn channel(&self, patience: Duration) -> Result<Channel<client::Msg>> {
        let nothing_waits = || {
            if let Some(keeper) = self.keeper.get().and_then(Weak::upgrade) {
                keeper.let_go();
            }
            None
        };
        let opened = self.channel_or(patience, nothing_waits).await?;
        Ok(opened.unwrap_or_else(|channel| channel))
    }

    /// Opens a channel, or takes what `instead` has as long as the computer
    /// has no room for one.
    pub(super) async fn channel_or<T>(
        &self,
        patience: Duration,
        instead: impl Fn() -> Option<T>,
    ) -> Result<std::result::Result<Channel<client::Msg>, T>> {
        const ROOM_COMES: Duration = Duration::from_secs(15);
        let began = Instant::now();
        let mut pause = Duration::from_millis(20);
        loop {
            match tokio::time::timeout(patience, self.handle.channel_open_session()).await {
                Ok(Ok(channel)) => return Ok(Ok(channel)),
                Ok(Err(russh::Error::ChannelOpenFailure(_))) => {}
                Ok(Err(error)) => return Err(map(&error)),
                Err(_) => return Err(Error::timeout(patience)),
            }
            if let Some(found) = instead() {
                return Ok(Err(found));
            }
            if self.keeper.get().is_none() || began.elapsed() > patience.min(ROOM_COMES) {
                return Err(Error::unreachable(
                    "the computer allows no more sessions on this connection",
                ));
            }
            tokio::time::sleep(pause).await;
            pause = (pause * 2).min(Duration::from_millis(200));
        }
    }

    pub(super) fn kept_by(&self, keeper: &Arc<Shell>) {
        let _ = self.keeper.set(Arc::downgrade(keeper));
    }

    pub(super) fn is_closed(&self) -> bool {
        self.handle.is_closed()
    }

    /// Waits for the computer's answer, which says that everything sent
    /// before has arrived. Without any sign of life for `patience` the
    /// connection is finished, and whatever else uses it hears so. On a busy
    /// line the answer comes late, and is waited for.
    pub(super) async fn is_heard(&self, patience: Duration) -> Result<()> {
        let answer = tokio::select! {
            answer = self.handle.send_ping() => answer,
            () = self.heard.silent_for(patience) => {
                let goodbye = self.handle.disconnect(Disconnect::ByApplication, "", "en");
                let _ = tokio::time::timeout(Duration::from_millis(200), goodbye).await;
                self.dead.fetch_max(self.generation, Ordering::SeqCst);
                return Err(Error::timeout(patience));
            }
        };
        match answer {
            // The library says yes as well when the line broke meanwhile.
            Ok(()) if self.is_closed() => Err(Error::unreachable(
                "the connection to the computer was lost",
            )),
            Ok(()) => Ok(()),
            Err(error) => Err(map(&error)),
        }
    }
}

/// Waits for the answer to a request on a channel: yes or no.
pub(super) async fn answered(
    channel: &mut Channel<client::Msg>,
    patience: Duration,
) -> Result<bool> {
    let waiting = async {
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Success) => return Ok(true),
                Some(ChannelMsg::Failure | ChannelMsg::Close) => return Ok(false),
                Some(_) => {}
                None => {
                    return Err(Error::unreachable(
                        "the connection to the computer was lost",
                    ));
                }
            }
        }
    };
    tokio::time::timeout(patience, waiting)
        .await
        .unwrap_or_else(|_| Err(Error::timeout(patience)))
}

#[derive(Default)]
struct State {
    link: Option<Arc<Link>>,
    generation: u64,
    prefer_away: bool,
    /// The last failure to connect, for those who were waiting for it.
    failed: Option<(Instant, Error)>,
    /// The computer said no. Not asked again until somebody changes
    /// something or asks for it ([`Sessions::ask_again`]).
    refused: Option<Error>,
    changed_key: Option<Instant>,
    cut_short: u32,
}

/// How Ferry reaches the files of a computer (SPEC §8.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FilesWay {
    /// The file server the computer offers.
    Sftp,
    /// The computer's file server, which it does not offer and Ferry starts.
    SftpProgram,
    /// The computer's own commands.
    Commands,
    /// One that a later Ferry knows and this one does not. It is never
    /// found, and no other is taken in its place without being asked.
    Unknown,
}

impl FilesWay {
    /// Whether both certainly show the same folders under the same path: the
    /// two that run a command do. What a computer offers as SFTP may have a
    /// root of its own.
    #[must_use]
    pub const fn sees_as(self, other: Self) -> bool {
        match (self, other) {
            (Self::Sftp, Self::Sftp) => true,
            (Self::SftpProgram | Self::Commands, other) => {
                matches!(other, Self::SftpProgram | Self::Commands)
            }
            _ => false,
        }
    }

    /// A stable name.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Sftp => "sftp",
            Self::SftpProgram => "sftp-program",
            Self::Commands => "commands",
            Self::Unknown => "unknown",
        }
    }
}

/// What is known of the way to the computer's files once it was found.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Facts(u16);

impl Facts {
    const KNOWN: u16 = 1;
    const REPLACES: u16 = 2;
    const COPIES: u16 = 4;
    const USAGE: u16 = 8;
    const NO_TIMES: u16 = 16;
    const NO_SETTING: u16 = 32;
    const PROGRAM: u16 = 64;
    const COMMANDS: u16 = 128;

    pub(super) fn new(replaces: bool, copies: bool, usage: bool) -> Self {
        Self(Self::KNOWN)
            .with(Self::REPLACES, replaces)
            .with(Self::COPIES, copies)
            .with(Self::USAGE, usage)
    }

    fn with(self, bit: u16, on: bool) -> Self {
        Self(if on { self.0 | bit } else { self.0 & !bit })
    }

    /// Whether times are seen, and can be set.
    pub(super) fn with_times(self, seen: bool, set: bool) -> Self {
        self.with(Self::NO_TIMES, !seen)
            .with(Self::NO_SETTING, !set)
    }

    pub(super) fn with_way(self, way: FilesWay) -> Self {
        self.with(Self::PROGRAM, way == FilesWay::SftpProgram)
            .with(Self::COMMANDS, way == FilesWay::Commands)
    }

    /// Whether anything is known yet.
    pub(super) fn known(self) -> bool {
        self.0 & Self::KNOWN != 0
    }

    /// Whether a file can take another's place in one step.
    pub(super) fn replaces(self) -> bool {
        self.0 & Self::REPLACES != 0
    }

    /// Whether the computer copies files by itself.
    pub(super) fn copies(self) -> bool {
        self.0 & Self::COPIES != 0
    }

    /// Whether it says how much room there is.
    pub(super) fn usage(self) -> bool {
        self.0 & Self::USAGE != 0
    }

    /// Whether it says when a file was changed, to the second.
    pub(super) fn times(self) -> bool {
        self.0 & Self::NO_TIMES == 0
    }

    /// Whether that time can be set.
    pub(super) fn sets_times(self) -> bool {
        self.0 & Self::NO_SETTING == 0
    }

    /// The way itself, once it is known.
    pub(super) fn way(self) -> Option<FilesWay> {
        self.known().then_some({
            if self.0 & Self::COMMANDS != 0 {
                FilesWay::Commands
            } else if self.0 & Self::PROGRAM != 0 {
                FilesWay::SftpProgram
            } else {
                FilesWay::Sftp
            }
        })
    }
}

/// What a channel needs of the connection it is on, without keeping it
/// alive.
#[derive(Clone)]
pub(super) struct Tie {
    generation: u64,
    dead: Arc<AtomicU64>,
    left_behind: Arc<StdMutex<Vec<String>>>,
}

impl Tie {
    /// Marks the whole connection as finished.
    pub(super) fn retire(&self) {
        self.dead.fetch_max(self.generation, Ordering::SeqCst);
    }

    /// Notes a temporary file to be removed when there is a connection
    /// again.
    pub(super) fn leave_behind(&self, path: String) {
        self.left_behind
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path);
    }
}

/// The connection everything on one computer shares.
pub(super) struct Sessions {
    config: SshConfig,
    signing: Option<Arc<PrivateKey>>,
    accepted: Option<PublicKey>,
    state: Mutex<State>,
    dead: Arc<AtomicU64>,
    connects: AtomicU64,
    facts: AtomicU16,
    /// The way to the files that is known, from before or from the first
    /// connection.
    way: StdMutex<Option<FilesWay>>,
    /// Temporary files whose removal was not confirmed, as the computer
    /// names them: removed when there is a connection again.
    left_behind: Arc<StdMutex<Vec<String>>>,
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions")
            .field("host", &self.config.host)
            .finish_non_exhaustive()
    }
}

impl Sessions {
    pub(super) fn new(config: SshConfig) -> Result<Self> {
        let signing = match &config.credentials {
            SshCredentials::Key(text) => Some(keys::signing(text)?),
            SshCredentials::Password(_) => None,
        };
        let accepted = config.host_key.as_deref().map(keys::accepted).transpose()?;
        Ok(Self {
            way: StdMutex::new(config.files_way),
            config,
            signing,
            accepted,
            state: Mutex::new(State::default()),
            dead: Arc::default(),
            connects: AtomicU64::new(0),
            facts: AtomicU16::new(0),
            left_behind: Arc::default(),
        })
    }

    pub(super) fn config(&self) -> &SshConfig {
        &self.config
    }

    pub(super) fn connects(&self) -> u64 {
        self.connects.load(Ordering::Relaxed)
    }

    pub(super) fn facts(&self) -> Facts {
        Facts(self.facts.load(Ordering::Relaxed))
    }

    /// Forgets that the computer said no, because a person asks again.
    pub(super) async fn ask_again(&self) {
        let mut state = self.state.lock().await;
        state.refused = None;
        state.changed_key = None;
        state.cut_short = 0;
        if let Some(link) = &state.link
            && let Ok(mut files) = link.files.try_lock()
            && matches!(*files, Found::None(..))
        {
            *files = Found::NotTried;
        }
    }

    /// Marks a connection as finished: the next call makes a new one.
    pub(super) fn retire(&self, link: &Link) {
        self.dead.fetch_max(link.generation, Ordering::SeqCst);
    }

    fn tie(&self, link: &Link) -> Tie {
        Tie {
            generation: link.generation,
            dead: Arc::clone(&self.dead),
            left_behind: Arc::clone(&self.left_behind),
        }
    }

    /// Ends the connection, if there is one.
    pub(super) async fn close(&self) {
        let link = self.state.lock().await.link.take();
        if let Some(link) = link {
            self.retire(&link);
            let goodbye = link.handle.disconnect(Disconnect::ByApplication, "", "en");
            let _ = tokio::time::timeout(Duration::from_secs(2), goodbye).await;
        }
    }

    /// The connection, made now if there is none. Callers that arrive while
    /// it is being made wait for it, and share its failure.
    pub(super) async fn link(&self) -> Result<Arc<Link>> {
        let asked = Instant::now();
        let mut state = self.state.lock().await;
        if let Some(link) = &state.link {
            if link.generation > self.dead.load(Ordering::SeqCst) && !link.is_closed() {
                return Ok(Arc::clone(link));
            }
            state.link = None;
        }
        let Some(accepted) = &self.accepted else {
            return Err(host_key_unknown());
        };
        if let Some(refused) = &state.refused {
            return Err(refused.clone());
        }
        if state
            .changed_key
            .is_some_and(|when| when.elapsed() < CHANGED_KEY_PAUSE)
        {
            return Err(host_key_changed());
        }
        if let Some((when, failure)) = &state.failed
            && *when >= asked
        {
            return Err(failure.clone());
        }
        state.generation = state
            .generation
            .max(self.dead.load(Ordering::SeqCst))
            .saturating_add(1);
        match self.connect(&mut state, accepted).await {
            Ok(link) => {
                let link = Arc::new(link);
                state.link = Some(Arc::clone(&link));
                state.failed = None;
                state.changed_key = None;
                state.cut_short = 0;
                self.connects.fetch_add(1, Ordering::Relaxed);
                Ok(link)
            }
            Err(failure) => {
                if failure.reason() == Some(Reason::HostKeyChanged) {
                    state.changed_key = Some(Instant::now());
                } else if failure.kind() == ErrorKind::Auth {
                    state.refused = Some(failure.clone());
                }
                state.failed = Some((Instant::now(), failure.clone()));
                Err(failure)
            }
        }
    }

    /// Tries each address. Only one that does not answer leads to the next:
    /// another key, or a refusal, stops here.
    async fn connect(&self, state: &mut State, accepted: &PublicKey) -> Result<Link> {
        let config = &self.config;
        let mut order = vec![(false, config.host.as_str(), config.connect_timeout)];
        if let Some(away) = &config.away_host {
            order.push((true, away, config.connect_timeout_away));
            if state.prefer_away {
                order.reverse();
            }
        }
        let mut last = None;
        for (away, host, patience) in order {
            let cuts = state.cut_short;
            match self.connect_to(state, accepted, host, away, patience).await {
                Ok(link) => {
                    state.prefer_away = away;
                    return Ok(link);
                }
                // The line broke after the secret was sent: the other
                // address is the same computer, and that was the one try.
                Err(error) if state.cut_short > cuts => return Err(error),
                Err(error) if error.kind() == ErrorKind::Unreachable => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| Error::unreachable("no address to connect to")))
    }

    async fn connect_to(
        &self,
        state: &mut State,
        accepted: &PublicKey,
        host: &str,
        away: bool,
        patience: Duration,
    ) -> Result<Link> {
        let (socket, peer) = dial(host, self.config.port, patience).await?;
        let shared = Shared::default();
        let guard = Guard {
            accepted: Some(accepted.clone()),
            seen: Arc::clone(&shared),
        };
        let config = Arc::new(library_config(Some(accepted), self.config.keep_alive));
        let heard = Heard::new();
        let socket = Listened::new(socket, heard.clone());
        let met =
            tokio::time::timeout(patience, client::connect_stream(config, socket, guard)).await;
        let mut handle = match met {
            Ok(Ok(handle)) => handle,
            Ok(Err(error)) => {
                let shown = seen(&shared).host_key.take();
                return Err(match shown {
                    Some(key) if key.key_data() != accepted.key_data() => host_key_changed(),
                    _ => map(&error),
                });
            }
            Err(_) => return Err(Error::timeout(patience)),
        };
        // From here on the computer is the one the person accepted.
        let mut sent = false;
        let signed_in = tokio::time::timeout(patience, self.sign_in(&mut handle, &mut sent))
            .await
            .unwrap_or_else(|_| Err(Error::timeout(patience)));
        if let Err(error) = signed_in {
            let cut = sent && error.kind() == ErrorKind::Unreachable;
            let goodbye = seen(&shared).said_goodbye;
            let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
            if cut && goodbye {
                return Err(refused());
            }
            if cut {
                state.cut_short = state.cut_short.saturating_add(1);
                if state.cut_short >= CUT_SHORT_LIMIT {
                    return Err(refused());
                }
                // Not repeated by the layer above: each try is one more
                // wrong password, if that is what it was.
                return Err(error.with_retryable(false));
            }
            return Err(error);
        }
        Ok(Link {
            generation: state.generation,
            dead: Arc::clone(&self.dead),
            heard,
            handle,
            info: SshSessionInfo {
                host: host.to_owned(),
                away,
                peer,
            },
            files: Mutex::default(),
            keeper: OnceLock::new(),
            shell: Mutex::new(None),
        })
    }

    /// Signs in, in one try. `sent` becomes true just before the password
    /// or the key's signature leaves.
    async fn sign_in(&self, handle: &mut client::Handle<Guard>, sent: &mut bool) -> Result<()> {
        let user = self.config.user.as_str();
        // Asked with nothing in hand, the computer says what it takes.
        let methods = match handle
            .authenticate_none(user)
            .await
            .map_err(|error| map(&error))?
        {
            AuthResult::Success => return Ok(()),
            AuthResult::Failure {
                remaining_methods, ..
            } => remaining_methods,
        };
        if handle.is_closed() {
            return Err(Error::unreachable(
                "the computer closed the connection before the sign-in",
            ));
        }
        let takes = |methods: &MethodSet, method: MethodKind| methods.contains(&method);
        let answer = match (&self.config.credentials, &self.signing) {
            (SshCredentials::Key(_), Some(key)) => {
                if !takes(&methods, MethodKind::PublicKey) {
                    return Err(wrong_method());
                }
                let hash = if key.algorithm().is_rsa() {
                    handle
                        .best_supported_rsa_hash()
                        .await
                        .map_err(|error| map(&error))?
                        .flatten()
                } else {
                    None
                };
                let key = PrivateKeyWithHashAlg::new(Arc::clone(key), hash);
                *sent = true;
                handle
                    .authenticate_publickey(user, key)
                    .await
                    .map_err(|error| map(&error))?
            }
            (SshCredentials::Password(password), _) => {
                if takes(&methods, MethodKind::Password) {
                    *sent = true;
                    handle
                        .authenticate_password(user, password.as_str())
                        .await
                        .map_err(|error| map(&error))?
                } else if takes(&methods, MethodKind::KeyboardInteractive) {
                    return answer_question(handle, user, password, sent).await;
                } else {
                    return Err(wrong_method());
                }
            }
            (SshCredentials::Key(_), None) => return Err(Error::internal("no key to sign with")),
        };
        match answer {
            AuthResult::Success => Ok(()),
            AuthResult::Failure {
                partial_success: true,
                ..
            } => Err(asks_for_more()),
            // The library gives the same answer when the line breaks.
            AuthResult::Failure { .. } if handle.is_closed() => Err(Error::unreachable(
                "the connection broke during the sign-in",
            )),
            AuthResult::Failure { .. } => Err(refused()),
        }
    }

    /// The way to the files on the live connection (SPEC §8.12): the known
    /// one, and the first that works when none is known. It is looked for
    /// once for each connection, and then kept.
    pub(super) async fn files(&self) -> Result<Files> {
        let link = self.link().await?;
        let mut slot = link.files.lock().await;
        match &*slot {
            Found::Files(files) if files.is_alive() => return Ok(files.clone()),
            Found::None(when, why) if when.elapsed() < NO_FILES_PAUSE => return Err(why.clone()),
            Found::Files(_) | Found::None(..) | Found::NotTried => {}
        }
        let known = *self.way.lock().unwrap_or_else(PoisonError::into_inner);
        let opened = Files::open(&link, &self.config, &self.tie(&link), known).await;
        if let Err(error) = &opened
            && error.reason() == Some(Reason::Timeout)
        {
            self.retire(&link);
        }
        let none = match opened? {
            Opened::Files(files) => Ok(files),
            Opened::AnotherWay => Err(another_way()),
            Opened::Nothing => Err(no_files()),
        };
        let files = match none {
            Ok(files) => files,
            Err(why) => {
                *slot = Found::None(Instant::now(), why.clone());
                return Err(why);
            }
        };
        let way = files.facts().way();
        if let Some(way) = way.filter(|_| way != known) {
            // Kept before anything is done over it: the next connection, in
            // this process or another, has to know.
            if let Some(keep) = &self.config.keep {
                (keep.0)(way)?;
            }
            *self.way.lock().unwrap_or_else(PoisonError::into_inner) = Some(way);
        }
        self.facts.store(files.facts().0, Ordering::Relaxed);
        *slot = Found::Files(files.clone());
        drop(slot);
        let left: Vec<String> = std::mem::take(
            &mut *self
                .left_behind
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if !left.is_empty() {
            let files = files.clone();
            tokio::spawn(async move {
                for path in left {
                    files.remove_leftover(path).await;
                }
            });
        }
        Ok(files)
    }

    /// Whether the computer runs commands for this account. One that allows
    /// files only answers a command with its file server, or not at all.
    pub(super) async fn has_shell(&self) -> Result<bool> {
        const MARK: &str = "ferry-shell-here";
        let link = self.link().await?;
        let mut known = link.shell.lock().await;
        if let Some(known) = *known {
            return Ok(known);
        }
        let found = match self
            .run_on(&link, quote::run_in(None, &format!("echo {MARK}")))
            .await
        {
            Ok(Some(output)) => String::from_utf8_lossy(&output.stdout).contains(MARK),
            Ok(None) => false,
            Err(error) => return Err(error),
        };
        *known = Some(found);
        Ok(found)
    }

    /// As [`run`](Self::run), with the connection it ran on.
    pub(super) async fn run_here(&self, command: String) -> Result<(Option<Output>, Arc<Link>)> {
        let link = self.link().await?;
        let output = self.run_on(&link, command).await?;
        Ok((output, link))
    }

    /// Runs a command and returns what it printed. `None` when the computer
    /// does not run commands.
    pub(super) async fn run(&self, command: String) -> Result<Option<Output>> {
        let link = self.link().await?;
        self.run_on(&link, command).await
    }

    async fn run_on(&self, link: &Link, command: String) -> Result<Option<Output>> {
        let patience = self.config.response_timeout;
        let mut channel = link.channel(patience).await?;
        channel
            .exec(true, command)
            .await
            .map_err(|error| map(&error))?;
        if !answered(&mut channel, patience).await? {
            return Ok(None);
        }
        // Nothing to say to it: a file server that is started instead of
        // the command ends at once.
        let _ = channel.eof().await;
        let mut output = Output {
            stdout: Zeroizing::new(Vec::new()),
            exit_status: None,
        };
        let reading = async {
            let mut ended = false;
            while let Some(message) = channel.wait().await {
                match message {
                    ChannelMsg::Data { data } => {
                        let room = OUTPUT_LIMIT.saturating_sub(output.stdout.len());
                        output
                            .stdout
                            .extend_from_slice(&data[..data.len().min(room)]);
                    }
                    ChannelMsg::ExitStatus { exit_status } => {
                        output.exit_status = Some(exit_status);
                    }
                    ChannelMsg::ExitSignal { .. } => ended = true,
                    ChannelMsg::Close => {
                        ended = true;
                        break;
                    }
                    _ => {}
                }
            }
            ended || output.exit_status.is_some()
        };
        let finished = tokio::time::timeout(patience, reading).await;
        let _ = channel.close().await;
        match finished {
            Ok(true) => Ok(Some(output)),
            Ok(false) => Err(Error::unreachable(
                "the connection to the computer was lost",
            )),
            Err(_) => Err(Error::timeout(patience)),
        }
    }
}

/// Signs in to a computer that asks its questions in its own words
/// (keyboard-interactive): the password answers one hidden question, and a
/// computer that asks for anything else is not answered.
async fn answer_question(
    handle: &mut client::Handle<Guard>,
    user: &str,
    password: &str,
    sent: &mut bool,
) -> Result<()> {
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(|error| map(&error))?;
    let mut asked: Option<String> = None;
    // A computer may also send texts without a question, and ends at some
    // point; the limit is for one that does not.
    for _ in 0..8 {
        let prompts = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure {
                partial_success: true,
                ..
            } => return Err(asks_for_more()),
            KeyboardInteractiveAuthResponse::Failure { .. } if handle.is_closed() => {
                return Err(Error::unreachable(
                    "the connection broke during the sign-in",
                ));
            }
            KeyboardInteractiveAuthResponse::Failure { .. } => return Err(refused()),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => prompts,
        };
        let answers = match prompts.as_slice() {
            [] => Vec::new(),
            [one] if asked.as_ref() == Some(&one.prompt) => return Err(refused()),
            [one] if !one.echo && asked.is_none() => {
                asked = Some(one.prompt.clone());
                *sent = true;
                vec![password.to_owned()]
            }
            _ => return Err(asks_for_more()),
        };
        reply = handle
            .authenticate_keyboard_interactive_respond(answers)
            .await
            .map_err(|error| map(&error))?;
    }
    Err(asks_for_more())
}
