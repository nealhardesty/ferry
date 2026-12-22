//! The loopback player (SPEC §9.5): addresses on 127.0.0.1 that the system
//! media players can seek within, for files on any store.

use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ferry_store::{RelPath, Store, async_trait};
use http::header::HeaderValue;
use http::{Method, Response, StatusCode};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::address::{PLAY_PREFIX, decode_segment, encode_segment};
use crate::body::Body;
use crate::cache::{BlockCache, CacheStats, FileKey};
use crate::config::PlayerConfig;
use crate::error::ServeError;
use crate::file::{self, Served};
use crate::lease::Lease;
use crate::listener::{Limits, accept_loop, bind_loopback, stopped};
use crate::mime::{OCTET_STREAM, content_type_for};
use crate::observe::{RequestObserver, RequestRecord};
use crate::reader::FileSource;
use crate::respond::{plain, status_for};
use crate::site::{HostPolicy, RequestHead, Route, Site};
use crate::token::Token;
use crate::validator::FileFacts;

/// Names one registration, for [`LoopbackPlayer::revoke`] and
/// [`LoopbackPlayer::renew`]. It is not a secret and gives no access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegistrationId(u64);

impl RegistrationId {
    /// The number, for carrying across the boundary to the apps.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// The registration with this number.
    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

/// Choices for one registration. The default is right for almost every
/// file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegisterOptions {
    /// The name the address ends with. The players read a file's type
    /// from it. Default: the last part of the path.
    pub name: Option<String>,
    /// The `Content-Type` to send. Default: from the name.
    pub content_type: Option<String>,
    /// A number of the caller's choosing, usually the location's row, so
    /// that everything registered from one place can be revoked at once
    /// with [`LoopbackPlayer::revoke_group`]: when a vault locks, when a
    /// connection is removed.
    pub group: Option<u64>,
}

impl RegisterOptions {
    /// The defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts the registration in a group.
    #[must_use]
    pub fn group(mut self, group: u64) -> Self {
        self.group = Some(group);
        self
    }

    /// Ends the address with `name` instead of the file's own.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sends this `Content-Type` instead of one derived from the name.
    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }
}

/// A file made playable: the address to hand to the system player.
///
/// **The address is a secret.** Anything on the device that learns it can
/// read the file until the registration ends. Hand it to the player and
/// nowhere else; in particular never log it. `Debug` prints it redacted.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Registration {
    /// Names the registration to [`LoopbackPlayer::revoke`].
    pub id: RegistrationId,
    /// `http://127.0.0.1:<port>/_ferry/play/<token>/<name>`.
    pub url: String,
    /// The `Content-Type` the file will be served with.
    pub content_type: String,
    /// The file's size, where the store reports one. Without it the file
    /// plays but cannot be seeked.
    pub size: Option<u64>,
    /// The registration ends when it has gone unused and unrenewed for
    /// this long.
    pub idle_lifetime: Duration,
    /// The registration ends this long after it was made, whatever
    /// happens.
    pub max_lifetime: Duration,
}

impl fmt::Debug for Registration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registration")
            .field("id", &self.id)
            .field("url", &"http://127.0.0.1:…/_ferry/play/…")
            .field("content_type", &self.content_type)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// What [`LoopbackPlayer::status`] reports.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlayerStatus {
    /// The address being listened on, when the listener is up.
    pub listening: Option<SocketAddr>,
    /// Registrations alive now.
    pub registrations: usize,
    /// Connections open now.
    pub connections: usize,
    /// Requests answered since the player was made, refusals included.
    pub requests: u64,
    /// Body bytes sent since the player was made.
    pub bytes_sent: u64,
    /// The block cache.
    pub cache: CacheStats,
}

/// What [`LoopbackPlayer::recover`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Recovery {
    /// There is nothing registered, so nothing needs to be listening.
    Idle,
    /// The listener answers. Every address still works.
    Healthy,
    /// The listener had died and was reopened on the same port. Every
    /// address still works.
    Reopened,
    /// The listener had died and its port could not be had again. Every
    /// registration is gone; register again and give the players the new
    /// addresses.
    Lost,
}

/// One registered file.
struct Grant {
    id: u64,
    token: Token,
    store: Arc<dyn Store>,
    path: RelPath,
    name: String,
    content_type: HeaderValue,
    group: Option<u64>,
    deadline: Instant,
    idle_lifetime: Duration,
    lease: Arc<Lease>,
    /// The file as last seen, and its place in the cache.
    seen: tokio::sync::Mutex<Seen>,
    /// A copy of the cache key outside the async lock, for retiring.
    key: AtomicU64,
}

struct Seen {
    facts: FileFacts,
    key: FileKey,
    at: Instant,
}

impl Grant {
    fn expired(&self, now: Instant) -> bool {
        now >= self.deadline || self.lease.idle_for() >= self.idle_lifetime
    }
}

struct Running {
    address: SocketAddr,
    shutdown: watch::Sender<bool>,
    accepting: JoinHandle<()>,
}

#[derive(Default)]
struct State {
    grants: Vec<Arc<Grant>>,
    running: Option<Running>,
    /// When the last registration went away while the listener was up.
    empty_since: Option<Instant>,
}

struct Inner {
    config: PlayerConfig,
    cache: Arc<BlockCache>,
    state: Mutex<State>,
    next_id: AtomicU64,
    next_key: AtomicU64,
    connections: Arc<AtomicUsize>,
    requests: AtomicU64,
    bytes_sent: AtomicU64,
    observer: Option<Arc<dyn RequestObserver>>,
}

/// Stops the listener when the last handle on the player goes.
struct Owner {
    inner: Arc<Inner>,
}

impl Drop for Owner {
    fn drop(&mut self) {
        let mut state = self.inner.lock();
        self.inner.revoke_where(&mut state, |_| true);
        Inner::stop_listener(&mut state);
    }
}

/// The loopback player. See the [crate documentation](crate) for how the
/// apps use it and what it promises.
///
/// A handle; clones share one player. Nothing listens until the first
/// file is registered, and the listener closes again shortly after the
/// last registration ends. Dropping the last handle revokes everything
/// and closes the listener.
#[derive(Clone)]
pub struct LoopbackPlayer {
    owner: Arc<Owner>,
}

impl fmt::Debug for LoopbackPlayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status = self.status();
        f.debug_struct("LoopbackPlayer")
            .field("listening", &status.listening)
            .field("registrations", &status.registrations)
            .finish_non_exhaustive()
    }
}

impl Default for LoopbackPlayer {
    fn default() -> Self {
        Self::new(PlayerConfig::default())
    }
}

impl LoopbackPlayer {
    /// A player that is not yet listening.
    #[must_use]
    pub fn new(config: PlayerConfig) -> Self {
        Self::build(config, None)
    }

    /// A player that reports every request to `observer`, so the core can
    /// turn each into an event (ARCHITECTURE §5.2). Reported paths never
    /// hold a token or a file name.
    #[must_use]
    pub fn with_observer(config: PlayerConfig, observer: Arc<dyn RequestObserver>) -> Self {
        Self::build(config, Some(observer))
    }

    fn build(config: PlayerConfig, observer: Option<Arc<dyn RequestObserver>>) -> Self {
        let cache = Arc::new(BlockCache::new(config.block_size, config.cache_bytes));
        let inner = Arc::new(Inner {
            config,
            cache,
            state: Mutex::new(State::default()),
            next_id: AtomicU64::new(1),
            next_key: AtomicU64::new(1),
            connections: Arc::new(AtomicUsize::new(0)),
            requests: AtomicU64::new(0),
            bytes_sent: AtomicU64::new(0),
            observer,
        });
        Self {
            owner: Arc::new(Owner { inner }),
        }
    }

    fn inner(&self) -> &Arc<Inner> {
        &self.owner.inner
    }

    /// Makes one file playable and returns its address.
    ///
    /// Asks the store about the file first, so a path that is missing or
    /// is not a file fails here, with a typed error the app can show,
    /// instead of in the player with none. Starts the listener if it is
    /// not running. Must be called inside the core's Tokio runtime
    /// (UniFFI polls an exported `async fn` on the caller's thread, so
    /// `ferry-ffi` hands this call to the runtime, as it does every other).
    ///
    /// The address reaches exactly this file. It stops working when the
    /// registration is [revoked](Self::revoke), when it has gone unused
    /// and unrenewed for [`PlayerConfig::idle_lifetime`], or
    /// [`PlayerConfig::max_lifetime`] after this call, whichever is first.
    ///
    /// # Errors
    ///
    /// [`ServeError::Store`] when the store cannot be asked or has no such
    /// path; [`ServeError::NotAFile`] for a folder or a link;
    /// [`ServeError::Bind`] when the loopback address cannot be listened
    /// on; [`ServeError::NoRuntime`] outside the runtime.
    pub async fn register(
        &self,
        store: Arc<dyn Store>,
        path: &RelPath,
    ) -> Result<Registration, ServeError> {
        self.register_with(store, path, RegisterOptions::default())
            .await
    }

    /// As [`register`](Self::register), with choices.
    ///
    /// # Errors
    ///
    /// As [`register`](Self::register).
    pub async fn register_with(
        &self,
        store: Arc<dyn Store>,
        path: &RelPath,
        options: RegisterOptions,
    ) -> Result<Registration, ServeError> {
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(ServeError::NoRuntime);
        }
        if path.is_root() {
            return Err(ServeError::NotAFile);
        }
        let entry = store.stat(path).await?;
        if !entry.is_file() {
            return Err(ServeError::NotAFile);
        }
        let facts = FileFacts::of(&entry);
        let wanted = options.name.unwrap_or_else(|| path.name().to_owned());
        let content_type = options
            .content_type
            .as_deref()
            .and_then(|given| HeaderValue::from_str(given).ok())
            .unwrap_or_else(|| HeaderValue::from_static(content_type_for(&wanted)));
        // The address must end in one plain segment. A name that cannot be
        // one (a control character, a backslash) is not worth an address
        // that may not survive a player's own parsing.
        let name = if decode_segment(&encode_segment(&wanted)).is_some() {
            wanted
        } else {
            "file".to_owned()
        };
        let token = Token::generate()?;
        let token_text = token.to_text();

        let inner = self.inner();
        let id = inner.next_id.fetch_add(1, Ordering::Relaxed);
        let key = inner.next_key.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let grant = Arc::new(Grant {
            id,
            token,
            store,
            path: path.clone(),
            name,
            content_type,
            group: options.group,
            deadline: now + inner.config.max_lifetime,
            idle_lifetime: inner.config.idle_lifetime,
            lease: Arc::new(Lease::new()),
            seen: tokio::sync::Mutex::new(Seen {
                facts: facts.clone(),
                key,
                at: now,
            }),
            key: AtomicU64::new(key),
        });
        grant.lease.touch();

        let mut state = inner.lock();
        inner.sweep(&mut state, now);
        let address = Inner::ensure_listening(inner, &mut state, 0)?;
        while state.grants.len() >= inner.config.max_registrations.max(1) {
            // Make room by dropping whichever has gone unused longest.
            let Some(oldest) = state
                .grants
                .iter()
                .max_by_key(|grant| grant.lease.idle_for())
                .map(|grant| grant.id)
            else {
                break;
            };
            inner.revoke_where(&mut state, |grant| grant.id == oldest);
        }
        inner.cache.admit(key);
        let url = format!(
            "http://{address}{PLAY_PREFIX}{token_text}/{}",
            encode_segment(&grant.name)
        );
        let registration = Registration {
            id: RegistrationId(id),
            url,
            content_type: grant
                .content_type
                .to_str()
                .unwrap_or(OCTET_STREAM)
                .to_owned(),
            size: facts.size,
            idle_lifetime: inner.config.idle_lifetime,
            max_lifetime: inner.config.max_lifetime,
        };
        state.grants.push(grant);
        state.empty_since = None;
        Ok(registration)
    }

    /// Ends a registration now. Its address stops working, responses being
    /// sent for it are cut off at their next chunk, and what the cache
    /// held of the file is dropped. Returns whether there was one.
    ///
    /// Call it when the player screen closes.
    pub fn revoke(&self, id: RegistrationId) -> bool {
        let inner = self.inner();
        let mut state = inner.lock();
        inner.revoke_where(&mut state, |grant| grant.id == id.0) > 0
    }

    /// Ends every registration made with this
    /// [group](RegisterOptions::group). Returns how many there were.
    ///
    /// Call it when a vault locks and when a location goes away.
    pub fn revoke_group(&self, group: u64) -> usize {
        let inner = self.inner();
        let mut state = inner.lock();
        inner.revoke_where(&mut state, |grant| grant.group == Some(group))
    }

    /// Ends every registration. Returns how many there were.
    ///
    /// Call it when the app lock engages (SPEC §14.3).
    pub fn revoke_all(&self) -> usize {
        let inner = self.inner();
        let mut state = inner.lock();
        inner.revoke_where(&mut state, |_| true)
    }

    /// Marks a registration as still wanted, as a request for its file
    /// would. A paused player makes no requests; the app renews for it
    /// while the player is on screen.
    ///
    /// # Errors
    ///
    /// [`ServeError::UnknownRegistration`] when it has already ended. The
    /// file must then be registered again.
    pub fn renew(&self, id: RegistrationId) -> Result<(), ServeError> {
        let inner = self.inner();
        let mut state = inner.lock();
        inner.sweep(&mut state, Instant::now());
        let grant = state
            .grants
            .iter()
            .find(|grant| grant.id == id.0)
            .ok_or(ServeError::UnknownRegistration)?;
        grant.lease.touch();
        Ok(())
    }

    /// What the player is doing.
    #[must_use]
    pub fn status(&self) -> PlayerStatus {
        let inner = self.inner();
        let mut state = inner.lock();
        inner.sweep(&mut state, Instant::now());
        PlayerStatus {
            listening: state
                .running
                .as_ref()
                .filter(|running| !running.accepting.is_finished())
                .map(|running| running.address),
            registrations: state.grants.len(),
            connections: inner.connections.load(Ordering::SeqCst),
            requests: inner.requests.load(Ordering::Relaxed),
            bytes_sent: inner.bytes_sent.load(Ordering::Relaxed),
            cache: inner.cache.stats(),
        }
    }

    /// Revokes everything and closes the listener, returning once the
    /// socket is closed. The player can be used again afterwards.
    ///
    /// Call it when the app leaves the screen on iOS (SPEC §12.7) and when
    /// the core shuts down.
    pub async fn stop(&self) {
        let inner = self.inner();
        let stopped = {
            let mut state = inner.lock();
            inner.revoke_where(&mut state, |_| true);
            Inner::stop_listener(&mut state)
        };
        if let Some(accepting) = stopped {
            let _ = accepting.await;
        }
    }

    /// Checks that the listener still answers, and reopens it if not.
    ///
    /// iOS suspends an app's listening sockets when the app leaves the
    /// screen (SPEC §12.7), and a socket that has been through that does
    /// not always work afterwards. Call this when the app returns to the
    /// screen with a player still open. Unless it returns
    /// [`Recovery::Lost`], every address handed out still works.
    ///
    /// # Errors
    ///
    /// [`ServeError::Bind`] when no loopback port can be listened on at
    /// all; [`ServeError::NoRuntime`] outside the runtime.
    pub async fn recover(&self) -> Result<Recovery, ServeError> {
        if tokio::runtime::Handle::try_current().is_err() {
            return Err(ServeError::NoRuntime);
        }
        let inner = self.inner();
        let address = {
            let mut state = inner.lock();
            inner.sweep(&mut state, Instant::now());
            if state.grants.is_empty() {
                return Ok(Recovery::Idle);
            }
            state
                .running
                .as_ref()
                .filter(|running| !running.accepting.is_finished())
                .map(|running| running.address)
        };
        if let Some(address) = address {
            let probe = tokio::net::TcpStream::connect(address);
            if matches!(
                tokio::time::timeout(Duration::from_secs(1), probe).await,
                Ok(Ok(_))
            ) {
                return Ok(Recovery::Healthy);
            }
        }

        let (previous, stopped) = {
            let mut state = inner.lock();
            let previous = state.running.as_ref().map(|running| running.address.port());
            (previous, Inner::stop_listener(&mut state))
        };
        if let Some(accepting) = stopped {
            // The old socket must be closed before its port can be had.
            let _ = accepting.await;
        }
        let mut state = inner.lock();
        if state.running.is_some() {
            // A file was registered meanwhile and a new listener is up, on
            // a port of its own. The older addresses are dead; they are
            // left to expire.
            return Ok(Recovery::Lost);
        }
        if let Some(port) = previous
            && Inner::ensure_listening(inner, &mut state, port).is_ok()
        {
            return Ok(Recovery::Reopened);
        }
        inner.revoke_where(&mut state, |_| true);
        Ok(Recovery::Lost)
    }
}

#[cfg(test)]
impl LoopbackPlayer {
    /// The site a listener on `port` would serve, for tests that make
    /// requests without a socket.
    pub(crate) fn site_for_test(&self, port: u16) -> Site {
        Inner::site(self.inner(), port)
    }

    /// Kills the accept loop without telling anyone, as a socket that did
    /// not survive suspension would.
    pub(crate) async fn kill_listener_for_test(&self) {
        let handle = {
            let state = self.inner().lock();
            state
                .running
                .as_ref()
                .map(|running| running.accepting.abort_handle())
        };
        if let Some(handle) = handle {
            handle.abort();
            while !handle.is_finished() {
                tokio::task::yield_now().await;
            }
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the listener if it is not up. Port 0 means any.
    fn ensure_listening(
        inner: &Arc<Self>,
        state: &mut State,
        port: u16,
    ) -> Result<SocketAddr, ServeError> {
        if let Some(running) = &state.running {
            if !running.accepting.is_finished() {
                return Ok(running.address);
            }
            // The accept loop gave up. The addresses it served are dead.
            Self::stop_listener(state);
            inner.revoke_where(state, |_| true);
        }
        let (listener, address) = bind_loopback(port).map_err(ServeError::Bind)?;
        let site = Self::site(inner, address.port());
        let (shutdown, stopping) = watch::channel(false);
        let limits = Limits {
            max_connections: inner.config.max_connections,
            header_read_timeout: inner.config.header_read_timeout,
            shutdown_grace: inner.config.shutdown_grace,
        };
        let accepting = tokio::spawn(accept_loop(
            listener,
            Arc::new(site),
            limits,
            Arc::clone(&inner.connections),
            stopping.clone(),
        ));
        tokio::spawn(Self::keep_house(Arc::clone(inner), stopping));
        state.running = Some(Running {
            address,
            shutdown,
            accepting,
        });
        state.empty_since = None;
        Ok(address)
    }

    /// The addresses a listener on `port` answers: the play route, behind
    /// the checks of [`Site`], counted.
    pub(crate) fn site(inner: &Arc<Self>, port: u16) -> Site {
        let play: Arc<dyn Route> = Arc::new(PlayRoute {
            inner: Arc::clone(inner),
        });
        let counter: Arc<dyn RequestObserver> = Arc::new(Counter {
            inner: Arc::clone(inner),
        });
        Site::read_only(HostPolicy::Loopback { port })
            .mount(PLAY_PREFIX, play)
            .observed(counter)
    }

    /// Tells the listener and its connections to stop. Returns the accept
    /// task, which ends once the socket is closed.
    fn stop_listener(state: &mut State) -> Option<JoinHandle<()>> {
        let running = state.running.take()?;
        state.empty_since = None;
        let _ = running.shutdown.send(true);
        Some(running.accepting)
    }

    /// Ends every registration `which` picks: its address, its responses
    /// in progress and its cached blocks.
    fn revoke_where(&self, state: &mut State, which: impl Fn(&Grant) -> bool) -> usize {
        let before = state.grants.len();
        state.grants.retain(|grant| {
            if which(grant) {
                grant.lease.revoke();
                self.cache.retire(grant.key.load(Ordering::SeqCst));
                false
            } else {
                true
            }
        });
        let ended = before - state.grants.len();
        if state.grants.is_empty() && state.running.is_some() && state.empty_since.is_none() {
            state.empty_since = Some(Instant::now());
        }
        ended
    }

    /// Ends the registrations whose time is up.
    fn sweep(&self, state: &mut State, now: Instant) {
        self.revoke_where(state, |grant| grant.expired(now));
    }

    /// Runs beside the listener: ends registrations as they expire, and
    /// closes the listener when there has been none for a while.
    async fn keep_house(inner: Arc<Self>, mut stopping: watch::Receiver<bool>) {
        let config = &inner.config;
        let tick = (config.stop_after_idle / 2)
            .min(config.idle_lifetime / 2)
            .clamp(Duration::from_millis(5), Duration::from_secs(1));
        loop {
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = stopped(&mut stopping) => return,
            }
            let mut state = inner.lock();
            let now = Instant::now();
            inner.sweep(&mut state, now);
            let idle_long_enough = state
                .empty_since
                .is_some_and(|since| now.duration_since(since) >= config.stop_after_idle);
            if state.grants.is_empty() && idle_long_enough {
                Self::stop_listener(&mut state);
                return;
            }
        }
    }

    /// Finds the registration a token belongs to.
    ///
    /// Every live registration is compared, each in constant time, and
    /// the scan does not stop at a match: how long this takes says nothing
    /// about the token asked for.
    fn find(&self, token: &Token) -> Option<Arc<Grant>> {
        let mut state = self.lock();
        self.sweep(&mut state, Instant::now());
        let mut found = None;
        for grant in &state.grants {
            if bool::from(grant.token.matches(token)) {
                found = Some(Arc::clone(grant));
            }
        }
        found
    }

    /// The file as it is now, asking the store again when the last look
    /// is old. A file that has changed gets a new place in the cache, so
    /// no block of the old content is ever served as part of the new.
    async fn look(&self, grant: &Grant) -> ferry_store::Result<(FileFacts, FileKey)> {
        let mut seen = grant.seen.lock().await;
        if seen.at.elapsed() >= self.config.stat_ttl {
            let entry = grant.store.stat(&grant.path).await?;
            if !entry.is_file() {
                return Err(ferry_store::Error::not_found_at(&grant.path));
            }
            let facts = FileFacts::of(&entry);
            if facts != seen.facts {
                let key = self.next_key.fetch_add(1, Ordering::Relaxed);
                self.cache.retire(seen.key);
                self.cache.admit(key);
                grant.key.store(key, Ordering::SeqCst);
                if grant.lease.is_revoked() {
                    // Revoked while the store was being asked: the revoker
                    // retired the old key and never saw this one.
                    self.cache.retire(key);
                }
                seen.facts = facts;
                seen.key = key;
            }
            seen.at = Instant::now();
        }
        Ok((seen.facts.clone(), seen.key))
    }
}

/// `/_ferry/play/<token>/<name>`.
struct PlayRoute {
    inner: Arc<Inner>,
}

#[async_trait]
impl Route for PlayRoute {
    async fn respond(&self, head: &RequestHead, rest: &str) -> Response<Body> {
        let not_found = || plain(StatusCode::NOT_FOUND);
        // Exactly two segments. A third could only be an attempt to reach
        // something else, and there is nothing else: the token names one
        // file and the name is checked, not used.
        let Some((token, name)) = rest.split_once('/') else {
            return not_found();
        };
        let (Some(token), Some(name)) = (Token::parse(token), decode_segment(name)) else {
            return not_found();
        };
        let Some(grant) = self.inner.find(&token) else {
            return not_found();
        };
        if name != grant.name {
            return not_found();
        }
        if head.method != Method::GET && head.method != Method::HEAD {
            return not_found();
        }
        grant.lease.touch();
        let (facts, key) = match self.inner.look(&grant).await {
            Ok(seen) => seen,
            Err(error) => return plain(status_for(&error)),
        };
        let config = &self.inner.config;
        let source = FileSource {
            store: Arc::clone(&grant.store),
            path: grant.path.clone(),
            cache: Arc::clone(&self.inner.cache),
            key,
            lease: Some(Arc::clone(&grant.lease)),
            resume_attempts: config.resume_attempts,
            resume_backoff: config.resume_backoff,
        };
        let served = Served {
            source,
            facts: &facts,
            content_type: &grant.content_type,
        };
        file::respond(&head.method, &head.headers, served).await
    }
}

/// Keeps the player's own totals and passes each record on.
struct Counter {
    inner: Arc<Inner>,
}

impl RequestObserver for Counter {
    fn served(&self, record: &RequestRecord) {
        self.inner.requests.fetch_add(1, Ordering::Relaxed);
        self.inner
            .bytes_sent
            .fetch_add(record.bytes, Ordering::Relaxed);
        if let Some(observer) = &self.inner.observer {
            observer.served(record);
        }
    }
}
