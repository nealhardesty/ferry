//! Vaults: Cryptomator vaults as locations (ARCHITECTURE §9.2, "Vaults";
//! SPEC §10).
//!
//! A vault is two rows and one handle. The `vault` row names the location
//! that holds its encrypted files. A `location` row of kind vault is its
//! decrypted inside, and is what Browse, the file calls and a sync are
//! given: nothing above this module knows that one of its locations is
//! encrypted. The handle is the unlocked [`ferry_vault::VaultStore`], kept
//! by the registry; its keys exist only in the core's memory and never
//! cross the boundary (SPEC §10.5).
//!
//! # What is here
//!
//! * **Detect** what a location holds, before any password is asked for.
//! * **Create** a new vault of format 8, with either cipher, and **add** one
//!   that already exists.
//! * **Unlock**, with a password or with the one kept in the secret store;
//!   **lock**, one or all; lock on idle and when the app locks.
//! * **Status**, with what the unlocked vault can do.
//! * The **notices** the screens must show (SPEC §10.6, SPEC §10.9).
//!
//! # Creating and writing are not hidden, and are not audited
//!
//! Ferry's implementation is written from the published format and checked
//! both ways against the official command-line tool (ARCHITECTURE §13.3).
//! It has not been audited, and the official *apps* have not yet opened a
//! vault Ferry wrote (ROADMAP V-10). So creation and writing are offered,
//! and every status carries the notice saying so, for the screens to show
//! where vaults are created (SPEC §10.6): [`vault_notices`].
//!
//! # Errors
//!
//! | Found | Kind | Code |
//! |---|---|---|
//! | The password is wrong | `Auth` | `vault.password.wrong` |
//! | No password given and none kept | `Auth` | `vault.password.needed` |
//! | Damaged or re-signed root files | `Corrupt` | `vault.corrupt` |
//! | An older format, UVF, Hub, an unknown cipher | `Unsupported` | `vault.unsupported` |
//! | No vault at the location | `NotFound` | `vault.not-a-vault` |
//! | Creating where a vault already is | `Conflict` | `vault.exists` |
//! | Using the inside of a locked vault | `Locked` | `vault.locked` |
//!
//! Changing a vault's password, recovery keys, Cryptomator Hub and UVF are
//! not in version 1.0 (SPEC §10.8) and have no calls.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ferry_db::{LocationId, LocationSpec, VaultId, VaultSpec, keys};
use ferry_store::Store;
use ferry_vault::{CipherCombo, CreateOptions, ScryptParams, VaultKind, VaultOptions, VaultStore};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::abilities::LocationAbilities;
use crate::convert::now_ms;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::events::{Definition, Event};
use crate::registry::{vault_error, vault_secret};
use crate::runtime;

/// The ciphers a vault encrypts file contents with (SPEC §10.1). Names are
/// always AES-SIV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum VaultCipher {
    /// AES-GCM. The default for new vaults since 2021, in Cryptomator and
    /// here.
    #[default]
    AesGcm,
    /// AES-CTR with HMAC-SHA256. What older vaults use. The official apps
    /// read and write it; choose it only for a reason.
    AesCtrHmac,
}

impl From<CipherCombo> for VaultCipher {
    fn from(combo: CipherCombo) -> Self {
        match combo {
            CipherCombo::SivGcm => Self::AesGcm,
            CipherCombo::SivCtrMac => Self::AesCtrHmac,
        }
    }
}

impl From<VaultCipher> for CipherCombo {
    fn from(cipher: VaultCipher) -> Self {
        match cipher {
            VaultCipher::AesGcm => Self::SivGcm,
            VaultCipher::AesCtrHmac => Self::SivCtrMac,
        }
    }
}

/// What a location looks like from its root files, before any password is
/// asked for (SPEC §10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum VaultDetection {
    /// A Cryptomator vault of format 8, or one that will say what it is
    /// when unlocked. It can be added.
    Cryptomator,
    /// A vault older than format 8. Opening it once in Cryptomator
    /// migrates it.
    Legacy,
    /// A vault in the newer Unified Vault Format, which Ferry does not
    /// read yet (SPEC §10.8).
    Uvf,
    /// Not a vault. One can be created here.
    NotAVault,
}

impl From<VaultKind> for VaultDetection {
    fn from(kind: VaultKind) -> Self {
        match kind {
            VaultKind::Cryptomator => Self::Cryptomator,
            VaultKind::Legacy => Self::Legacy,
            VaultKind::Uvf => Self::Uvf,
            VaultKind::NotAVault => Self::NotAVault,
        }
    }
}

/// Why a vault was locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum LockReason {
    /// The user locked it.
    User,
    /// It sat unused for its lock-after time (SPEC §10.5).
    Idle,
    /// The app locked (SPEC §14.3).
    AppLock,
    /// The core stopped.
    Stopped,
    /// The vault was removed from Ferry.
    Removed,
}

/// How much a notice matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel {
    /// Must be shown where vaults are created and written (SPEC §10.6).
    Caution,
    /// A property of the format, for the vault's information screen
    /// (SPEC §10.9).
    Information,
}

/// Something the vault screens state (SPEC §10.6, SPEC §10.9).
///
/// The code is stable, so an app can word a notice itself; the English
/// text is here so that both platforms and the command-line tool say the
/// same thing until one does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct VaultNotice {
    /// A stable code, such as `vault.unaudited`.
    pub code: String,
    /// How much it matters.
    pub level: NoticeLevel,
    /// A few words.
    pub title: String,
    /// The whole of it.
    pub text: String,
}

/// The code of the notice that Ferry's vault implementation is unaudited.
pub const NOTICE_UNAUDITED: &str = "vault.unaudited";

/// The notices of SPEC §10.6 and SPEC §10.9, the caution first.
#[uniffi::export]
#[must_use]
pub fn vault_notices() -> Vec<VaultNotice> {
    let notice = |code: &str, level, title: &str, text: &str| VaultNotice {
        code: code.to_owned(),
        level,
        title: title.to_owned(),
        text: text.to_owned(),
    };
    vec![
        notice(
            NOTICE_UNAUDITED,
            NoticeLevel::Caution,
            "Unaudited: keep a second copy",
            "Ferry reads and writes Cryptomator vaults with its own implementation of the \
             published vault format. It is tested in both directions against the official \
             Cryptomator command-line tool, but it has not been independently audited, and the \
             official Cryptomator apps have not yet been checked against a vault Ferry wrote. \
             Keep a second copy of anything in a vault that Ferry creates or writes to.",
        ),
        notice(
            "vault.format.shape-visible",
            NoticeLevel::Information,
            "Sizes and structure are visible",
            "File sizes, the number of files in each folder, the times of changes and the \
             shape of the folder tree can be read from the encrypted vault. Names and contents \
             cannot.",
        ),
        notice(
            "vault.format.truncation",
            NoticeLevel::Information,
            "A file cut short at a chunk boundary reads as a shorter file",
            "Each 32 KiB chunk is sealed with its position, not with the file's length. If \
             whole chunks are removed from the end of an encrypted file, what is left reads as \
             a shorter file. Any other damage is detected.",
        ),
        notice(
            "vault.format.content-not-bound-to-name",
            NoticeLevel::Information,
            "Contents are not sealed to names",
            "Someone who can write to the vault's storage can exchange two encrypted files' \
             contents, or put back an old version of a file, without the password.",
        ),
        notice(
            "vault.format.folder-pointers",
            NoticeLevel::Information,
            "Folder pointers are not signed",
            "Someone who can write to the vault's storage can point a folder at another \
             folder's contents. Pointed at nothing, Ferry reports the folder as damaged.",
        ),
    ]
}

/// A vault Ferry knows about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct VaultRecord {
    /// Its ID.
    pub id: i64,
    /// The name shown in the interface.
    pub name: String,
    /// The location whose root holds the vault's encrypted files.
    pub storage_location_id: i64,
    /// The location that is the vault's decrypted inside: the one to
    /// browse, write to, and name as a sync's hub or target.
    pub location_id: Option<i64>,
    /// Lock after this many seconds without use. `None`: the setting
    /// `security.vault_lock_after_secs` (10 minutes). Zero: never for
    /// idleness; it still locks with the app and by hand.
    pub lock_after_secs: Option<u32>,
    /// The password is kept in the app's secret store (SPEC §10.5).
    pub keep_password: bool,
    /// The kept password is used by background runs without asking
    /// (SPEC §10.5).
    pub unattended: bool,
    /// When it was added, in Unix milliseconds.
    pub created_ms: i64,
    /// When its settings last changed, in Unix milliseconds.
    pub updated_ms: i64,
}

/// A vault and its state right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct VaultStatus {
    /// The vault.
    pub vault: VaultRecord,
    /// Whether it is unlocked.
    pub unlocked: bool,
    /// The cipher its contents use. Known only while unlocked: the
    /// settings file is signed with the vault's keys.
    pub cipher: Option<VaultCipher>,
    /// The vault's own random identifier. Known only while unlocked.
    pub vault_uuid: Option<String>,
    /// What the unlocked vault can do as a location (SPEC §10.4).
    pub abilities: Option<LocationAbilities>,
    /// Seconds since it was last used. `None` while locked.
    pub idle_secs: Option<u64>,
    /// The lock-after time in force, in seconds: the vault's own or the
    /// setting's. Zero: never for idleness.
    pub lock_after_secs: u32,
    /// Whether Ferry's writes to this vault carry the unaudited notice
    /// ([`NOTICE_UNAUDITED`]). True for every vault today; a field so the
    /// screens read it instead of assuming.
    pub unaudited: bool,
    /// Whether it is unlocked to skip the entries it cannot read: its
    /// listings may be short, and **no sync runs through it** until it is
    /// unlocked the ordinary way (SPEC §10.4). A run that tries ends
    /// waiting, with `locked.skipping_unreadable` in its detail. False
    /// while locked.
    #[uniffi(default = false)]
    pub skipping_unreadable: bool,
}

/// A vault to create.
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct VaultCreateRequest {
    /// The location whose root the vault is made in. It must not already
    /// hold a vault.
    pub location_id: i64,
    /// The name shown in the interface.
    pub name: String,
    /// The password. It is used to make the vault's keys and then dropped,
    /// unless `keep_password` is on.
    pub password: String,
    /// The cipher. AES-GCM unless there is a reason.
    pub cipher: VaultCipher,
    /// Keep the password in the app's secret store.
    #[uniffi(default = false)]
    pub keep_password: bool,
    /// Let background runs use the kept password without asking.
    #[uniffi(default = false)]
    pub unattended: bool,
    /// Lock after this many seconds without use. `None`: the setting.
    #[uniffi(default = None)]
    pub lock_after_secs: Option<u32>,
}

impl fmt::Debug for VaultCreateRequest {
    /// Never prints the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultCreateRequest")
            .field("location_id", &self.location_id)
            .field("name", &self.name)
            .field("password", &"***")
            .field("cipher", &self.cipher)
            .field("keep_password", &self.keep_password)
            .field("unattended", &self.unattended)
            .field("lock_after_secs", &self.lock_after_secs)
            .finish()
    }
}

/// What can be changed about a vault after it is added.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VaultSettings {
    /// The name shown in the interface.
    pub name: String,
    /// Lock after this many seconds without use. `None`: the setting.
    pub lock_after_secs: Option<u32>,
    /// Keep the password in the app's secret store.
    pub keep_password: bool,
    /// Let background runs use the kept password without asking. Needs
    /// `keep_password`.
    pub unattended: bool,
}

/// Starts the task that locks vaults which have sat idle (SPEC §10.5).
pub(crate) fn spawn_idle_watch(shared: &Arc<Shared>, every: Duration) -> Result<(), FerryError> {
    // The task holds the core weakly: a core that is dropped is not kept
    // alive by its own housekeeping.
    let weak = Arc::downgrade(shared);
    let root = shared.root.clone();
    let every = every.max(Duration::from_millis(10));
    shared.tasks.spawn_on(
        async move {
            loop {
                tokio::select! {
                    biased;
                    () = root.cancelled() => break,
                    () = tokio::time::sleep(every) => {}
                }
                let Some(shared) = weak.upgrade() else { break };
                shared.lock_idle_vaults();
            }
        },
        runtime::handle()?.handle(),
    );
    Ok(())
}

impl Shared {
    /// The lock-after time in force for a vault, in seconds.
    fn lock_after(&self, vault: &ferry_db::Vault) -> u32 {
        vault.lock_after_secs.unwrap_or_else(|| {
            self.db
                .setting(&keys::VAULT_LOCK_AFTER_SECS)
                .unwrap_or_else(|_| keys::VAULT_LOCK_AFTER_SECS.default_value())
        })
    }

    /// Locks every unlocked vault that has sat unused for its lock-after
    /// time, and returns which.
    pub(crate) fn lock_idle_vaults(&self) -> Vec<i64> {
        let mut locked = Vec::new();
        for (id, handle) in self.registry.vault_handles() {
            if handle.is_locked() {
                continue;
            }
            let Ok(vault) = self.db.vault(VaultId(id)) else {
                // The row is gone: nothing should hold its keys.
                handle.lock();
                continue;
            };
            let after = self.lock_after(&vault);
            if after > 0 && handle.idle_for() >= Duration::from_secs(u64::from(after)) {
                handle.lock();
                self.after_vault_locked(id);
                self.bus.emit(Event::VaultLocked {
                    vault_id: id,
                    reason: LockReason::Idle,
                });
                locked.push(id);
            }
        }
        locked
    }

    /// The location that is a vault's inside, if it has one.
    pub(crate) fn inside_of(&self, vault_id: i64) -> Result<Option<i64>, FerryError> {
        Ok(self
            .db
            .locations()?
            .iter()
            .find(|location| {
                location.vault_id == Some(VaultId(vault_id))
                    && location.parent_location_id.is_none()
            })
            .map(|location| location.id.0))
    }

    /// Every location that reaches inside a vault: its inside, and the
    /// folders of it that syncs have as sides (SPEC §6.21).
    pub(crate) fn insides_of(&self, vault_id: i64) -> Result<Vec<i64>, FerryError> {
        Ok(self
            .db
            .locations()?
            .iter()
            .filter(|location| location.vault_id == Some(VaultId(vault_id)))
            .map(|location| location.id.0)
            .collect())
    }

    fn vault_record(&self, vault: &ferry_db::Vault) -> Result<VaultRecord, FerryError> {
        Ok(VaultRecord {
            id: vault.id.0,
            name: vault.name.clone(),
            storage_location_id: vault.location_id.0,
            location_id: self.inside_of(vault.id.0)?,
            lock_after_secs: vault.lock_after_secs,
            keep_password: vault.keep_password,
            unattended: vault.unattended,
            created_ms: vault.created_at,
            updated_ms: vault.updated_at,
        })
    }

    pub(crate) fn vault_status(&self, vault_id: i64) -> Result<VaultStatus, FerryError> {
        let vault = self.db.vault(VaultId(vault_id))?;
        let handle = self
            .registry
            .vault(vault_id)
            .filter(|handle| !handle.is_locked());
        let config = handle.as_ref().and_then(|handle| handle.config().ok());
        Ok(VaultStatus {
            unlocked: handle.is_some(),
            cipher: config.as_ref().map(|config| config.cipher_combo.into()),
            vault_uuid: config.map(|config| config.id),
            abilities: handle.as_ref().map(|handle| handle.abilities().into()),
            idle_secs: handle.as_ref().map(|handle| handle.idle_for().as_secs()),
            lock_after_secs: self.lock_after(&vault),
            unaudited: true,
            skipping_unreadable: handle
                .as_ref()
                .is_some_and(ferry_vault::VaultStore::skips_unreadable),
            vault: self.vault_record(&vault)?,
        })
    }

    async fn detect_vault(&self, location_id: i64) -> Result<VaultDetection, FerryError> {
        let store = self.store(location_id).await?;
        Ok(VaultStore::detect(store.as_ref()).await?.into())
    }

    /// Writes the two rows of a vault: the vault, and the location that is
    /// its inside.
    fn record_vault(&self, spec: &VaultSpec) -> Result<ferry_db::Vault, FerryError> {
        let now = now_ms();
        let vault = self.db.create_vault(spec, now)?;
        if let Err(error) = self
            .db
            .create_location(&LocationSpec::vault(spec.name.clone(), vault.id), now)
        {
            let _ = self.db.delete_vault(vault.id);
            return Err(error.into());
        }
        Ok(vault)
    }

    fn announce_vaults(&self) {
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Vaults,
        });
        self.bus.emit(Event::DefinitionsChanged {
            what: Definition::Locations,
        });
    }

    async fn create_vault(
        &self,
        request: VaultCreateRequest,
        scrypt: ScryptParams,
    ) -> Result<VaultStatus, FerryError> {
        self.ensure_running()?;
        let password = Zeroizing::new(request.password.clone());
        // A password is never written anywhere; this makes sure of it.
        self.log.scrubber.remember(&password);
        let name = checked_name(&request.name)?;
        if password.is_empty() {
            return Err(FerryError::new(ErrorKind::Auth, "vault.password.empty")
                .with_message("a vault needs a password"));
        }
        check_keeping(request.keep_password, request.unattended)?;
        let as_of = self.registry.changes();
        let location = self.db.location(LocationId(request.location_id))?;
        let store = self.store(location.id.0).await?;
        let created = VaultStore::create(
            store,
            &password,
            CreateOptions {
                cipher_combo: request.cipher.into(),
                scrypt,
            },
            VaultOptions::default(),
        )
        .await
        .map_err(vault_error)?;

        let mut spec = VaultSpec::new(location.id, name);
        spec.lock_after_secs = request.lock_after_secs;
        let vault = match self.record_vault(&spec) {
            Ok(vault) => vault,
            Err(error) => {
                // The files are a whole vault and stay; it can be added
                // again. The keys go.
                created.lock();
                return Err(error);
            }
        };
        // Not kept when its storage was led elsewhere meanwhile: it is
        // unlocked again at its first use.
        self.registry.keep_vault(vault.id.0, created, as_of);
        if request.keep_password {
            self.keep_password(&vault, &spec, &password, request.unattended)
                .await?;
        }
        self.announce_vaults();
        self.bus.emit(Event::VaultUnlocked {
            vault_id: vault.id.0,
        });
        self.vault_status(vault.id.0)
    }

    /// Puts a vault's password in the secret store and says so in its row.
    async fn keep_password(
        &self,
        vault: &ferry_db::Vault,
        spec: &VaultSpec,
        password: &str,
        unattended: bool,
    ) -> Result<(), FerryError> {
        let name = vault_secret(vault.id.0);
        self.services
            .secrets
            .set(name.clone(), password.to_owned())
            .await?;
        let mut kept = spec.clone();
        kept.keep_password = true;
        kept.unattended = unattended;
        kept.secret_ref = Some(name);
        self.db.update_vault(vault.id, &kept, now_ms())?;
        Ok(())
    }

    async fn add_vault(&self, location_id: i64, name: String) -> Result<VaultStatus, FerryError> {
        self.ensure_running()?;
        let name = checked_name(&name)?;
        let location = self.db.location(LocationId(location_id))?;
        if self
            .db
            .vaults()?
            .iter()
            .any(|vault| vault.location_id == location.id)
        {
            return Err(FerryError::new(ErrorKind::Conflict, "vault.already-added")
                .with_retryable(false)
                .with_message("the vault at this location is already in Ferry"));
        }
        match self.detect_vault(location_id).await? {
            VaultDetection::Cryptomator => {}
            VaultDetection::NotAVault => {
                return Err(FerryError::new(ErrorKind::NotFound, "vault.not-a-vault")
                    .with_message("this location is not a Cryptomator vault"));
            }
            VaultDetection::Legacy => {
                return Err(FerryError::new(ErrorKind::Unsupported, "vault.unsupported")
                    .with_message(
                        "this vault uses a format older than 8; open it once in Cryptomator to migrate it",
                    ));
            }
            VaultDetection::Uvf => {
                return Err(FerryError::new(ErrorKind::Unsupported, "vault.unsupported")
                    .with_message(
                        "this vault uses the Unified Vault Format, which Ferry does not read yet",
                    ));
            }
        }
        let vault = self.record_vault(&VaultSpec::new(location.id, name))?;
        self.announce_vaults();
        self.vault_status(vault.id.0)
    }

    async fn unlock_vault_call(
        &self,
        vault_id: i64,
        password: Option<String>,
        skip_unreadable: bool,
    ) -> Result<VaultStatus, FerryError> {
        self.ensure_running()?;
        let vault = self.db.vault(VaultId(vault_id))?;
        let password = match password.filter(|password| !password.is_empty()) {
            Some(password) => {
                self.log.scrubber.remember(&password);
                Zeroizing::new(password)
            }
            None => {
                let kept = match vault.secret_ref.clone() {
                    Some(name) => self.services.secrets.get(name).await?,
                    None => None,
                };
                Zeroizing::new(kept.ok_or_else(|| {
                    FerryError::new(ErrorKind::Auth, "vault.password.needed")
                        .with_message("this vault's password is not kept: ask for it")
                })?)
            }
        };
        // The handle fixes how unreadable entries are treated, and there
        // is one handle for a vault: asking for the other treatment
        // replaces it (`unlock_vault`). While the one that skips is in
        // place no sync runs through the vault (SPEC §10.4).
        self.unlock_vault(vault_id, &password, skip_unreadable)
            .await?;
        self.vault_status(vault_id)
    }

    pub(crate) fn lock_vault_call(
        &self,
        vault_id: i64,
        reason: LockReason,
    ) -> Result<bool, FerryError> {
        self.db.vault(VaultId(vault_id))?;
        let Some(handle) = self.registry.vault(vault_id) else {
            return Ok(false);
        };
        if handle.is_locked() {
            return Ok(false);
        }
        handle.lock();
        self.after_vault_locked(vault_id);
        self.bus.emit(Event::VaultLocked { vault_id, reason });
        Ok(true)
    }

    async fn update_vault(
        &self,
        vault_id: i64,
        settings: VaultSettings,
        password: Option<String>,
    ) -> Result<VaultStatus, FerryError> {
        self.ensure_running()?;
        let name = checked_name(&settings.name)?;
        check_keeping(settings.keep_password, settings.unattended)?;
        let vault = self.db.vault(VaultId(vault_id))?;
        let mut spec = vault.spec.clone();
        spec.name.clone_from(&name);
        spec.lock_after_secs = settings.lock_after_secs;
        spec.unattended = settings.unattended;

        let secret_name = vault_secret(vault_id);
        match (settings.keep_password, password.filter(|p| !p.is_empty())) {
            (true, Some(password)) => {
                // Never keep a password that does not open the vault.
                let password = Zeroizing::new(password);
                self.unlock_vault(vault_id, &password, false).await?;
                self.services
                    .secrets
                    .set(secret_name.clone(), password.to_string())
                    .await?;
                spec.keep_password = true;
                spec.secret_ref = Some(secret_name);
            }
            (true, None) if vault.keep_password && vault.secret_ref.is_some() => {}
            (true, None) => {
                return Err(FerryError::new(ErrorKind::Auth, "vault.password.needed")
                    .with_message("keeping a password needs the password"));
            }
            (false, _) => {
                self.services.secrets.delete(secret_name).await?;
                spec.keep_password = false;
                spec.unattended = false;
                spec.secret_ref = None;
            }
        }
        self.db.update_vault(vault.id, &spec, now_ms())?;
        // The inside location carries the vault's name.
        if let Some(inside) = self.inside_of(vault_id)? {
            let location = self.db.location(LocationId(inside))?;
            if location.name != name {
                let mut renamed = location.spec.clone();
                renamed.name = name;
                self.db.update_location(location.id, &renamed, now_ms())?;
            }
        }
        self.announce_vaults();
        self.vault_status(vault_id)
    }

    async fn remove_vault(&self, vault_id: i64) -> Result<(), FerryError> {
        self.ensure_running()?;
        let vault = self.db.vault(VaultId(vault_id))?;
        if let Some(inside) = self.inside_of(vault_id)? {
            let mut in_use = !self.db.location_use(LocationId(inside))?.deletable();
            let folders = self.db.sub_locations(LocationId(inside))?;
            for folder in &folders {
                in_use |= !self.db.location_use(folder.id)?.deletable();
            }
            if in_use {
                return Err(FerryError::new(ErrorKind::Conflict, "vault.in-use")
                    .with_retryable(false)
                    .with_message("a sync still uses this vault; remove it from the sync first"));
            }
            self.db.delete_location(LocationId(inside))?;
            self.registry.forget_location(inside);
            self.listings.forget_location(inside);
            self.stop_playing(inside);
        }
        self.db.delete_vault(vault.id)?;
        if self
            .registry
            .vault(vault_id)
            .is_some_and(|handle| !handle.is_locked())
        {
            self.bus.emit(Event::VaultLocked {
                vault_id,
                reason: LockReason::Removed,
            });
        }
        self.registry.drop_vault(vault_id);
        if let Some(name) = vault.secret_ref.clone() {
            self.services.secrets.delete(name).await?;
        }
        self.announce_vaults();
        Ok(())
    }
}

fn checked_name(name: &str) -> Result<String, FerryError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(FerryError::new(ErrorKind::Unsupported, "vault.name.empty")
            .with_message("a vault needs a name"));
    }
    Ok(name.to_owned())
}

fn check_keeping(keep_password: bool, unattended: bool) -> Result<(), FerryError> {
    if unattended && !keep_password {
        return Err(
            FerryError::new(ErrorKind::Unsupported, "vault.unattended.needs-password")
                .with_message("background runs need the password kept"),
        );
    }
    Ok(())
}

impl Core {
    /// As [`create_vault`](Self::create_vault), with a key-derivation cost
    /// of the caller's choosing. **For tests only**: the official cost is
    /// what makes a stolen vault expensive to guess at, and a vault made
    /// with a lower one keeps it for life. Not exported to the apps.
    ///
    /// # Errors
    ///
    /// As [`create_vault`](Self::create_vault).
    #[doc(hidden)]
    pub async fn create_vault_with_cost(
        &self,
        request: VaultCreateRequest,
        scrypt_cost: u32,
    ) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        // The struct may gain fields, so it cannot be written out here.
        #[allow(clippy::field_reassign_with_default)]
        let scrypt = {
            let mut scrypt = ScryptParams::default();
            scrypt.cost = scrypt_cost;
            scrypt
        };
        runtime::run(async move { shared.create_vault(request, scrypt).await }).await
    }
}

#[uniffi::export]
impl Core {
    /// Says what a location holds, from its root files alone
    /// (SPEC §10.3). No password is needed.
    ///
    /// # Errors
    ///
    /// Whatever the location returns when it cannot be reached.
    pub async fn detect_vault(&self, location_id: i64) -> Result<VaultDetection, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.detect_vault(location_id).await }).await
    }

    /// Creates a new, empty vault of format 8 at the root of a location
    /// and returns it unlocked (SPEC §10.7). The vault's inside becomes a
    /// location of its own: [`VaultRecord::location_id`].
    ///
    /// Show the [`NOTICE_UNAUDITED`] notice before calling this
    /// (SPEC §10.6).
    ///
    /// # Errors
    ///
    /// `Conflict`, code `vault.exists`, when the location already holds a
    /// vault; `Auth`, code `vault.password.empty`; `Unsupported`, code
    /// `vault.name.empty` or `vault.unattended.needs-password`; otherwise
    /// whatever the location returns when it cannot be written.
    pub async fn create_vault(
        &self,
        request: VaultCreateRequest,
    ) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.create_vault(request, ScryptParams::default()).await })
            .await
    }

    /// Adds a vault that already exists at the root of a location. It is
    /// added locked; nothing is read but the root files.
    ///
    /// # Errors
    ///
    /// `NotFound`, code `vault.not-a-vault`; `Unsupported`, code
    /// `vault.unsupported`, for a legacy or UVF vault; `Conflict`, code
    /// `vault.already-added`.
    pub async fn add_vault(
        &self,
        location_id: i64,
        name: String,
    ) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.add_vault(location_id, name).await }).await
    }

    /// Every vault with its state, by name. A short list: not paged.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn vaults(&self) -> Result<Vec<VaultStatus>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared
                .db
                .vaults()?
                .iter()
                .map(|vault| shared.vault_status(vault.id.0))
                .collect()
        })
        .await
    }

    /// One vault and its state.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn vault(&self, vault_id: i64) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.vault_status(vault_id)
        })
        .await
    }

    /// Whether a location is inside a vault that is unlocked, now, to skip
    /// the entries it cannot read (SPEC §10.4): the question
    /// [`VaultStatus::skipping_unreadable`] answers for a vault, asked of
    /// a location (the vault's own, or a folder in it that a sync uses).
    /// `false` for a location in no vault, and for a vault that is locked
    /// or unlocked the ordinary way.
    ///
    /// While it is true: a folder of it may list fewer entries than it
    /// holds, no sync runs through it, and settling a conflict, emptying
    /// a sync's trash and removing the copies of what is left out are
    /// refused for any sync with a side there (`Locked`, code
    /// `sync.locked.skipping_unreadable`). Nothing is opened or unlocked
    /// to answer.
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub async fn location_skips_unreadable(&self, location_id: i64) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.db.location(LocationId(location_id))?;
            Ok(shared.skips_unreadable(location_id))
        })
        .await
    }

    /// Unlocks a vault (SPEC §10.3). With no password, the one kept in the
    /// secret store is used; the app asks for biometrics before calling
    /// that way (SPEC §10.5). Announced as [`Event::VaultUnlocked`].
    ///
    /// Whoever was using the vault before it locked carries on.
    ///
    /// `skip_unreadable` is for browsing a vault that a sync service has
    /// littered with conflict copies: entries that cannot be read are left
    /// out of listings instead of failing them. An entry left out of a
    /// listing looks deleted, so **while a vault is unlocked this way no
    /// sync runs through it** (SPEC §10.4): a run or a preview of a sync
    /// with a side in it ends waiting, with the detail
    /// `locked.skipping_unreadable:hub` or `…:target`
    /// ([`error_words`](crate::error_words) has words for it), and
    /// [`VaultStatus::skipping_unreadable`] is true. Calling this again
    /// without it ends the skipping, locked in between or not, and the
    /// sync runs. Whoever was reading the vault through the other kind of
    /// handle is cut off as if it had locked, and carries on at the next
    /// call.
    ///
    /// # Errors
    ///
    /// `Auth`, code `vault.password.wrong` or `vault.password.needed`;
    /// `Corrupt`, code `vault.corrupt`; `Unsupported`, code
    /// `vault.unsupported`; `NotFound`, code `vault.not-a-vault`; or
    /// whatever the location underneath returns, such as `Unreachable`.
    pub async fn unlock_vault(
        &self,
        vault_id: i64,
        password: Option<String>,
        skip_unreadable: bool,
    ) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .unlock_vault_call(vault_id, password, skip_unreadable)
                .await
        })
        .await
    }

    /// Locks a vault: its keys are dropped at once, every later call on
    /// its location answers `Locked`, and a read or write under way stops
    /// within one chunk (SPEC §10.5). Returns whether it was unlocked.
    /// Announced as [`Event::VaultLocked`].
    ///
    /// # Errors
    ///
    /// `NotFound`.
    pub fn lock_vault(&self, vault_id: i64) -> Result<bool, FerryError> {
        self.shared.lock_vault_call(vault_id, LockReason::User)
    }

    /// Locks every vault and returns how many were unlocked.
    pub fn lock_all_vaults(&self) -> u32 {
        let locked = self.shared.registry.lock_all();
        self.shared.listings.clear();
        self.shared.vault_reading.clear();
        for vault_id in &locked {
            self.shared.after_vault_locked(*vault_id);
        }
        for vault_id in &locked {
            self.shared.bus.emit(Event::VaultLocked {
                vault_id: *vault_id,
                reason: LockReason::User,
            });
        }
        u32::try_from(locked.len()).unwrap_or(u32::MAX)
    }

    /// Changes a vault's name, lock-after time, and whether its password
    /// is kept. Turning keeping on needs the password, which is checked
    /// against the vault before it is kept. Turning it off deletes the
    /// kept password.
    ///
    /// # Errors
    ///
    /// `Auth`, code `vault.password.needed` or `vault.password.wrong`;
    /// `Unsupported`, code `vault.unattended.needs-password`.
    pub async fn update_vault(
        &self,
        vault_id: i64,
        settings: VaultSettings,
        password: Option<String>,
    ) -> Result<VaultStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.update_vault(vault_id, settings, password).await }).await
    }

    /// Removes a vault from Ferry: its two rows and its kept password.
    /// **The encrypted files are not touched.** It can be added again.
    ///
    /// # Errors
    ///
    /// `Conflict`, code `vault.in-use`, while a sync uses its inside.
    pub async fn remove_vault(&self, vault_id: i64) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.remove_vault(vault_id).await }).await
    }
}

#[cfg(test)]
mod tests;
