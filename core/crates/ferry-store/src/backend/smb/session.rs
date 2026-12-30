//! One live connection to a server, the shares open on it, and how it is
//! brought back.
//!
//! A connection signs in once and opens each share it is asked for the
//! first time that share is used (a *tree connect*, in the protocol's
//! words), then keeps it: every store of one server, whichever share it
//! is on, shares the one TCP connection and the one session
//! (SPEC §8.11).
//!
//! A server holds at most one TCP connection. Calls run side by side on it
//! (SMB 2 multiplexes requests), which suits a phone and a relayed link
//! better than several sockets would. When the connection dies, the call
//! that noticed fails as `Unreachable` and the *next* call dials again:
//! this backend never repeats a request by itself, because only the retry
//! layer above knows which requests are safe to repeat
//! (ARCHITECTURE §6.4).

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

use smb2::client::Connection;
use smb2::{ClientConfig, SmbClient, Tree};
use tokio::sync::Mutex;

use super::config::{SmbAddress, SmbConfig, SmbEncryption};
use super::error;
use crate::error::{Error, ErrorKind, Result};

/// What was negotiated on the connection in use, for the Add Connection
/// screen and Diagnostics (SPEC §8.3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SmbSessionInfo {
    /// The address that answered: the home or the away one (SPEC §8.8).
    pub address: SmbAddress,
    /// Whether that was the away address.
    pub away: bool,
    /// The dialect, as `SMB 3.1.1`.
    pub dialect: String,
    /// Whether requests are signed. A guest session cannot be.
    pub signed: bool,
    /// Whether requests are encrypted.
    pub encrypted: bool,
    /// Whether the server gave a guest or anonymous session.
    pub guest: bool,
    /// The largest read the server takes in one request, in bytes.
    pub max_read: u32,
    /// The largest write the server takes in one request, in bytes.
    pub max_write: u32,
    /// The share's volume serial number, half of every stable ID
    /// (SPEC §8.3). Zero when the server will not say.
    pub volume_serial: u32,
}

/// A signed-in connection to a server, before any share is opened.
pub(super) struct Link {
    generation: u64,
    /// Opening a share and listing the shares need the client itself;
    /// everything else goes through a share's own `conn` and `tree`.
    client: Mutex<SmbClient>,
    session_id: smb2::types::SessionId,
    address: SmbAddress,
    away: bool,
}

/// One share open on a [`Link`].
pub(super) struct Live {
    pub(super) generation: u64,
    /// Keeps the connection owned for as long as anything uses the share.
    _link: Arc<Link>,
    pub(super) conn: Connection,
    pub(super) tree: Arc<Tree>,
    pub(super) info: SmbSessionInfo,
    /// The server said this share is gone (it was removed, or the server
    /// closed the tree). The next call opens it again; the connection and
    /// the other shares on it are left alone.
    gone: AtomicBool,
    /// Handles given up but not yet closed on the server.
    pub(super) closing: Arc<Closing>,
}

/// How long a call that changes something waits for any handle this store
/// has given up to be closed on the server.
const SETTLE_WAIT: Duration = Duration::from_secs(2);

/// How long it waits for one on the very path it is about to change. The
/// server would refuse the call as long as that handle is open, and
/// nobody but this store is in the way.
const OWN_WAIT: Duration = Duration::from_secs(30);

/// Handles on their way to being closed, by the path they are open on.
///
/// A read, a listing or a write that is dropped before its end still holds
/// a handle on the server, and closing one takes a round trip that `Drop`
/// cannot wait for. Until it is closed, the server treats the file as
/// open: a new write to it is a sharing violation, a delete is only
/// *pending*, so the folder around it is "not empty", and a rename of that
/// folder is refused. So the close is counted here, and a call that
/// changes something waits for it. Without this, "read the start of a
/// file, drop the stream, delete the folder" fails every so often with
/// `FolderNotEmpty`, and "cancel a copy, start it again" with `Conflict`.
#[derive(Default)]
pub(super) struct Closing {
    open: StdMutex<HashMap<String, usize>>,
    done: tokio::sync::Notify,
}

/// One handle that is counted, until this is dropped.
struct Counted {
    closing: Arc<Closing>,
    key: String,
}

impl Drop for Counted {
    fn drop(&mut self) {
        {
            let mut open = self.closing.lock();
            if let Some(count) = open.get_mut(&self.key) {
                *count -= 1;
                if *count == 0 {
                    open.remove(&self.key);
                }
            }
        }
        self.closing.done.notify_waiters();
    }
}

/// Work that goes on without its caller: whether it has ended, and its
/// count from the moment the caller left.
#[derive(Default)]
struct Alone {
    ended: bool,
    counted: Option<Counted>,
}

/// In the caller's hands while it waits for work of [`Closing::see_through`].
struct Waiting {
    closing: Arc<Closing>,
    key: String,
    work: Arc<StdMutex<Alone>>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        if !work.ended {
            work.counted = Some(self.closing.count(&self.key));
        }
    }
}

/// Servers may compare names without regard to case. Waiting for a name
/// that is another after all costs a moment and nothing else.
fn handle_key(wire: &str) -> String {
    wire.to_lowercase()
}

impl Closing {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, usize>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn count(self: &Arc<Self>, key: &str) -> Counted {
        *self.lock().entry(key.to_owned()).or_default() += 1;
        Counted {
            closing: Arc::clone(self),
            key: key.to_owned(),
        }
    }

    /// Runs `close`, which gives up a handle on `wire`, in the background,
    /// counted until it ends. Outside a runtime nothing can be run: the
    /// handle is then left to the client library's own `Drop`.
    pub(super) fn close_later<F>(self: &Arc<Self>, wire: &str, close: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let counted = self.count(&handle_key(wire));
        runtime.spawn(async move {
            // Never cut short: a close abandoned half-way is a handle the
            // server keeps until the connection ends, and a file that
            // cannot be deleted until then. The library bounds the wait.
            close.await;
            drop(counted);
        });
    }

    /// Runs `work`, which opens, uses or closes a handle on `wire`, to its
    /// end, also when the caller goes away meanwhile. From then on it
    /// counts as a handle being closed. What it opened comes back in a
    /// value whose `Drop` gives the handle up, so a caller that left is no
    /// special case.
    pub(super) async fn see_through<T, F>(
        self: &Arc<Self>,
        wire: &str,
        work: F,
    ) -> std::result::Result<T, smb2::Error>
    where
        T: Send + 'static,
        F: Future<Output = std::result::Result<T, smb2::Error>> + Send + 'static,
    {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return work.await;
        };
        let alone = Arc::new(StdMutex::new(Alone::default()));
        let _waiting = Waiting {
            closing: Arc::clone(self),
            key: handle_key(wire),
            work: Arc::clone(&alone),
        };
        let (tell, told) = tokio::sync::oneshot::channel();
        runtime.spawn(async move {
            // Nobody there to take it: dropped here, and its handle is
            // counted before this work stops being so.
            drop(tell.send(work.await));
            let counted = {
                let mut alone = alone.lock().unwrap_or_else(PoisonError::into_inner);
                alone.ended = true;
                alone.counted.take()
            };
            drop(counted);
        });
        told.await.unwrap_or(Err(smb2::Error::Cancelled))
    }

    /// Waits for the handles being closed: for all of them up to
    /// [`SETTLE_WAIT`], and for those on `wires`, or below them, up to
    /// [`OWN_WAIT`].
    pub(super) async fn settle(&self, wires: &[&str]) {
        let _ = tokio::time::timeout(SETTLE_WAIT, self.until(HashMap::is_empty)).await;
        let keys: Vec<String> = wires.iter().map(|wire| handle_key(wire)).collect();
        let ours = |open: &HashMap<String, usize>| {
            !open.keys().any(|open| {
                keys.iter().any(|key| {
                    open.strip_prefix(key.as_str())
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                })
            })
        };
        let _ = tokio::time::timeout(OWN_WAIT - SETTLE_WAIT, self.until(ours)).await;
    }

    async fn until(&self, enough: impl Fn(&HashMap<String, usize>) -> bool) {
        loop {
            let done = self.done.notified();
            tokio::pin!(done);
            // Registered before the count is read, so that a close ending
            // in between is not missed.
            done.as_mut().enable();
            if enough(&self.lock()) {
                return;
            }
            done.await;
        }
    }
}

impl Live {
    pub(super) fn conn(&self) -> Connection {
        self.conn.clone()
    }

    /// Marks this share as closed by the server.
    pub(super) fn retire(&self) {
        self.gone.store(true, Ordering::SeqCst);
    }
}

/// The name a share is kept under: servers compare share names without
/// regard to case, so `Media` and `media` are one tree connect.
pub(super) fn share_key(name: &str) -> String {
    name.to_lowercase()
}

#[derive(Default)]
struct State {
    link: Option<Arc<Link>>,
    /// The shares open on `link`, by [`share_key`].
    trees: HashMap<String, Arc<Live>>,
    generation: u64,
    /// The session a new connection replaces, so that the server closes
    /// what the dead one still held open.
    previous: Option<smb2::types::SessionId>,
    /// Learned the hard way that this server cannot encrypt: do not pay
    /// for a refused connection on every reconnect.
    cannot_encrypt: bool,
    /// The address that answered last time is tried first.
    prefer_away: bool,
    /// The last dial that failed, and when. A caller that was waiting for
    /// that very dial is given its answer instead of dialling again, so
    /// that four queued calls against a dead server wait for one timeout
    /// and not four.
    failed: Option<(Instant, Error)>,
}

/// The connection a store shares between its clones.
pub(super) struct Sessions {
    config: SmbConfig,
    state: Mutex<State>,
    /// Every generation up to this one is dead.
    dead: AtomicU64,
    connects: AtomicU64,
    tree_connects: AtomicU64,
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions")
            .field("addresses", &self.config.addresses())
            .finish_non_exhaustive()
    }
}

impl Sessions {
    pub(super) fn new(config: SmbConfig) -> Self {
        Self {
            config,
            state: Mutex::new(State::default()),
            dead: AtomicU64::new(0),
            connects: AtomicU64::new(0),
            tree_connects: AtomicU64::new(0),
        }
    }

    pub(super) fn config(&self) -> &SmbConfig {
        &self.config
    }

    /// How many times a connection has been made.
    pub(super) fn connects(&self) -> u64 {
        self.connects.load(Ordering::Relaxed)
    }

    /// How many times a share has been opened.
    pub(super) fn tree_connects(&self) -> u64 {
        self.tree_connects.load(Ordering::Relaxed)
    }

    /// Marks a connection as finished. The next call dials again.
    pub(super) fn retire(&self, generation: u64) {
        self.dead.fetch_max(generation, Ordering::SeqCst);
    }

    /// Drops the connection, if there is one.
    pub(super) async fn close(&self) {
        let mut state = self.state.lock().await;
        let trees = std::mem::take(&mut state.trees);
        if let Some(link) = state.link.take() {
            self.retire(link.generation);
            for live in trees.values() {
                let mut conn = live.conn();
                // Best effort, and never for long: the server forgets the
                // session by itself when the socket closes.
                let _ =
                    tokio::time::timeout(Duration::from_secs(2), live.tree.disconnect(&mut conn))
                        .await;
            }
        }
    }

    /// The signed-in connection, dialling if there is none or the last
    /// one died. Callers that arrive while a dial is in progress wait for
    /// it rather than starting their own.
    async fn link(&self, state: &mut State, asked: Instant) -> Result<Arc<Link>> {
        if let Some(link) = &state.link {
            if link.generation > self.dead.load(Ordering::SeqCst) {
                return Ok(Arc::clone(link));
            }
            state.previous = Some(link.session_id);
            state.link = None;
            state.trees.clear();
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
        match self.dial(state).await {
            Ok(link) => {
                let link = Arc::new(link);
                state.link = Some(Arc::clone(&link));
                state.failed = None;
                self.connects.fetch_add(1, Ordering::Relaxed);
                Ok(link)
            }
            Err(failure) => {
                state.failed = Some((Instant::now(), failure.clone()));
                Err(failure)
            }
        }
    }

    /// Signs in if need be, without opening any share: proof that the
    /// address and the sign-in are good.
    pub(super) async fn signed_in(&self) -> Result<()> {
        let asked = Instant::now();
        let mut state = self.state.lock().await;
        self.link(&mut state, asked).await.map(|_| ())
    }

    /// The share `share`, open on the live connection: opened now if this
    /// is its first use since the connection was made.
    pub(super) async fn live(&self, share: &str) -> Result<Arc<Live>> {
        let asked = Instant::now();
        let mut state = self.state.lock().await;
        let link = self.link(&mut state, asked).await?;
        let key = share_key(share);
        if let Some(live) = state.trees.get(&key) {
            if !live.gone.load(Ordering::SeqCst) {
                return Ok(Arc::clone(live));
            }
            state.trees.remove(&key);
        }
        let live = Arc::new(self.open_share(&link, share).await?);
        state.trees.insert(key, Arc::clone(&live));
        self.tree_connects.fetch_add(1, Ordering::Relaxed);
        Ok(live)
    }

    /// The disk shares the server lists, asked on the live connection.
    /// Shares whose names end in `$` (hidden ones such as `C$`) are
    /// included and marked; `IPC$`, printers and devices never are.
    pub(super) async fn shares(&self) -> Result<Vec<SmbShare>> {
        let asked = Instant::now();
        let link = {
            let mut state = self.state.lock().await;
            self.link(&mut state, asked).await?
        };
        let options = smb2::ShareListOptions::new().include_hidden(true);
        let listed = link.client.lock().await.list_shares_with(options).await;
        match listed {
            Ok(shares) => Ok(tidy(shares)),
            Err(refused) => {
                if error::ends_the_connection(&refused) {
                    self.retire(link.generation);
                }
                Err(error::map(refused))
            }
        }
    }

    /// Tries each address in turn (SPEC §8.8: the home address first, then
    /// the away one). Only a network failure moves on to the next address:
    /// a refused password is the same password everywhere.
    async fn dial(&self, state: &mut State) -> Result<Link> {
        let mut order: Vec<(bool, &SmbAddress)> = vec![(false, &self.config.home)];
        if let Some(away) = &self.config.away {
            order.push((true, away));
            if state.prefer_away {
                order.reverse();
            }
        }
        let mut last = None;
        for (away, address) in order {
            match self.dial_one(state, address, away).await {
                Ok(link) => {
                    state.prefer_away = away;
                    return Ok(link);
                }
                Err(error) if error.kind() == ErrorKind::Unreachable => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| Error::unreachable("no address to connect to")))
    }

    async fn dial_one(&self, state: &mut State, address: &SmbAddress, away: bool) -> Result<Link> {
        let want_encryption = match self.config.encryption {
            SmbEncryption::Required => true,
            SmbEncryption::WhenOffered => {
                !state.cannot_encrypt && !self.config.credentials.is_guest()
            }
            SmbEncryption::WhenDemanded => false,
        };
        let client = match self.sign_in(state, address, want_encryption).await {
            Ok(client) => client,
            Err(refused)
                if want_encryption
                    && error::is_no_encryption(&refused)
                    && self.config.encryption == SmbEncryption::WhenOffered =>
            {
                // SPEC §8.3: encryption is used when the server supports
                // it. This one does not; signing still protects the
                // session.
                state.cannot_encrypt = true;
                self.sign_in(state, address, false)
                    .await
                    .map_err(error::map)?
            }
            Err(refused) => return Err(error::map(refused)),
        };
        Ok(Link {
            generation: state.generation,
            session_id: client.session().session_id,
            client: Mutex::new(client),
            address: address.clone(),
            away,
        })
    }

    async fn sign_in(
        &self,
        state: &State,
        address: &SmbAddress,
        require_encryption: bool,
    ) -> std::result::Result<SmbClient, smb2::Error> {
        let (user, password, domain) = self.config.credentials.parts();
        SmbClient::connect(ClientConfig {
            addr: address.socket_text(),
            timeout: self.config.connect_timeout_for(address),
            username: user.to_owned(),
            password: password.to_owned(),
            domain: domain.to_owned(),
            // Reconnection is this module's job, so that a request is
            // never repeated behind the retry layer's back.
            auto_reconnect: false,
            compression: self.config.compression,
            // A home server has no DFS namespace, and following a referral
            // means signing in wherever a server says.
            dfs_enabled: false,
            response_timeout: Some(self.config.response_timeout_for(address)),
            previous_session_id: state.previous,
            require_encryption,
            ..ClientConfig::default()
        })
        .await
    }

    async fn open_share(&self, link: &Arc<Link>, share: &str) -> Result<Live> {
        let address = &link.address;
        let mut client = link.client.lock().await;
        let tree = match client.connect_share(share).await {
            Ok(tree) => tree,
            Err(refused) => {
                if error::ends_the_connection(&refused) {
                    self.retire(link.generation);
                }
                let guest = self.config.credentials.is_guest();
                let denied = error::judge(&refused).kind == ErrorKind::Permission;
                let mapped = error::map(refused);
                // A guest refused at the door of the one share a
                // connection names needs an account, which is a sign-in
                // problem and not a file permission. On a connection to
                // all of a server's shares the sign-in stands and only
                // this share refuses: `Permission`, which says nothing
                // about the connection (SPEC §8.10, §8.11).
                return Err(if guest && denied {
                    let words = format!(
                        "the share {share:?} does not admit guests: {}",
                        mapped.message()
                    );
                    if self.config.is_all_shares() {
                        Error::permission(words)
                    } else {
                        Error::auth(words)
                    }
                } else {
                    mapped
                });
            }
        };
        let mut conn = client.connection_for(&tree).map_err(error::map)?;
        // The client asks a quiet server "are you there?" and gives a
        // request up to six times its deadline while that is answered: a
        // NAS busy with a large write is slow, not gone. Its probe interval
        // is fixed at five seconds, and three unanswered probes are its
        // proof of silence, so a deadline shorter than fifteen seconds would
        // otherwise be stretched to fifteen. Keep the two in proportion.
        conn.set_keepalive(Some(
            (self.config.response_timeout_for(address) / 6).min(Duration::from_secs(5)),
        ));
        let signed = client.session().should_sign;
        let diagnostics = client.diagnostics();
        let encrypted = diagnostics.primary.encryption.active || tree.encrypt_data;
        let params = client.params();
        drop(client);

        // The share's volume serial is half of every stable ID
        // (SPEC §8.3). It is asked of the share's top folder, so that it
        // is the same whichever folder of the share a location is rooted
        // at. A share whose top this account may not look at has none.
        let volume_serial = match tree.stat_with_identity(&mut conn, "").await {
            Ok((_, identity)) => identity.map_or(0, |identity| identity.volume_serial),
            Err(refused) if error::ends_the_connection(&refused) => {
                self.retire(link.generation);
                return Err(error::map(refused));
            }
            Err(_) => 0,
        };

        let info = SmbSessionInfo {
            address: address.clone(),
            away: link.away,
            dialect: params
                .as_ref()
                .map(|p| dialect_name(&format!("{:?}", p.dialect)))
                .unwrap_or_default(),
            signed,
            encrypted,
            // A named account is never answered with a guest session: the
            // client refuses that as a failed sign-in.
            guest: self.config.credentials.is_guest(),
            max_read: params.as_ref().map_or(0, |p| p.max_read_size),
            max_write: params.as_ref().map_or(0, |p| p.max_write_size),
            volume_serial,
        };
        Ok(Live {
            generation: link.generation,
            _link: Arc::clone(link),
            conn,
            tree: Arc::new(tree),
            info,
            gone: AtomicBool::new(false),
            closing: Arc::new(Closing::default()),
        })
    }
}

/// `Smb3_1_1` as `SMB 3.1.1`.
pub(super) fn dialect_name(debug: &str) -> String {
    match debug.strip_prefix("Smb") {
        Some(version) => format!("SMB {}", version.replace('_', ".")),
        None => debug.to_owned(),
    }
}

/// One share a server offers (SPEC §8.3: "a server's shares are listed
/// after sign-in").
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SmbShare {
    /// The share's name: the first name of a path on an
    /// [`SmbServer`](super::SmbServer), and what goes in
    /// [`SmbConfig::with_share`].
    pub name: String,
    /// The server's description of it. Often empty.
    pub comment: String,
    /// Whether the server hides it: a name ending in `$`, such as `C$`.
    pub hidden: bool,
}

impl SmbShare {
    /// A share by its name, hidden when the name ends in `$`.
    #[must_use]
    pub fn new(name: impl Into<String>, comment: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            hidden: name.ends_with('$'),
            name,
            comment: comment.into(),
        }
    }
}

fn tidy(shares: Vec<smb2::ShareInfo>) -> Vec<SmbShare> {
    let mut shares: Vec<SmbShare> = shares
        .into_iter()
        .map(|share| SmbShare::new(share.name, share.comment))
        .collect();
    shares.sort_by(|a, b| a.name.cmp(&b.name));
    shares
}

/// Lists the disk shares of the server in `config`, signing in with its
/// credentials. The share and root in `config` are ignored. Hidden shares
/// (`C$`) are left out, and so are `IPC$` and printers. Nothing is opened:
/// a share listed here may still refuse this account
/// ([`SmbServer`](super::SmbServer) lists only the ones that do not).
///
/// # Errors
///
/// `Auth`, `Unreachable` and the rest, as for a connection. A server that
/// does not let this account list shares is `Permission`.
pub async fn list_shares(config: &SmbConfig) -> Result<Vec<SmbShare>> {
    let sessions = Sessions::new(config.clone());
    let shares = sessions.shares().await;
    sessions.close().await;
    Ok(shares?.into_iter().filter(|share| !share.hidden).collect())
}
