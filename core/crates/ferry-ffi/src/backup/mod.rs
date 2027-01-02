//! A backup of the configuration: writing everything a person set up to
//! one file, and bringing it back (ARCHITECTURE §9.2, "Backups"; SPEC §13).
//!
//! What the file looks like, how large it may be and how it is encrypted
//! is `ferry-backup`'s. This module fills it in from the database and the
//! secret store ([`gather`]), says what a file holds and what of it is here
//! already ([`look`]), and adds what was chosen ([`restore`]). The
//! passphrase for copies made without the person, and when the next one is
//! due, are in [`keep`].
//!
//! Three things hold whatever a file says:
//!
//! * **Nothing that is here is changed**, removed or renamed. An item that
//!   is here already is used as it is. A setting, or a Google client ID,
//!   gets another value only when the person chose that one.
//! * **A sync comes in switched off and without a memory.** Its first run
//!   is a first run and deletes nothing (SPEC §7).
//! * **All or nothing.** Secrets are stored first, under names that are
//!   written down beforehand; then one transaction adds the rest. When
//!   anything fails, the secrets go again.

mod gather;
mod keep;
mod look;
mod restore;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Weak};

use ferry_backup::{Cost, ReadError, Setup, WriteError};
use ferry_db::keys;
use serde::Serialize;
use zeroize::Zeroizing;

use crate::convert::joined;
use crate::core::{Core, Shared};
use crate::error::{ErrorKind, FerryError};
use crate::git::RepoCloneRun;
use crate::locations::LocationRecord;
use crate::runtime;

pub(crate) use keep::State;

/// How a backup file is protected.
#[derive(Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BackupPassphrase {
    /// Not at all: anyone who can open the file can read it, and use the
    /// secrets when they are in it.
    None,
    /// With the passphrase Ferry keeps ([`Core::keep_backup_passphrase`]).
    Kept,
    /// With this one.
    Given {
        /// The passphrase.
        passphrase: String,
    },
}

impl fmt::Debug for BackupPassphrase {
    /// Never prints the passphrase.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::None => "None",
            Self::Kept => "Kept",
            Self::Given { .. } => "Given(***)",
        })
    }
}

/// What goes into a backup. The two choices do not depend on each other.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackupOptions {
    /// Passwords, sign-ins, SSH keys and kept vault passwords too. Without
    /// them the file names each one that will be asked for.
    pub include_secrets: bool,
    /// How the file is protected.
    pub passphrase: BackupPassphrase,
}

/// What sort of secret will be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupAskedKind {
    /// The password of a connection, or the secret key of a bucket.
    Password,
    /// An SSH private key.
    SshKey,
    /// Signing in to an account again.
    SignIn,
    /// The password of a vault.
    VaultPassword,
    /// The password or link of a web share.
    SharePassword,
    /// The token of a repository.
    Token,
}

impl From<ferry_backup::AskedKind> for BackupAskedKind {
    fn from(kind: ferry_backup::AskedKind) -> Self {
        use ferry_backup::AskedKind as File;
        match kind {
            File::Password => Self::Password,
            File::SshKey => Self::SshKey,
            File::SignIn => Self::SignIn,
            File::VaultPassword => Self::VaultPassword,
            File::SharePassword => Self::SharePassword,
            File::Token => Self::Token,
        }
    }
}

/// A secret that is not in a backup and will be asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupAsked {
    /// What it is.
    pub kind: BackupAskedKind,
    /// What it is for, by the name the person gave it.
    pub name: String,
}

fn asked_for(setup: &Setup) -> Vec<BackupAsked> {
    setup
        .asked_for()
        .into_iter()
        .map(|asked| BackupAsked {
            kind: asked.kind.into(),
            name: asked.name,
        })
        .collect()
}

/// A backup that was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupWritten {
    /// The file.
    pub path: String,
    /// Its size.
    pub bytes: u64,
    /// Whether it has a passphrase.
    pub encrypted: bool,
    /// Whether secrets were to be in it.
    pub with_secrets: bool,
    /// How many items it holds, settings and client IDs among them.
    pub items: u32,
    /// What is not in it and will be asked for. With secrets in it that is
    /// what Ferry does not have: the password of a vault that is not kept,
    /// or one the secret store would not give out.
    pub asked_for: Vec<BackupAsked>,
    /// What was backed up, as [`BackupStatus::fingerprint`] has it: for
    /// [`Core::note_backup_made`], once the copy is where it belongs.
    pub fingerprint: String,
}

/// What an item of a backup is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupItemKind {
    /// A Google client ID. Its name is the kind of device it is for:
    /// `ios`, `android` or `computer`.
    GoogleClientId,
    /// An account with Google or GitHub.
    Account,
    /// A connection.
    Connection,
    /// A location.
    Location,
    /// A vault.
    Vault,
    /// A sync.
    Sync,
    /// A favorite.
    Favorite,
    /// A web share.
    Share,
    /// A repository, to be cloned again.
    Repository,
    /// A setting. Its name is its key.
    Setting,
}

/// How an item of a backup stands to what is here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupStanding {
    /// It is not here.
    New,
    /// It is here already, and stays as it is.
    Here,
    /// A setting or client ID that has another value here. Choosing it
    /// replaces that value.
    Different,
    /// It cannot be brought back.
    Unusable {
        /// Why, as a code.
        code: String,
    },
}

/// One thing in a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupItem {
    /// What it is called in [`BackupFile::restore`].
    pub key: String,
    /// What it is.
    pub kind: BackupItemKind,
    /// Its name.
    pub name: String,
    /// More about it: the address of a server, the folders of a sync, the
    /// value of a setting.
    pub detail: Option<String>,
    /// How it stands to what is here.
    pub standing: BackupStanding,
    /// Whether to have it chosen to begin with: everything that is new.
    pub suggested: bool,
    /// The name it gets when it is brought back, when its own is taken by
    /// something else here.
    pub new_name: Option<String>,
    /// The keys of what it cannot do without. They come with it, chosen or
    /// not.
    pub needs: Vec<String>,
    /// What will be asked for once it is here.
    pub asks: Option<BackupAskedKind>,
    /// A device folder, which must be picked again on this device.
    pub must_be_picked: bool,
}

/// What a backup holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupContents {
    /// When it was made, in Unix milliseconds.
    pub made_ms: i64,
    /// What the device it is from is called, if it had a name.
    pub made_on: Option<String>,
    /// The version of Ferry that made it.
    pub made_with: String,
    /// Whether it has a passphrase.
    pub encrypted: bool,
    /// Whether secrets were to be in it.
    pub with_secrets: bool,
    /// Everything in it, in the order to show it.
    pub items: Vec<BackupItem>,
}

/// What was brought back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupRestored {
    /// The keys of everything that was added or, for a setting, changed.
    pub added: Vec<String>,
    /// The device folders that wait to be picked
    /// ([`Core::pick_location_folder`]).
    pub to_pick: Vec<LocationRecord>,
    /// What will be asked for.
    pub asked_for: Vec<BackupAsked>,
    /// The syncs that came in. Each is switched off.
    pub sync_ids: Vec<i64>,
}

/// A repository from a backup that was not cloned here yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RestoredRepository {
    /// Names it in later calls.
    pub id: String,
    /// The name of its folder.
    pub name: String,
    /// Its address.
    pub address: String,
    /// The branch that was checked out.
    pub branch: String,
    /// The account it signs in with.
    pub account_id: Option<i64>,
    /// Whose token it signs in with.
    pub user_name: Option<String>,
    /// Whether that token came with it. Without it, clone it with
    /// [`Core::clone_repo`] and the token the person types.
    pub has_token: bool,
}

/// How the copies made by themselves stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct BackupStatus {
    /// Stands for everything a backup would hold now. It changes when
    /// that does, and with nothing else: not with a run, a token that was
    /// renewed, or the time.
    pub fingerprint: String,
    /// Whether there is anything the last copy does not have.
    pub changed: bool,
    /// Whether a copy should be made now: something changed, and the last
    /// copy is a day old or there is none.
    pub due: bool,
    /// When the last copy was made, in Unix milliseconds.
    pub last_ms: Option<i64>,
    /// When a copy last failed, if none was made since.
    pub failed_ms: Option<i64>,
    /// Why, as a code.
    pub failed_code: Option<String>,
}

fn read_error(error: &ReadError) -> FerryError {
    let (kind, code) = match error {
        ReadError::TooLarge => (ErrorKind::Unsupported, "backup.too-large"),
        ReadError::PassphraseNeeded => (ErrorKind::Locked, "backup.passphrase.needed"),
        ReadError::PassphraseWrong => (ErrorKind::Auth, "backup.passphrase.wrong"),
        ReadError::TooCostly => (ErrorKind::Unsupported, "backup.passphrase.too-costly"),
        ReadError::TooNew { .. } => (ErrorKind::Unsupported, "backup.too-new"),
        ReadError::Damaged(_) => (ErrorKind::Corrupt, "backup.damaged"),
        _ => (ErrorKind::Unsupported, "backup.not-a-backup"),
    };
    FerryError::new(kind, code)
        .with_retryable(false)
        .with_message(error)
}

fn write_error(error: &WriteError) -> FerryError {
    match error {
        WriteError::EmptyPassphrase => empty_passphrase(),
        WriteError::TooLarge => FerryError::new(ErrorKind::Unsupported, "backup.too-large"),
        _ => FerryError::internal("backup.unreadable", error),
    }
    .with_retryable(false)
    .with_message(error)
}

fn empty_passphrase() -> FerryError {
    FerryError::new(ErrorKind::Unsupported, "backup.passphrase.empty")
        .with_message("the passphrase is empty")
}

/// Puts a file in its place whole: under another name beside it first, for
/// nobody else to read, and then moved.
fn put_file(path: &Path, bytes: &[u8]) -> Result<(), FerryError> {
    use std::io::Write;

    let failed = |error: &std::io::Error| FerryError::from_io("backup.write", path, error);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(
            FerryError::new(ErrorKind::Unsupported, "backup.path").with_message("no file is named")
        );
    };
    if !path.is_absolute() {
        return Err(FerryError::new(ErrorKind::Unsupported, "backup.path")
            .with_path(path.to_string_lossy())
            .with_message("a backup is written to a full path"));
    }
    let mut mark = [0_u8; 8];
    getrandom::fill(&mut mark).map_err(|error| FerryError::internal("backup.random", error))?;
    let mut beside = std::ffi::OsString::from(".");
    beside.push(name);
    beside.push(format!(".{:016x}.part", u64::from_ne_bytes(mark)));
    let beside = folder.join(beside);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = (|| {
        let mut file = options.open(&beside)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&beside, path)
    })();
    written.map_err(|error| {
        let _ = std::fs::remove_file(&beside);
        failed(&error)
    })
}

/// Reads a file that may be anything, up to the size a backup can have.
fn take_file(path: &Path) -> Result<Zeroizing<Vec<u8>>, FerryError> {
    use std::io::Read;

    let failed = |error: std::io::Error| FerryError::from_io("backup.read", path, &error);
    let found = std::fs::metadata(path).map_err(failed)?;
    if !found.is_file() {
        // A pipe would be waited for.
        return Err(read_error(&ReadError::NotABackup));
    }
    if found.len() > ferry_backup::MAX_BYTES as u64 {
        return Err(read_error(&ReadError::TooLarge));
    }
    let size = usize::try_from(found.len()).unwrap_or(0);
    let mut bytes = Zeroizing::new(Vec::with_capacity(size + 1));
    std::fs::File::open(path)
        .map_err(failed)?
        .take(ferry_backup::MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok(bytes)
}

impl Shared {
    async fn write_backup(
        &self,
        destination: String,
        options: BackupOptions,
        setup_file: Option<String>,
        cost: Cost,
    ) -> Result<BackupWritten, FerryError> {
        self.ensure_running()?;
        let passphrase = match options.passphrase {
            BackupPassphrase::None => None,
            BackupPassphrase::Given { passphrase } => {
                self.log.scrubber.remember(&passphrase);
                Some(Zeroizing::new(passphrase))
            }
            BackupPassphrase::Kept => Some(self.kept_passphrase().await?.ok_or_else(|| {
                FerryError::new(ErrorKind::Locked, "backup.passphrase.none-kept")
                    .with_message("no passphrase is kept for backups")
            })?),
        };
        if passphrase.as_ref().is_some_and(|text| text.is_empty()) {
            return Err(empty_passphrase());
        }
        // Taken before the secrets are read: a change in between makes the
        // next copy due, and not the other way round.
        let fingerprint = self.backup_fingerprint()?;
        let mut setup = self.gather(options.include_secrets).await?;
        if setup_file.is_some() {
            // A computer never locks a vault for idleness (SPEC §28.5). On a
            // phone the same value would take a protection away.
            setup.settings.remove(keys::VAULT_LOCK_AFTER_SECS.key());
        }
        setup.setup_file = setup_file;
        let (encrypted, items) = (passphrase.is_some(), count(&setup));
        let asked_for = asked_for(&setup);
        let path = destination.clone();
        let bytes = joined(
            tokio::task::spawn_blocking(move || {
                let passphrase = passphrase.as_ref().map(|text| text.as_str());
                let bytes = ferry_backup::write(&setup, passphrase, cost)
                    .map_err(|error| write_error(&error))?;
                put_file(Path::new(&path), &bytes)?;
                Ok(bytes.len())
            })
            .await,
        )?;
        crate::log::info(
            self,
            "backup",
            &format!(
                "written: {items} items, {bytes} bytes, encrypted {encrypted}, secrets {}, {} asked for",
                options.include_secrets,
                asked_for.len()
            ),
        );
        Ok(BackupWritten {
            path: destination,
            bytes: bytes as u64,
            encrypted,
            with_secrets: options.include_secrets,
            items,
            asked_for,
            fingerprint,
        })
    }

    async fn open_backup(
        &self,
        path: String,
        passphrase: Option<String>,
    ) -> Result<Arc<BackupFile>, FerryError> {
        self.ensure_running()?;
        let given = passphrase
            .filter(|text| !text.is_empty())
            .map(Zeroizing::new);
        if let Some(given) = &given {
            self.log.scrubber.remember(given);
        }
        let bytes = joined(tokio::task::spawn_blocking(move || take_file(Path::new(&path))).await)?;
        // One of this device's own copies opens without a question.
        let tried_kept = given.is_none() && ferry_backup::is_encrypted(&bytes);
        let passphrase = match given {
            None if tried_kept => self.kept_passphrase().await.ok().flatten(),
            given => given,
        };
        let opened = joined(
            tokio::task::spawn_blocking(move || {
                let passphrase = passphrase.as_ref().map(|text| text.as_str());
                Ok(ferry_backup::read(&bytes, passphrase))
            })
            .await,
        )?;
        let opened = opened.map_err(|error| match error {
            // Nobody typed the one that is wrong.
            ReadError::PassphraseWrong if tried_kept => read_error(&ReadError::PassphraseNeeded),
            error => read_error(&error),
        })?;
        // What is in it must not get into the log either.
        opened
            .setup
            .secrets(|secret| self.log.scrubber.remember(secret));
        Ok(Arc::new(BackupFile {
            shared: self.this.clone(),
            setup: opened.setup,
            encrypted: opened.encrypted,
        }))
    }
}

/// How many items a person would count.
fn count(setup: &Setup) -> u32 {
    let places = setup
        .locations
        .iter()
        .filter(|location| look::is_shown(location))
        .count();
    let all = setup.google_client_ids.len()
        + setup.settings.len()
        + setup.accounts.len()
        + setup.connections.len()
        + places
        + setup.vaults.len()
        + setup.syncs.len()
        + setup.favorites.len()
        + setup.shares.len()
        + setup.repositories.len();
    u32::try_from(all).unwrap_or(u32::MAX)
}

/// A backup file that was read, and decrypted if it had to be. It holds
/// its secrets in memory until the app lets go of it.
#[derive(Debug, uniffi::Object)]
pub struct BackupFile {
    shared: Weak<Shared>,
    setup: Setup,
    encrypted: bool,
}

impl BackupFile {
    fn shared(&self) -> Result<Arc<Shared>, FerryError> {
        let shared = self
            .shared
            .upgrade()
            .ok_or_else(|| FerryError::internal("core.stopped", "the core has stopped"))?;
        shared.ensure_running()?;
        Ok(shared)
    }
}

/// For a computer, which has a setup file beside the database. No app calls
/// these.
impl BackupFile {
    /// The setup file of the computer the backup is from, if it is from one.
    #[must_use]
    pub fn setup_file(&self) -> Option<&str> {
        self.setup.setup_file.as_deref()
    }

    /// The connections, locations and vaults of the file that are here, each
    /// with the name it has in the file and its ID here. Here it may have
    /// another name.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn places_here(
        self: Arc<Self>,
    ) -> Result<Vec<(BackupItemKind, String, i64)>, FerryError> {
        runtime::run(async move {
            let look = self.shared()?.look_at(&self.setup)?;
            let known = |found: Option<&look::Found>| match found {
                Some(look::Found::Here(id)) => Some(*id),
                _ => None,
            };
            let mut places = Vec::new();
            for item in &self.setup.connections {
                if let Some(id) = known(look.connections.get(&item.id)) {
                    places.push((BackupItemKind::Connection, item.name.clone(), id));
                }
            }
            for item in self
                .setup
                .locations
                .iter()
                .filter(|item| look::is_shown(item))
            {
                if let Some(id) = known(look.locations.get(&item.id)) {
                    places.push((BackupItemKind::Location, item.name.clone(), id));
                }
            }
            for item in &self.setup.vaults {
                if let Some(id) = known(look.vaults.get(&item.id)) {
                    places.push((BackupItemKind::Vault, item.name.clone(), id));
                }
            }
            Ok(places)
        })
        .await
    }
}

impl Core {
    /// As [`write_backup`](Self::write_backup), for a computer: its setup
    /// file goes along. No app calls this.
    ///
    /// # Errors
    ///
    /// As [`write_backup`](Self::write_backup).
    pub async fn write_backup_of_computer(
        &self,
        destination: String,
        options: BackupOptions,
        setup_file: String,
    ) -> Result<BackupWritten, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .write_backup(destination, options, Some(setup_file), Cost::USUAL)
                .await
        })
        .await
    }
}

#[uniffi::export]
impl BackupFile {
    /// What the file holds, and how each item stands to what is here now.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn contents(self: Arc<Self>) -> Result<BackupContents, FerryError> {
        runtime::run(async move {
            let shared = self.shared()?;
            let look = shared.look_at(&self.setup)?;
            Ok(BackupContents {
                made_ms: self.setup.made_at_ms,
                made_on: self.setup.made_by.device_name.clone(),
                made_with: self.setup.made_by.version.clone(),
                encrypted: self.encrypted,
                with_secrets: self.setup.with_secrets,
                items: look.items,
            })
        })
        .await
    }

    /// Brings the chosen items back, by their keys, with everything they
    /// need. One that is here already is used as it is. Syncs come in
    /// switched off, and web shares too. Either all of it is there
    /// afterwards or none.
    ///
    /// # Errors
    ///
    /// `NotFound`, code `backup.item.unknown`, for a key that is not one;
    /// `Unsupported`, code `backup.item.unusable`, for an item that cannot
    /// be brought back; what the secret store returns when it does not take
    /// a secret.
    pub async fn restore(self: Arc<Self>, keys: Vec<String>) -> Result<BackupRestored, FerryError> {
        runtime::run(async move {
            let shared = self.shared()?;
            let keys: BTreeSet<String> = keys.into_iter().collect();
            shared.restore_backup(&self.setup, &keys).await
        })
        .await
    }
}

#[uniffi::export]
impl Core {
    /// Writes a backup of the configuration to a file, replacing one that
    /// has this path. The file is there whole or not at all, and only the
    /// person's own account can read it where the system has such a thing.
    ///
    /// A file without a passphrase may have secrets in it: that is the
    /// person's choice, and the screen says what it means.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `backup.path`, when `destination` is not a full
    /// path, and `backup.passphrase.empty`; `Locked`, code
    /// `backup.passphrase.none-kept`; code `backup.write` for the disk;
    /// what the secret store returns when it does not answer. A vault's
    /// password it will not give out is left out and named in
    /// [`BackupWritten::asked_for`].
    pub async fn write_backup(
        &self,
        destination: String,
        options: BackupOptions,
    ) -> Result<BackupWritten, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .write_backup(destination, options, None, Cost::USUAL)
                .await
        })
        .await
    }

    /// Reads a backup file. Nothing is changed: [`BackupFile::contents`]
    /// says what is in it, [`BackupFile::restore`] brings it back.
    ///
    /// Without a passphrase, the one Ferry keeps is tried on a file that
    /// needs one.
    ///
    /// # Errors
    ///
    /// `Locked`, code `backup.passphrase.needed`; `Auth`, code
    /// `backup.passphrase.wrong`; `Unsupported`, codes `backup.too-new`,
    /// `backup.not-a-backup`, `backup.too-large` and
    /// `backup.passphrase.too-costly`; `Corrupt`, code `backup.damaged`;
    /// code `backup.read` for the disk.
    pub async fn open_backup(
        &self,
        path: String,
        passphrase: Option<String>,
    ) -> Result<Arc<BackupFile>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.open_backup(path, passphrase).await }).await
    }

    /// Picks the folder of a device location that came from a backup. Its
    /// syncs can run from then on, and their first run is a first run.
    ///
    /// `create_folder`: make the folder, and those in it that syncs use,
    /// when they are not there.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`, code `location.folder.picked`, for one that
    /// does not wait, and code `sync.overlap` when a sync would
    /// then have one folder inside the other; as
    /// [`add_location`](Self::add_location) for the folder.
    pub async fn pick_location_folder(
        &self,
        id: i64,
        path: String,
        bookmark: Option<Vec<u8>>,
        create_folder: bool,
    ) -> Result<LocationRecord, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared
                .pick_location_folder(id, path, bookmark, create_folder)
                .await
        })
        .await
    }

    /// The repositories from a backup that were not cloned here yet. One is
    /// gone from the list as soon as a repository with its address is here.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn restored_repositories(&self) -> Result<Vec<RestoredRepository>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.restored_repositories().await }).await
    }

    /// Clones one of them, with the sign-in that came with it. As
    /// [`clone_repo`](Self::clone_repo) in every other way.
    ///
    /// # Errors
    ///
    /// From the run: `NotFound`, code `backup.repository.unknown`; as
    /// [`clone_repo`](Self::clone_repo).
    pub fn clone_restored_repository(
        &self,
        id: String,
        location_id: Option<i64>,
        parent_path: String,
    ) -> Result<Arc<RepoCloneRun>, FerryError> {
        self.shared
            .start_restored_clone(id, location_id, parent_path)
    }

    /// Takes one of them off the list, and its token out of the secret
    /// store.
    ///
    /// # Errors
    ///
    /// What the secret store returns.
    pub async fn forget_restored_repository(&self, id: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            shared.forget_restored_repository(&id).await
        })
        .await
    }

    /// Keeps the passphrase for the copies that are made by themselves, in
    /// the secret store. `None` forgets it. It is never given out again.
    ///
    /// # Errors
    ///
    /// `Unsupported`, code `backup.passphrase.empty`; what the secret store
    /// returns.
    pub async fn keep_backup_passphrase(
        &self,
        passphrase: Option<String>,
    ) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.keep_backup_passphrase(passphrase).await }).await
    }

    /// Whether a passphrase is kept.
    ///
    /// # Errors
    ///
    /// What the secret store returns.
    pub async fn has_backup_passphrase(&self) -> Result<bool, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            shared.ensure_running()?;
            Ok(shared.kept_passphrase().await?.is_some())
        })
        .await
    }

    /// Whether a new copy is due, and how the last one went. Cheap: it
    /// reads the definitions and nothing else, no secret among them.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn backup_status(&self) -> Result<BackupStatus, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.backup_status() }).await
    }

    /// Notes that a copy is where it belongs. `fingerprint` is the one of
    /// [`BackupWritten`], so that a change made since counts as one.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn note_backup_made(&self, fingerprint: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.note_backup_made(fingerprint) }).await
    }

    /// Notes that a copy could not be made, and why, as a code.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be written.
    pub async fn note_backup_failed(&self, code: String) -> Result<(), FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.note_backup_failed(code) }).await
    }

    /// What to call a copy made now:
    /// `ferry-backup-anns-iphone-3fa9c1-20270101-091500.json`, with `.age`
    /// behind it when it is encrypted.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn backup_file_name(&self, encrypted: bool) -> Result<String, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move { shared.backup_file_name(encrypted) }).await
    }

    /// Of the names in the folder of the copies, the ones to remove so that
    /// the newest `keep` of this device stay. A copy of another device, and
    /// any other file, is never among them. Ask only once the new copy is
    /// there.
    ///
    /// # Errors
    ///
    /// `Internal` when the database cannot be read.
    pub async fn old_backups(
        &self,
        names: Vec<String>,
        keep: u32,
    ) -> Result<Vec<String>, FerryError> {
        let shared = Arc::clone(&self.shared);
        runtime::run(async move {
            let mark = shared.backup_mark()?;
            Ok(ferry_backup::old_copies(&names, &mark, keep as usize))
        })
        .await
    }
}
