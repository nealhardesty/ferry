//! One live connection to a share, and how it is brought back.
//!
//! A store holds at most one TCP connection. Calls run side by side on it
//! (SMB 2 multiplexes requests), which suits a phone and a relayed link
//! better than several sockets would. When the connection dies, the call
//! that noticed fails as `Unreachable` and the *next* call dials again:
//! this backend never repeats a request by itself, because only the retry
//! layer above knows which requests are safe to repeat
//! (ARCHITECTURE §6.4).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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

/// A connection with its share open.
pub(super) struct Live {
    pub(super) generation: u64,
    /// Kept only so that the connection stays owned; every call goes
    /// through `conn` and `tree`. Behind a lock because the client type
    /// makes no promise about being shared.
    _client: std::sync::Mutex<SmbClient>,
    pub(super) conn: Connection,
    pub(super) tree: Arc<Tree>,
    pub(super) info: SmbSessionInfo,
    session_id: smb2::types::SessionId,
}

impl Live {
    pub(super) fn conn(&self) -> Connection {
        self.conn.clone()
    }
}

#[derive(Default)]
struct State {
    live: Option<Arc<Live>>,
    generation: u64,
    /// The session a new connection replaces, so that the server closes
    /// what the dead one still held open.
    previous: Option<smb2::types::SessionId>,
    /// Learned the hard way that this server cannot encrypt: do not pay
    /// for a refused connection on every reconnect.
    cannot_encrypt: bool,
    /// The address that answered last time is tried first.
    prefer_away: bool,
}

/// The connection a store shares between its clones.
pub(super) struct Sessions {
    config: SmbConfig,
    state: Mutex<State>,
    /// Every generation up to this one is dead.
    dead: AtomicU64,
    connects: AtomicU64,
}

impl Sessions {
    pub(super) fn new(config: SmbConfig) -> Self {
        Self {
            config,
            state: Mutex::new(State::default()),
            dead: AtomicU64::new(0),
            connects: AtomicU64::new(0),
        }
    }

    pub(super) fn config(&self) -> &SmbConfig {
        &self.config
    }

    /// How many times a connection has been made.
    pub(super) fn connects(&self) -> u64 {
        self.connects.load(Ordering::Relaxed)
    }

    /// Marks a connection as finished. The next call dials again.
    pub(super) fn retire(&self, generation: u64) {
        self.dead.fetch_max(generation, Ordering::SeqCst);
    }

    /// Drops the connection, if there is one.
    pub(super) async fn close(&self) {
        let mut state = self.state.lock().await;
        if let Some(live) = state.live.take() {
            self.retire(live.generation);
            let mut conn = live.conn();
            // Best effort, and never for long: the server forgets the
            // session by itself when the socket closes.
            let _ =
                tokio::time::timeout(Duration::from_secs(2), live.tree.disconnect(&mut conn)).await;
        }
    }

    /// The live connection, dialling if there is none or the last one
    /// died. Callers that arrive while a dial is in progress wait for it
    /// rather than starting their own.
    pub(super) async fn live(&self) -> Result<Arc<Live>> {
        let mut state = self.state.lock().await;
        if let Some(live) = &state.live {
            if live.generation > self.dead.load(Ordering::SeqCst) {
                return Ok(Arc::clone(live));
            }
            state.previous = Some(live.session_id);
            state.live = None;
        }
        state.generation = state
            .generation
            .max(self.dead.load(Ordering::SeqCst))
            .saturating_add(1);
        let live = Arc::new(self.dial(&mut state).await?);
        state.live = Some(Arc::clone(&live));
        self.connects.fetch_add(1, Ordering::Relaxed);
        Ok(live)
    }

    /// Tries each address in turn (SPEC §8.8: the home address first, then
    /// the away one). Only a network failure moves on to the next address:
    /// a refused password is the same password everywhere.
    async fn dial(&self, state: &mut State) -> Result<Live> {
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
                Ok(live) => {
                    state.prefer_away = away;
                    return Ok(live);
                }
                Err(error) if error.kind() == ErrorKind::Unreachable => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| Error::unreachable("no address to connect to")))
    }

    async fn dial_one(&self, state: &mut State, address: &SmbAddress, away: bool) -> Result<Live> {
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
        self.open_share(state, client, address, away).await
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

    async fn open_share(
        &self,
        state: &State,
        mut client: SmbClient,
        address: &SmbAddress,
        away: bool,
    ) -> Result<Live> {
        let tree = match client.connect_share(&self.config.share).await {
            Ok(tree) => tree,
            Err(refused) => {
                let guest = self.config.credentials.is_guest();
                let denied = error::judge(&refused).kind == ErrorKind::Permission;
                let mapped = error::map(refused);
                // A guest refused at the share's door needs an account,
                // which is a sign-in problem, not a file permission.
                return Err(if guest && denied {
                    Error::auth(format!(
                        "the share {:?} does not admit guests: {}",
                        self.config.share,
                        mapped.message()
                    ))
                } else {
                    mapped
                });
            }
        };
        let mut conn = client.connection_for(&tree).map_err(error::map)?;
        let session = client.session();
        let session_id = session.session_id;
        let signed = session.should_sign;
        let diagnostics = client.diagnostics();
        let encrypted = diagnostics.primary.encryption.active || tree.encrypt_data;
        let params = client.params();

        // The location's root must be a folder, and its volume serial is
        // half of every stable ID (SPEC §8.3).
        let root = self.config.root.as_str();
        let (info, identity) = tree
            .stat_with_identity(&mut conn, root)
            .await
            .map_err(|refused| error::map_at(refused, &self.config.root))?;
        if !info.is_directory {
            return Err(Error::conflict("the location's root is not a folder")
                .with_reason(crate::Reason::NotAFolder)
                .with_path(&self.config.root));
        }

        let info = SmbSessionInfo {
            address: address.clone(),
            away,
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
            volume_serial: identity.map_or(0, |identity| identity.volume_serial),
        };
        Ok(Live {
            generation: state.generation,
            _client: std::sync::Mutex::new(client),
            conn,
            tree: Arc::new(tree),
            info,
            session_id,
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
    /// The share's name, as it goes in [`SmbConfig::with_share`].
    pub name: String,
    /// The server's description of it. Often empty.
    pub comment: String,
}

/// Lists the disk shares of the server in `config`, signing in with its
/// credentials. The share and root in `config` are ignored. Administrative
/// shares (`C$`, `IPC$`) and printers are left out.
///
/// # Errors
///
/// `Auth`, `Unreachable` and the rest, as for a connection. A server that
/// does not let this account list shares is `Permission`.
pub async fn list_shares(config: &SmbConfig) -> Result<Vec<SmbShare>> {
    let sessions = Sessions::new(config.clone());
    let state = State::default();
    let mut last = None;
    for address in config.addresses() {
        // Listing shares travels the same pipe whether or not the link is
        // encrypted; the server decides.
        let mut client = match sessions.sign_in(&state, address, false).await {
            Ok(client) => client,
            Err(refused) if error::is_unreachable(&refused) => {
                last = Some(error::map(refused));
                continue;
            }
            Err(refused) => return Err(error::map(refused)),
        };
        let shares = client.list_shares().await.map_err(error::map)?;
        let mut shares: Vec<SmbShare> = shares
            .into_iter()
            .map(|share| SmbShare {
                name: share.name,
                comment: share.comment,
            })
            .collect();
        shares.sort_by(|a, b| a.name.cmp(&b.name));
        return Ok(shares);
    }
    Err(last.unwrap_or_else(|| Error::unreachable("no address to connect to")))
}
