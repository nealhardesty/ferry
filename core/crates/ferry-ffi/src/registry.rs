//! Live stores, by location (ARCHITECTURE §6).
//!
//! A location in the database is a description: a kind, a root, perhaps a
//! connection. A *store* is that description made live: connection
//! settings from the database, the secret from the app's secret store, the
//! backend, and the four layers every backend is wrapped in
//! (ARCHITECTURE §6.4). The registry builds each store once and hands out
//! the same one from then on, so a server sees one connection however many
//! screens and syncs are looking at it.
//!
//! A vault is a store over another store (SPEC §10). The registry holds one
//! [`VaultStore`] per vault for as long as the core runs: locking drops its
//! keys and leaves the handle, so whoever holds it (a sync, an open folder)
//! carries on when it is unlocked again (SPEC §10.5).
//!
//! **Secrets pass through here and stop here.** They are read from the
//! secret store at the moment a backend is built, handed to it, and wiped.
//! Nothing in this module writes one to the database or to an error.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ferry_db::{ConnectionId, Location, LocationId, LocationKind, VaultId};
use ferry_store::backend::device::DeviceStore;
use ferry_store::layer::{self, LayerConfig};
use ferry_store::{Abilities, RelPath, Store};
use ferry_vault::{Undecryptable, VaultOptions, VaultStore};
use zeroize::Zeroizing;

use crate::abilities;
use crate::backends;
use crate::connections::ConnectionSettings;
use crate::core::Shared;
use crate::error::{ErrorKind, FerryError};
use crate::events::Event;

/// The name a connection's password or secret key is kept under.
pub(crate) fn connection_secret(id: i64) -> String {
    format!("connection.{id}.secret")
}

/// The name a vault's password is kept under, when it is kept (SPEC §10.5).
pub(crate) fn vault_secret(id: i64) -> String {
    format!("vault.{id}.password")
}

/// The name an account's token is kept under.
pub(crate) fn account_secret(id: i64) -> String {
    format!("account.{id}.token")
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// See the [module documentation](self).
#[derive(Default)]
pub(crate) struct Registry {
    /// Every location that is not the inside of a vault, once opened.
    stores: Mutex<HashMap<i64, Arc<dyn Store>>>,
    /// The layer settings of each connection. Locations on one connection
    /// share them, and so share its limit on parallel requests.
    layers: Mutex<HashMap<i64, LayerConfig>>,
    /// Every vault that has been unlocked since the core started, locked
    /// or not.
    vaults: Mutex<HashMap<i64, VaultStore>>,
    /// Stores put in place of a location's own: the simulated store in
    /// tests, and a store the app provides (ARCHITECTURE §7.2).
    attached: Mutex<HashMap<i64, Arc<dyn Store>>>,
    /// Backends put in place of the one a remote location's connection
    /// would open, by location. Unlike an attached store, a stand-in is
    /// wrapped as the real backend would be: the four layers, and the
    /// watch that keeps the connection's state (`reach.rs`).
    stand_ins: Mutex<HashMap<i64, Arc<dyn Store>>>,
    /// How often something that stores are built from changed. What was
    /// begun before the last time is for the old place or the old sign-in,
    /// and is not kept when it is ready.
    changes: AtomicU64,
    /// What is known about reaching each connection (`reach.rs`).
    pub(crate) reach: crate::reach::Reach,
    /// The server of each SMB connection to all of a server's shares
    /// (SPEC §8.11). Every location on such a connection is opened from
    /// it, so they share one connection to the server however many
    /// shares they are in.
    #[cfg(feature = "smb")]
    smb_servers: Mutex<HashMap<i64, ferry_store::backend::smb::SmbServer>>,
    /// The computer of each SSH connection (SPEC §8.12): its locations and
    /// its terminals share one connection and one sign-in.
    #[cfg(feature = "ssh")]
    ssh_servers: Mutex<HashMap<i64, ferry_store::backend::ssh::SshServer>>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Registry")
            .field("stores", &locked(&self.stores).len())
            .field("vaults", &locked(&self.vaults).len())
            .finish_non_exhaustive()
    }
}

impl Registry {
    /// Puts `store` in place of whatever location `id` would open. Used by
    /// tests today; an app-provided store joins the same way.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn attach(&self, id: i64, store: Arc<dyn Store>) {
        locked(&self.attached).insert(id, store);
        locked(&self.stores).remove(&id);
    }

    /// Puts `backend` in place of the backend a remote location would
    /// open, under the layers and the watch of its connection. For tests:
    /// a simulated server behind a real connection.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn stand_in(&self, id: i64, backend: Arc<dyn Store>) {
        locked(&self.stand_ins).insert(id, backend);
        locked(&self.stores).remove(&id);
    }

    /// Forgets the live store of one location, so the next use builds it
    /// again from the database.
    pub(crate) fn forget_location(&self, id: i64) {
        locked(&self.stores).remove(&id);
        locked(&self.attached).remove(&id);
        locked(&self.stand_ins).remove(&id);
    }

    /// Drops the store built for a location, so the next use builds it
    /// again from the database. A store that was attached stays.
    pub(crate) fn rebuild_location(&self, id: i64) {
        locked(&self.stores).remove(&id);
    }

    /// Drops every store that was built, so each is built again at its
    /// next use: what a location opens as has changed for all of them.
    /// Vaults stay unlocked, and attached stores stay.
    pub(crate) fn rebuild_all(&self) {
        locked(&self.stores).clear();
    }

    /// How often something that stores are built from changed: read it
    /// before reading the database, and give it back when keeping what was
    /// built.
    pub(crate) fn changes(&self) -> u64 {
        self.changes.load(Ordering::Acquire)
    }

    /// Says that something stores are built from changed. Before they are
    /// dropped: one that is being built is then either dropped or not kept.
    pub(crate) fn built_from_something_else(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    /// Forgets everything built from one connection.
    pub(crate) fn forget_connection(&self, id: i64, locations: &[i64]) {
        self.built_from_something_else();
        locked(&self.layers).remove(&id);
        #[cfg(feature = "smb")]
        locked(&self.smb_servers).remove(&id);
        #[cfg(feature = "ssh")]
        locked(&self.ssh_servers).remove(&id);
        self.reach.forget(id);
        let mut stores = locked(&self.stores);
        for location in locations {
            stores.remove(location);
        }
    }

    /// Drops every live store. Vault handles go too, so lock them first.
    pub(crate) fn clear(&self) {
        locked(&self.stores).clear();
        locked(&self.layers).clear();
        locked(&self.vaults).clear();
        locked(&self.attached).clear();
        locked(&self.stand_ins).clear();
        #[cfg(feature = "smb")]
        locked(&self.smb_servers).clear();
        #[cfg(feature = "ssh")]
        locked(&self.ssh_servers).clear();
        self.reach.clear();
    }

    /// The handle of a vault, if it has been unlocked since the core
    /// started.
    pub(crate) fn vault(&self, id: i64) -> Option<VaultStore> {
        locked(&self.vaults).get(&id).cloned()
    }

    /// Keeps a vault's handle, unlocked from a store that was asked for at
    /// `as_of`. `false`, and nothing is kept, when what stores are built
    /// from changed since.
    pub(crate) fn keep_vault(&self, id: i64, vault: VaultStore, as_of: u64) -> bool {
        let mut vaults = locked(&self.vaults);
        let current = self.changes() == as_of;
        if current {
            vaults.insert(id, vault);
        }
        current
    }

    /// Locks and forgets one vault's handle.
    pub(crate) fn drop_vault(&self, id: i64) {
        if let Some(vault) = locked(&self.vaults).remove(&id) {
            vault.lock();
        }
    }

    /// Every vault handle, with its ID.
    pub(crate) fn vault_handles(&self) -> Vec<(i64, VaultStore)> {
        locked(&self.vaults)
            .iter()
            .map(|(id, vault)| (*id, vault.clone()))
            .collect()
    }

    /// Locks every unlocked vault and returns which they were, in order.
    pub(crate) fn lock_all(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = locked(&self.vaults)
            .iter()
            .filter(|(_, vault)| !vault.is_locked())
            .map(|(id, vault)| {
                vault.lock();
                *id
            })
            .collect();
        ids.sort_unstable();
        ids
    }

    fn layers_for(&self, connection: &ferry_db::Connection) -> LayerConfig {
        locked(&self.layers)
            .entry(connection.id.0)
            .or_insert_with(|| backends::layer_config(connection))
            .clone()
    }
}

type Opening<'a> = Pin<Box<dyn Future<Output = Result<Arc<dyn Store>, FerryError>> + Send + 'a>>;

impl Shared {
    /// The live store of a location: built on first use, shared afterwards.
    ///
    /// For the inside of a vault this is the vault's own handle, which
    /// answers only while the vault is unlocked.
    ///
    /// # Errors
    ///
    /// `NotFound` for a location that does not exist; `Locked`, code
    /// `vault.locked`, for the inside of a locked vault; `Auth`, code
    /// `connection.secret.missing`, when the secret store no longer has the
    /// connection's password; `Unsupported`, code
    /// `store.backend.not-built`, for a backend this build lacks. Reaching
    /// the server is not tried here: a backend connects on first use.
    pub(crate) fn store(&self, location_id: i64) -> Opening<'_> {
        Box::pin(async move {
            self.ensure_running()?;
            if let Some(attached) = locked(&self.registry.attached).get(&location_id) {
                return Ok(Arc::clone(attached));
            }
            let as_of = self.registry.changes();
            let location = self.db.location(LocationId(location_id))?;
            if location.kind == LocationKind::Vault {
                let vault_id = location.vault_id.ok_or_else(|| {
                    FerryError::internal(
                        "location.vault.missing",
                        "a vault location names no vault",
                    )
                })?;
                let vault = Arc::new(self.unlocked_vault(vault_id.0).await?) as Arc<dyn Store>;
                // A folder inside the vault that is a sync's side
                // (SPEC §6.21): the same handle, a folder down. Nothing is
                // kept for it, so it locks when the vault does.
                if location.parent_location_id.is_some() && !location.root_path.is_empty() {
                    let root = crate::convert::rel_path(&location.root_path)?;
                    return Ok(Arc::new(layer::Subtree::new(vault, root)) as Arc<dyn Store>);
                }
                return Ok(vault);
            }
            if location.waits_for.is_some() {
                return Err(ferry_store::Error::unreachable(
                    "this folder came from a backup and was not picked on this device yet",
                )
                .with_reason(ferry_store::Reason::FolderNotPicked)
                .with_retryable(false)
                .into());
            }
            // SPEC §8.8: a host reached only over Tailscale, with
            // Tailscale off, is not tried. The answer would be a timeout
            // a minute long; this one names the cause.
            if self.tailscale_off_for(&location) == Some(backends::Tailnet::Only) {
                // `Some` only for a location on a connection.
                let connection = location.connection_id.map_or(0, |id| id.0);
                return Err(self.not_tried_without_tailscale(connection));
            }
            if let Some(store) = locked(&self.registry.stores).get(&location_id) {
                return Ok(Arc::clone(store));
            }
            let store = self.open_location(&location, as_of).await?;
            {
                let mut stores = locked(&self.registry.stores);
                if self.registry.changes() == as_of {
                    // Two callers may have built it at once; the first one
                    // kept is the one everybody gets.
                    return Ok(Arc::clone(stores.entry(location_id).or_insert(store)));
                }
            }
            // Its connection was changed meanwhile: this may be the old
            // place.
            self.store(location_id).await
        })
    }

    /// How much of a location's connection is out of reach because
    /// Tailscale is off (SPEC §8.8): `None` when Tailscale is up, when
    /// the app has not reported the device's state, or when the
    /// connection has no tailnet address.
    pub(crate) fn tailscale_off_for(&self, location: &Location) -> Option<backends::Tailnet> {
        if location.kind != LocationKind::Remote || !self.knows_tailscale_is_off() {
            return None;
        }
        self.tailscale_off(&self.db.connection(location.connection_id?).ok()?)
    }

    /// The same of a connection.
    fn tailscale_off(&self, connection: &ferry_db::Connection) -> Option<backends::Tailnet> {
        if !self.knows_tailscale_is_off() {
            return None;
        }
        match backends::tailnet_of(connection) {
            backends::Tailnet::No => None,
            some => Some(some),
        }
    }

    fn knows_tailscale_is_off(&self) -> bool {
        let device = self
            .environment
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Nothing reported yet: nothing is known, so nothing is refused (the
        // command line never reports).
        device.network != crate::core::NetworkKind::Unknown
            && !backends::tailscale_up(&device.tailscale_addresses)
    }

    /// The answer of a connection that is not tried because Tailscale is
    /// off. It is known why, so the connection is waiting (SPEC §8.10).
    fn not_tried_without_tailscale(&self, connection_id: i64) -> FerryError {
        self.note_connection(
            connection_id,
            ferry_db::ConnectionState::Unreachable,
            Some(crate::codes::TAILSCALE_OFF),
            false,
        );
        ferry_store::Error::unreachable("Tailscale is off")
            .with_reason(ferry_store::Reason::TailscaleOff)
            .with_retryable(false)
            .into()
    }

    /// Builds the store of a location that is not the inside of a vault.
    async fn open_location(
        &self,
        location: &Location,
        as_of: u64,
    ) -> Result<Arc<dyn Store>, FerryError> {
        let probed: Option<Abilities> = location.abilities.as_ref().and_then(abilities::from_json);
        match location.kind {
            LocationKind::Device => {
                let mut store = DeviceStore::new(&location.root_path);
                if let Some(abilities) = probed {
                    store = store.with_abilities(abilities);
                }
                let store = store.with_names_of_its_drive();
                // A folder iCloud keeps is the same folder with the
                // platform's help (`cloud.rs`).
                Ok(self.device_store(&location.root_path, store))
            }
            LocationKind::Remote => {
                let connection_id = location.connection_id.ok_or_else(|| {
                    FerryError::internal(
                        "location.connection.missing",
                        "a location on a server names no connection",
                    )
                })?;
                let connection = self.db.connection(connection_id)?;
                let stand_in = locked(&self.registry.stand_ins)
                    .get(&location.id.0)
                    .cloned();
                let backend = match stand_in {
                    Some(backend) => backend,
                    None => self
                        .backend_of(&connection, location, probed, as_of)
                        .await
                        // A password the secret store has lost, a Drive
                        // sign-in that cannot be renewed: said by opening,
                        // before any request (SPEC §8.10).
                        .inspect_err(|error| self.note_failure(connection_id.0, error))?,
                };
                let stacked = layer::stack(backend, &self.registry.layers_for(&connection));
                // At the top of all of a server's shares a move from one
                // share to another is many requests, not one: it is made
                // above the layers, so each is timed and retried by itself
                // (SPEC §8.11).
                #[cfg(feature = "smb")]
                let stacked =
                    if location.root_path.is_empty() && backends::is_all_shares(&connection) {
                        ferry_store::backend::smb::SmbServer::above_layers(stacked)
                    } else {
                        stacked
                    };
                Ok(self.watched(connection_id.0, stacked))
            }
            LocationKind::ICloud => Err(backends::not_built("iCloud Drive")),
            LocationKind::Vault => Err(FerryError::internal(
                "location.vault.unexpected",
                "the inside of a vault is opened through its vault",
            )),
        }
    }

    /// A folder that is no location: one of this computer, or one in a
    /// connection. Nothing is kept of it.
    pub(crate) async fn open_outside(
        &self,
        connection_id: Option<i64>,
        root_path: String,
    ) -> Result<Arc<dyn Store>, FerryError> {
        self.ensure_running()?;
        let as_of = self.registry.changes();
        let now = ferry_db::UnixMillis::default();
        let location = Location {
            id: LocationId(0),
            spec: ferry_db::LocationSpec {
                kind: if connection_id.is_some() {
                    LocationKind::Remote
                } else {
                    LocationKind::Device
                },
                name: String::new(),
                connection_id: connection_id.map(ConnectionId),
                root_path,
                bookmark: None,
                vault_id: None,
            },
            abilities: None,
            probed_at: None,
            marker: None,
            created_at: now,
            updated_at: now,
            hidden: true,
            parent_location_id: None,
            parent_path: None,
            waits_for: None,
            origin: None,
            place_number: 0,
        };
        if self.tailscale_off_for(&location) == Some(backends::Tailnet::Only) {
            return Err(self.not_tried_without_tailscale(connection_id.unwrap_or(0)));
        }
        self.open_location(&location, as_of).await
    }

    /// The backend of a remote location, from its connection as saved.
    async fn backend_of(
        &self,
        connection: &ferry_db::Connection,
        location: &Location,
        probed: Option<Abilities>,
        as_of: u64,
    ) -> Result<Arc<dyn Store>, FerryError> {
        // Only these two keep a server of their own.
        #[cfg(not(any(feature = "smb", feature = "ssh")))]
        let _ = as_of;
        let secret = self.connection_secret(connection).await?;
        let root = crate::convert::rel_path(&location.root_path)?;
        let settings = backends::settings_of(connection)?;
        let account = connection.account_id.map(|id| id.0);
        #[cfg(feature = "smb")]
        if let ConnectionSettings::Smb { smb } = &settings
            && backends::smb_all_shares(smb)
        {
            let server = self.smb_server(connection.id.0, smb, secret, as_of)?;
            return Ok(backends::smb_on_server(&server, &root, probed));
        }
        #[cfg(feature = "ssh")]
        if let ConnectionSettings::Ssh { ssh } = &settings {
            let server = self.ssh_server(connection.id.0, ssh, secret, as_of)?;
            return Ok(backends::ssh_on_server(&server, &root, probed));
        }
        self.open_backend(&settings, secret, account, &root, probed)
            .await
    }

    /// The server of an all-shares SMB connection: the one every
    /// location on it uses, made at the first use.
    #[cfg(feature = "smb")]
    pub(crate) fn smb_server(
        &self,
        connection_id: i64,
        smb: &crate::connections::SmbSettings,
        secret: Option<Zeroizing<String>>,
        as_of: u64,
    ) -> Result<ferry_store::backend::smb::SmbServer, FerryError> {
        if let Some(server) = locked(&self.registry.smb_servers).get(&connection_id) {
            return Ok(server.clone());
        }
        let server = backends::smb_server(smb, secret)?;
        let mut servers = locked(&self.registry.smb_servers);
        if self.registry.changes() != as_of {
            return Ok(server);
        }
        Ok(servers.entry(connection_id).or_insert(server).clone())
    }

    /// The computer of an SSH connection: the one every location and every
    /// terminal on it uses, made at the first use.
    #[cfg(feature = "ssh")]
    fn ssh_server(
        &self,
        connection_id: i64,
        ssh: &crate::ssh::SshSettings,
        secret: Option<Zeroizing<String>>,
        as_of: u64,
    ) -> Result<ferry_store::backend::ssh::SshServer, FerryError> {
        if let Some(server) = self.ssh_server_in_use(connection_id) {
            return Ok(server);
        }
        let mut known = ssh.clone();
        self.know_the_way(connection_id, &mut known)?;
        let config = backends::ssh_config(&known, secret)?;
        let config = config.on_files_way(crate::ssh::files::keeper(
            self.db.clone(),
            connection_id,
            known,
        ));
        let server = ferry_store::backend::ssh::SshServer::new(config)?;
        let mut servers = locked(&self.registry.ssh_servers);
        if self.registry.changes() != as_of {
            return Ok(server);
        }
        Ok(servers.entry(connection_id).or_insert(server).clone())
    }

    /// The computer of an SSH connection, if anything has used it since the
    /// connection was last changed.
    #[cfg(feature = "ssh")]
    pub(crate) fn ssh_server_in_use(
        &self,
        connection_id: i64,
    ) -> Option<ferry_store::backend::ssh::SshServer> {
        locked(&self.registry.ssh_servers)
            .get(&connection_id)
            .cloned()
    }

    /// The computer of a saved SSH connection, for a terminal on it.
    ///
    /// # Errors
    ///
    /// `Unreachable` when it is reached over Tailscale only and Tailscale is
    /// off; `Auth` when its secret is gone or unreadable.
    #[cfg(feature = "ssh")]
    pub(crate) async fn ssh_server_of(
        &self,
        connection_id: i64,
    ) -> Result<ferry_store::backend::ssh::SshServer, FerryError> {
        let as_of = self.registry.changes();
        let ssh = self.ssh_settings_of(connection_id)?;
        let connection = self.db.connection(ferry_db::ConnectionId(connection_id))?;
        if self.tailscale_off(&connection) == Some(backends::Tailnet::Only) {
            return Err(self.not_tried_without_tailscale(connection_id));
        }
        if let Some(server) = self.ssh_server_in_use(connection_id) {
            return Ok(server);
        }
        let secret = self.connection_secret(&connection).await?;
        self.ssh_server(connection_id, &ssh, secret, as_of)
    }

    /// The backend for a connection's settings: a Drive through its
    /// account, every other kind from its settings and its secret.
    pub(crate) async fn open_backend(
        &self,
        settings: &ConnectionSettings,
        secret: Option<Zeroizing<String>>,
        account_id: Option<i64>,
        root: &RelPath,
        probed: Option<Abilities>,
    ) -> Result<Arc<dyn Store>, FerryError> {
        match settings {
            ConnectionSettings::GoogleDrive { drive } => {
                self.open_drive(account_id, drive, root, probed).await
            }
            other => backends::open(other, secret, root, probed).await,
        }
    }

    /// The secret of a connection, from the app's secret store.
    pub(crate) async fn connection_secret(
        &self,
        connection: &ferry_db::Connection,
    ) -> Result<Option<Zeroizing<String>>, FerryError> {
        let Some(name) = connection.secret_ref.clone() else {
            return Ok(None);
        };
        Ok(self.services.secrets.get(name).await?.map(Zeroizing::new))
    }

    /// The store a vault's encrypted files are in.
    pub(crate) async fn vault_backing(&self, vault_id: i64) -> Result<Arc<dyn Store>, FerryError> {
        let vault = self.db.vault(VaultId(vault_id))?;
        self.store(vault.location_id.0).await
    }

    /// A vault's handle, unlocked.
    ///
    /// A vault whose password is kept for unattended runs (SPEC §10.5) is
    /// unlocked here without anyone being asked, unless the app is locked
    /// and the vault only keeps its password behind biometrics.
    ///
    /// # Errors
    ///
    /// `Locked`, code `vault.locked`, when the vault is locked and cannot
    /// unlock itself.
    pub(crate) async fn unlocked_vault(&self, vault_id: i64) -> Result<VaultStore, FerryError> {
        if let Some(vault) = self.registry.vault(vault_id)
            && !vault.is_locked()
        {
            return Ok(vault);
        }
        let record = self.db.vault(VaultId(vault_id))?;
        if record.unattended
            && let Some(name) = record.secret_ref.clone()
            && let Some(password) = self.services.secrets.get(name).await?
        {
            let password = Zeroizing::new(password);
            return self.unlock_vault(vault_id, &password, false).await;
        }
        Err(FerryError::new(ErrorKind::Locked, "vault.locked")
            .with_message(format!("the vault \"{}\" is locked", record.name)))
    }

    /// Unlocks a vault with a password: the same handle again when there is
    /// one, so whoever holds it carries on (SPEC §10.5).
    ///
    /// A handle fixes how it treats entries it cannot read. When the one
    /// there treats them the other way than is asked for now, a new handle
    /// takes its place, and the old one is locked once the password has
    /// opened the new: so unlocking the ordinary way always ends the
    /// skipping, which is what lets a sync through again (SPEC §10.4), and
    /// a wrong password changes nothing.
    ///
    /// # Errors
    ///
    /// The typed errors of SPEC §10.3, as [`vault_error`] words them.
    pub(crate) async fn unlock_vault(
        &self,
        vault_id: i64,
        password: &str,
        skip_undecryptable: bool,
    ) -> Result<VaultStore, FerryError> {
        if let Some(existing) = self.registry.vault(vault_id)
            && existing.skips_unreadable() == skip_undecryptable
        {
            existing.unlock_again(password).await.map_err(vault_error)?;
            self.bus.emit(Event::VaultUnlocked { vault_id });
            return Ok(existing);
        }
        let as_of = self.registry.changes();
        let backing = self.vault_backing(vault_id).await?;
        let options = VaultOptions {
            undecryptable: if skip_undecryptable {
                Undecryptable::Skip
            } else {
                Undecryptable::Fail
            },
        };
        let vault = VaultStore::unlock(backing, password, options)
            .await
            .map_err(vault_error)?;
        // A handle of the other kind, if there was one, is locked now:
        // whoever held it asks again and gets this one.
        self.registry.drop_vault(vault_id);
        if !self.registry.keep_vault(vault_id, vault.clone(), as_of) {
            // Its storage was led elsewhere meanwhile: not this vault.
            vault.lock();
            return Box::pin(self.unlock_vault(vault_id, password, skip_undecryptable)).await;
        }
        self.bus.emit(Event::VaultUnlocked { vault_id });
        Ok(vault)
    }

    /// The IDs of the locations on a connection.
    pub(crate) fn locations_on(&self, connection: i64) -> Result<Vec<i64>, FerryError> {
        Ok(self
            .db
            .locations_of_connection(ConnectionId(connection))?
            .iter()
            .map(|location| location.id.0)
            .collect())
    }
}

/// A failure to open a vault, worded for the boundary (SPEC §10.3).
///
/// The kinds are the storage layer's; the codes are the vault's own, so an
/// app can tell a wrong password from a refused server sign-in, both of
/// which are `Auth`.
///
/// | Found | Kind | Code |
/// |---|---|---|
/// | The password is wrong | `Auth` | `vault.password.wrong` |
/// | Damaged or re-signed root files | `Corrupt` | `vault.corrupt` |
/// | Another format, Hub, an unknown cipher | `Unsupported` | `vault.unsupported` |
/// | No vault here | `NotFound` | `vault.not-a-vault` |
/// | A vault is already here (create) | `Conflict` | `vault.exists` |
///
/// Anything else is the location underneath failing, and keeps its
/// `store.*` code.
pub(crate) fn vault_error(error: ferry_store::Error) -> FerryError {
    use ferry_store::ErrorKind as Kind;
    let code = match (error.kind(), error.reason()) {
        (Kind::Auth, _) => "vault.password.wrong",
        (Kind::Corrupt, _) => "vault.corrupt",
        (Kind::Unsupported, None) => "vault.unsupported",
        (Kind::NotFound, _) if error.path().is_none() => "vault.not-a-vault",
        (Kind::Conflict, Some(ferry_store::Reason::AlreadyExists)) => "vault.exists",
        _ => return error.into(),
    };
    let message = error.message().to_owned();
    let path = error.path().map(RelPath::as_str).map(str::to_owned);
    let kind = FerryError::from(error).kind();
    let mut out = FerryError::new(kind, code)
        .with_message(message)
        .with_retryable(false);
    if let Some(path) = path {
        out = out.with_path(path);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_names_are_stable() {
        // These names are in people's Keychains: changing one orphans a
        // password (SPEC §14.2).
        assert_eq!(connection_secret(7), "connection.7.secret");
        assert_eq!(vault_secret(3), "vault.3.password");
        assert_eq!(account_secret(1), "account.1.token");
    }

    #[test]
    fn vault_failures_get_their_own_codes() {
        let wrong = vault_error(ferry_store::Error::auth("no"));
        assert_eq!(wrong.kind(), ErrorKind::Auth);
        assert_eq!(wrong.detail().code, "vault.password.wrong");
        assert!(!wrong.detail().retryable);

        let corrupt = vault_error(ferry_store::Error::corrupt("bad"));
        assert_eq!(corrupt.detail().code, "vault.corrupt");

        let other = vault_error(ferry_store::Error::unsupported("format 7"));
        assert_eq!(other.kind(), ErrorKind::Unsupported);
        assert_eq!(other.detail().code, "vault.unsupported");

        let absent = vault_error(ferry_store::Error::not_found("not a vault"));
        assert_eq!(absent.detail().code, "vault.not-a-vault");

        let server = vault_error(ferry_store::Error::unreachable("no route"));
        assert_eq!(server.detail().code, "store.unreachable");
        assert!(server.is_waiting());
    }
}
