//! A vault as a location that wraps another location (SPEC §10,
//! ARCHITECTURE §6.3).
//!
//! [`VaultStore`] implements [`Store`] over any other store. The engine,
//! the browser and the server use it like any location and never learn
//! that its files are encrypted inside another one.
//!
//! # How a vault is laid out in the store under it
//!
//! ```text
//! vault.cryptomator                      signed settings
//! masterkey.cryptomator                  wrapped keys
//! d/XX/YYYYYYYYYYYYYYYYYYYYYYYYYYYYYY/   one folder's entries (its "storage")
//!     dirid.c9r                          the folder's own ID, encrypted, as a backup
//!     <name>.c9r                         a file
//!     <name>.c9r/dir.c9r                 a folder: holds the ID that leads to its storage
//!     <name>.c9r/symlink.c9r             a link: holds the encrypted target
//!     <hash>.c9s/name.c9s                a long name: the full <name>.c9r
//!     <hash>.c9s/contents.c9r                ...of a file
//!     <hash>.c9s/dir.c9r                     ...of a folder
//!     <hash>.c9s/symlink.c9r                 ...of a link
//! ```
//!
//! # Rules this layer keeps
//!
//! * **Nothing is returned that did not authenticate.** A chunk's bytes
//!   leave only after the whole chunk verified; a name is shown only if it
//!   decrypts for the folder it is in.
//! * **An entry that cannot be read is never reported as absent.** By
//!   default a name that does not decrypt fails the listing as `Corrupt`.
//!   A sync engine that was told "that file is gone" would delete its
//!   other copy. [`Undecryptable::Skip`] exists for browsing.
//! * **A file that cannot be a file is listed as damaged.** Its name
//!   decrypts, so it has a place in the listing; its encrypted form is
//!   too short to hold a header, or ends inside a chunk, so it has no
//!   size and no content. It is an entry of kind `Other` marked
//!   `damaged`: seen, deletable, never read, and never taken by a sync
//!   for a file that was removed. One such file does not make its folder
//!   unlistable.
//! * **A file is under its name only when it is whole.** Where the store
//!   underneath would show a partial file, the encrypted bytes are
//!   written beside the name and renamed into place ([`staging`]).
//! * **Half-made things are invisible.** A node folder with no `dir.c9r`,
//!   `contents.c9r` or `symlink.c9r` in it is what an interrupted create,
//!   rename or delete leaves behind. It is not listed, and a later write
//!   to the same name reuses it. Every multi-step change is ordered so
//!   that the one step which makes it visible comes last, or the one
//!   which hides it first.
//! * **Entries carry cleartext paths, and errors do too.** An encrypted
//!   name never reaches the caller.
//! * **What the format cannot protect is said, not hidden** (SPEC §10.9):
//!   a file cut short exactly at a chunk boundary reads as a shorter file,
//!   and a folder pointer is not sealed.
//! * **Locking drops the keys.** After [`VaultStore::lock`] every call
//!   answers `Locked`, and transfers in flight stop within one chunk.

mod errors;
mod staging;
mod streams;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use ferry_store::{
    Abilities, Ability, Body, ByteRange, ByteStream, Bytes, ChangeCursor, ChangePage, Entry,
    EntryKind, EntryStream, Error, NameRules, Precondition, ProbeReport, RelPath, Result, Store,
    StoreExt as _, StoreId, Thumbnail, Timestamp, Usage, WriteOptions, async_trait, collect_bytes,
    entries_stream, walk_by_listing,
};
use futures_util::{StreamExt as _, stream};
use zeroize::Zeroizing;

use crate::format::{
    CONTENTS_FILE, CreateOptions, DIR_FILE, DIR_ID_BACKUP_FILE, Decryptor, DirId, EncryptedName,
    FormatError, MASTERKEY_FILE_NAME, MAX_DIR_ID_LEN, NAME_FILE, SYMLINK_FILE, StoredName,
    UVF_CONFIG_FILE_NAME, VAULT_CONFIG_FILE_NAME, VaultConfig, VaultCryptor, shorten_name,
};
use errors::{
    already_exists, from_format, from_format_at, is_a_folder, is_a_link, is_already_exists, locked,
    name_too_long, not_a_folder, not_empty, not_found, readdress,
};
use staging::{Own, Scratch, restore, temp_path};
use streams::{LockFlag, ReadPlan, decrypting, encrypting};

/// The longest cleartext name Ferry creates in a vault, in UTF-8 bytes.
///
/// The format itself has no limit, because long names are stored
/// shortened. The official apps mount a vault as a file system, and no
/// mainstream file system holds a longer name, so a longer one written by
/// Ferry would be a file they cannot show.
pub const MAX_NAME_BYTES: u32 = 255;

/// The most bytes read from a root file or a `name.c9s` before deciding
/// it is not one. The real ones are a few hundred bytes.
const MAX_SMALL_FILE: u64 = 16 * 1024;

/// How many entries of one folder are looked into at once while listing.
/// The inner store's own concurrency limit (ARCHITECTURE §6.4) still
/// applies underneath.
const LIST_CONCURRENCY: usize = 8;

/// How long a folder's ID is remembered before its `dir.c9r` is read
/// again. Folder IDs never change; what can change, when another device
/// uses the same vault, is which ID a path leads to. Short, because for
/// that long a path can lead to a folder that was replaced; long enough
/// that walking a tree does not re-read every ancestor for every folder.
/// A miss through a remembered ID is always checked again without the
/// cache before it is believed.
const DIR_CACHE_TTL: Duration = Duration::from_secs(15);

/// What to do with an entry that is in a vault's folder and cannot be
/// read: a name that does not decrypt, a long name without its
/// `name.c9s`. (A file too short to be one is not among them: its name
/// is known, and it is listed as damaged whatever this says.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Undecryptable {
    /// Fail the listing with `Corrupt`. The default, and the only safe
    /// choice for syncing: an entry left out of a listing looks deleted.
    #[default]
    Fail,
    /// Leave the entry out. For browsing a vault that a sync service has
    /// littered with conflict copies.
    Skip,
}

/// How a vault behaves as a store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VaultOptions {
    /// What listing does with an entry it cannot read.
    pub undecryptable: Undecryptable,
}

/// What a location looks like, from its root files alone, before any
/// password is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultKind {
    /// It has a `vault.cryptomator`: a vault of format 8, or one that
    /// will say what it is when unlocked.
    Cryptomator,
    /// It has only a `masterkey.cryptomator`: a vault older than format
    /// 8, which Ferry does not read (SPEC §10.3).
    Legacy,
    /// It has a `vault.uvf`: the newer Unified Vault Format, not in
    /// version 1.0 (SPEC §10.8).
    Uvf,
    /// None of those.
    NotAVault,
}

#[derive(Clone)]
struct Session {
    cryptor: Arc<VaultCryptor>,
    flag: LockFlag,
}

struct CachedDir {
    id: DirId,
    read_at: Instant,
}

struct Shared {
    session: RwLock<Option<Session>>,
    dirs: Mutex<HashMap<RelPath, CachedDir>>,
    last_used: Mutex<Instant>,
    options: VaultOptions,
}

/// An unlocked (or since locked) Cryptomator vault over another store.
///
/// Cloning gives a second handle on the same vault: locking one locks
/// both.
#[derive(Clone)]
pub struct VaultStore {
    inner: Arc<dyn Store>,
    shared: Arc<Shared>,
}

impl fmt::Debug for VaultStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultStore")
            .field("inner", &self.inner)
            .field("locked", &self.is_locked())
            .finish_non_exhaustive()
    }
}

/// Where one cleartext name lives in the inner store.
#[derive(Clone, Debug)]
struct Node {
    /// `<storage of the parent>/<stored name>`.
    path: RelPath,
    name: EncryptedName,
}

impl Node {
    fn child(&self, file: &str) -> Result<RelPath> {
        self.path.join(file)
    }

    fn is_shortened(&self) -> bool {
        self.name.is_shortened()
    }
}

/// What a node turned out to be.
#[derive(Debug)]
enum Found {
    File {
        content: RelPath,
        inner: Entry,
    },
    Folder {
        id: DirId,
        modified: Option<Timestamp>,
    },
    Link {
        target: RelPath,
        inner: Entry,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Payload {
    File,
    Folder,
    Link,
}

fn ignore_not_found(result: Result<()>) -> Result<()> {
    match result {
        Err(error) if error.is_not_found() => Ok(()),
        other => other,
    }
}

fn internal_join(error: impl fmt::Display) -> Error {
    Error::internal(format!("the key derivation task did not finish: {error}"))
}

impl VaultStore {
    /// Says what kind of location `inner` is, from its root files.
    ///
    /// # Errors
    ///
    /// Whatever the inner store returns when it cannot be reached.
    pub async fn detect(inner: &dyn Store) -> Result<VaultKind> {
        let has = |name: &'static str| async move {
            let path = RelPath::new(name)?;
            Ok::<bool, Error>(inner.try_stat(&path).await?.is_some_and(|e| e.is_file()))
        };
        Ok(if has(VAULT_CONFIG_FILE_NAME).await? {
            VaultKind::Cryptomator
        } else if has(UVF_CONFIG_FILE_NAME).await? {
            VaultKind::Uvf
        } else if has(MASTERKEY_FILE_NAME).await? {
            VaultKind::Legacy
        } else {
            VaultKind::NotAVault
        })
    }

    /// Unlocks the vault at the root of `inner` (SPEC §10.3).
    ///
    /// The password is stretched on a blocking thread, since scrypt is
    /// meant to take a while, so this must be called inside the Tokio
    /// runtime (ARCHITECTURE §4.1).
    ///
    /// # Errors
    ///
    /// * `Auth` when the password is wrong.
    /// * `Unsupported` for a vault older than format 8, a UVF vault, a
    ///   vault managed by Cryptomator Hub, or an unknown cipher choice.
    /// * `NotFound` when the location is not a vault at all.
    /// * `Corrupt` when a root file is damaged or the settings were not
    ///   signed with this vault's keys.
    pub async fn unlock(
        inner: Arc<dyn Store>,
        password: &str,
        options: VaultOptions,
    ) -> Result<Self> {
        let cryptor = Self::unlock_cryptor(&inner, password).await?;
        Ok(Self::assemble(inner, cryptor, options))
    }

    async fn unlock_cryptor(inner: &Arc<dyn Store>, password: &str) -> Result<VaultCryptor> {
        let config_path = RelPath::new(VAULT_CONFIG_FILE_NAME)?;
        let config = match read_small(inner.as_ref(), &config_path, MAX_SMALL_FILE).await {
            Ok(bytes) => bytes,
            Err(error) if error.is_not_found() => {
                return Err(match Self::detect(inner.as_ref()).await? {
                    VaultKind::Uvf => Error::unsupported(
                        "this vault uses the Unified Vault Format, which Ferry does not read yet",
                    ),
                    VaultKind::Legacy => Error::unsupported(
                        "this vault uses a format older than 8; open it once in Cryptomator to migrate it",
                    ),
                    _ => Error::not_found(
                        "this location is not a Cryptomator vault: it has no vault.cryptomator",
                    ),
                });
            }
            Err(error) => return Err(error),
        };
        // Say "Hub" or "unknown key" before asking the store for a master
        // key file that such a vault does not have.
        VaultConfig::peek(&config)
            .and_then(|peeked| peeked.require_masterkey_file())
            .map_err(|e| from_format(&e))?;
        let masterkey_path = RelPath::new(MASTERKEY_FILE_NAME)?;
        let masterkey = match read_small(inner.as_ref(), &masterkey_path, MAX_SMALL_FILE).await {
            Ok(bytes) => bytes,
            Err(error) if error.is_not_found() => {
                return Err(Error::corrupt("the vault has no masterkey.cryptomator"));
            }
            Err(error) => return Err(error),
        };
        let password = Zeroizing::new(password.to_owned());
        tokio::task::spawn_blocking(move || VaultCryptor::unlock(&config, &masterkey, &password))
            .await
            .map_err(internal_join)?
            .map_err(|e| from_format(&e))
    }

    /// Makes a new, empty vault at the root of `inner` and returns it
    /// unlocked (SPEC §10.7).
    ///
    /// `vault.cryptomator` is written last: until it exists the location
    /// is not a vault, so an interrupted create leaves nothing that looks
    /// like one.
    ///
    /// # Errors
    ///
    /// `Conflict`/`AlreadyExists` when the location already holds a
    /// vault's files; otherwise whatever the inner store returns.
    pub async fn create(
        inner: Arc<dyn Store>,
        password: &str,
        create: CreateOptions,
        options: VaultOptions,
    ) -> Result<Self> {
        for name in [
            VAULT_CONFIG_FILE_NAME,
            MASTERKEY_FILE_NAME,
            UVF_CONFIG_FILE_NAME,
        ] {
            let path = RelPath::new(name)?;
            if inner.try_stat(&path).await?.is_some() {
                return Err(Error::conflict("this location already holds a vault")
                    .with_reason(ferry_store::Reason::AlreadyExists)
                    .with_path(&path));
            }
        }
        let password = Zeroizing::new(password.to_owned());
        let new = tokio::task::spawn_blocking(move || VaultCryptor::create(&password, create))
            .await
            .map_err(internal_join)?
            .map_err(|e| from_format(&e))?;

        let if_absent = if inner.abilities().has(Ability::WriteIfAbsent) {
            WriteOptions::new().if_absent()
        } else {
            WriteOptions::new()
        };
        inner
            .write(
                &RelPath::new(MASTERKEY_FILE_NAME)?,
                Body::from_bytes(new.masterkey.into_bytes()),
                if_absent.clone(),
            )
            .await?;
        let root = DirId::root();
        let storage = RelPath::new(new.cryptor.dir_path(&root).map_err(|e| from_format(&e))?)?;
        inner.create_dir(&storage).await?;
        let backup = new
            .cryptor
            .encrypt_dir_id_backup(&root)
            .map_err(|e| from_format(&e))?;
        inner
            .write_bytes(&storage.join(DIR_ID_BACKUP_FILE)?, Bytes::from(backup))
            .await?;
        inner
            .write(
                &RelPath::new(VAULT_CONFIG_FILE_NAME)?,
                Body::from_bytes(new.vault_config.into_bytes()),
                if_absent,
            )
            .await?;
        Ok(Self::assemble(inner, new.cryptor, options))
    }

    fn assemble(inner: Arc<dyn Store>, cryptor: VaultCryptor, options: VaultOptions) -> Self {
        let session = Session {
            cryptor: Arc::new(cryptor),
            flag: Arc::new(AtomicBool::new(false)),
        };
        Self {
            inner,
            shared: Arc::new(Shared {
                session: RwLock::new(Some(session)),
                dirs: Mutex::new(HashMap::new()),
                last_used: Mutex::new(Instant::now()),
                options,
            }),
        }
    }

    /// Locks the vault: drops its keys (SPEC §10.5).
    ///
    /// Every later call answers `Locked`. A read or write in flight ends
    /// with `Locked` at its next chunk and releases its copy of the keys,
    /// which are wiped when the last copy goes.
    pub fn lock(&self) {
        let taken = self
            .shared
            .session
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(session) = taken {
            session.flag.store(true, Ordering::Release);
        }
        self.shared
            .dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Whether this handle leaves entries it cannot read out of its
    /// listings ([`Undecryptable::Skip`]). Fixed when the vault was
    /// unlocked, and the same for every clone. No sync runs through such
    /// a handle (SPEC §10.4): [`Store::abilities`] says so to the engine
    /// as [`Abilities::partial_listings`].
    #[must_use]
    pub fn skips_unreadable(&self) -> bool {
        self.shared.options.undecryptable == Undecryptable::Skip
    }

    /// Whether the vault is locked.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        self.shared
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    /// Unlocks this same handle again after [`lock`](Self::lock), so that
    /// whoever holds it (a sync, an open browser) carries on.
    ///
    /// # Errors
    ///
    /// As [`unlock`](Self::unlock).
    pub async fn unlock_again(&self, password: &str) -> Result<()> {
        let cryptor = Self::unlock_cryptor(&self.inner, password).await?;
        let session = Session {
            cryptor: Arc::new(cryptor),
            flag: Arc::new(AtomicBool::new(false)),
        };
        let previous = self
            .shared
            .session
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(session);
        if let Some(previous) = previous {
            previous.flag.store(true, Ordering::Release);
        }
        self.touch();
        Ok(())
    }

    /// How long since the vault was last used. The owner of the vault
    /// locks it when this passes the user's setting (SPEC §10.5: ten
    /// minutes by default).
    #[must_use]
    pub fn idle_for(&self) -> Duration {
        self.shared
            .last_used
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .elapsed()
    }

    /// The vault's verified settings, while it is unlocked.
    ///
    /// # Errors
    ///
    /// `Locked`.
    pub fn config(&self) -> Result<VaultConfig> {
        // Not through `session()`: looking at a vault's settings is not
        // using it. A screen that shows a vault's status asks for this as
        // often as it likes, and the vault must still lock for idleness
        // under it (SPEC §10.5).
        let session = self
            .shared
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(locked)?;
        Ok(session.cryptor.config().clone())
    }

    /// The store this vault's encrypted files are in.
    #[must_use]
    pub fn inner(&self) -> &Arc<dyn Store> {
        &self.inner
    }

    /// Reads where a link points. Ferry lists links and never follows
    /// them (SPEC §10.4); this is for showing the target.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict` when the path is not a link; `Corrupt` when
    /// the target does not decrypt.
    pub async fn read_link(&self, path: &RelPath) -> Result<String> {
        let session = self.session()?;
        let (_, found) = self.find(&session, path).await?;
        let Found::Link { target, .. } = found else {
            return Err(
                Error::conflict("a link was needed and something else is there").with_path(path),
            );
        };
        let encrypted = read_small(self.inner.as_ref(), &target, MAX_SMALL_FILE)
            .await
            .map_err(|e| readdress(e, path))?;
        let clear = session
            .cryptor
            .decrypt_content(&encrypted)
            .map_err(|e| from_format_at(&e, path))?;
        String::from_utf8(clear)
            .map_err(|_| Error::corrupt("a link's target is not UTF-8").with_path(path))
    }

    /// Creates a link. Ferry itself never needs one; this exists so that
    /// test vaults can hold everything the format describes.
    ///
    /// # Errors
    ///
    /// `Conflict`/`AlreadyExists` when the path is taken.
    pub async fn create_link(&self, path: &RelPath, target: &str) -> Result<()> {
        let session = self.session()?;
        let (parent, name) = split(path)?;
        let parent_id = self.ensure_dir(&session, &parent).await?;
        let node = self.new_node(&session, &parent_id, name, path)?;
        if self
            .lookup(&session, &node, None)
            .await
            .map_err(|e| readdress(e, path))?
            .is_some()
        {
            return Err(already_exists(path));
        }
        self.prepare_node(&node, path, Payload::Link).await?;
        let encrypted = session
            .cryptor
            .encrypt_content(target.as_bytes())
            .map_err(|e| from_format_at(&e, path))?;
        self.write_content(
            &node.child(SYMLINK_FILE)?,
            path,
            Body::from_bytes(encrypted),
            WriteOptions::new(),
        )
        .await?;
        Ok(())
    }

    // ---- sessions and the folder cache ---------------------------------

    fn session(&self) -> Result<Session> {
        let session = self
            .shared
            .session
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(locked)?;
        self.touch();
        Ok(session)
    }

    fn touch(&self) {
        *self
            .shared
            .last_used
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn cached(&self, path: &RelPath) -> Option<DirId> {
        let mut dirs = self
            .shared
            .dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match dirs.get(path) {
            Some(hit) if hit.read_at.elapsed() < DIR_CACHE_TTL => Some(hit.id.clone()),
            Some(_) => {
                dirs.remove(path);
                None
            }
            None => None,
        }
    }

    fn remember(&self, path: &RelPath, id: &DirId) {
        self.shared
            .dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                path.clone(),
                CachedDir {
                    id: id.clone(),
                    read_at: Instant::now(),
                },
            );
    }

    /// Forgets a path's folder and every folder above it.
    fn forget_chain(&self, path: &RelPath) {
        self.shared
            .dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|cached, _| !path.starts_with(cached));
    }

    /// Forgets a folder and everything below it.
    fn forget(&self, path: &RelPath) {
        self.shared
            .dirs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|cached, _| !cached.starts_with(path));
    }

    // ---- finding things ------------------------------------------------

    fn storage(session: &Session, id: &DirId) -> Result<RelPath> {
        RelPath::new(session.cryptor.dir_path(id).map_err(|e| from_format(&e))?)
    }

    fn node(session: &Session, parent: &DirId, name: &str, clear: &RelPath) -> Result<Node> {
        let name = session
            .cryptor
            .encrypt_name(parent, name)
            .map_err(|e| from_format_at(&e, clear))?;
        let path = Self::storage(session, parent)?.join(name.stored())?;
        Ok(Node { path, name })
    }

    /// As [`node`](Self::node), for a name about to be created.
    fn new_node(
        &self,
        session: &Session,
        parent: &DirId,
        name: &str,
        clear: &RelPath,
    ) -> Result<Node> {
        if name.len() > MAX_NAME_BYTES as usize {
            return Err(name_too_long(clear));
        }
        Self::node(session, parent, name, clear)
    }

    /// What is at a node, if anything. `known` is the inner entry of the
    /// node itself when a listing already supplied it.
    async fn lookup(
        &self,
        session: &Session,
        node: &Node,
        known: Option<&Entry>,
    ) -> Result<Option<Found>> {
        check_lock(&session.flag)?;
        if node.is_shortened() {
            return self.look_inside(node).await;
        }
        let entry = match known {
            Some(entry) => entry.clone(),
            None => match self.inner.try_stat(&node.path).await? {
                Some(entry) => entry,
                None => return Ok(None),
            },
        };
        match entry.kind {
            EntryKind::File => Ok(Some(Found::File {
                content: node.path.clone(),
                inner: entry,
            })),
            EntryKind::Folder => {
                // Nearly always a folder, so read its ID straight away
                // instead of listing first.
                let dir_file = node.child(DIR_FILE)?;
                match read_small(self.inner.as_ref(), &dir_file, MAX_DIR_ID_LEN as u64 + 1).await {
                    Ok(bytes) => {
                        let id = DirId::from_dir_file(&bytes).map_err(|e| from_format(&e))?;
                        Ok(Some(Found::Folder {
                            id,
                            modified: entry.modified,
                        }))
                    }
                    Err(error) if error.is_not_found() => {
                        let target = node.child(SYMLINK_FILE)?;
                        Ok(match self.inner.try_stat(&target).await? {
                            Some(inner) if inner.is_file() => Some(Found::Link { target, inner }),
                            _ => None,
                        })
                    }
                    Err(error) => Err(error),
                }
            }
            // A link or a special file in the inner store is not part of
            // the vault.
            _ => Ok(None),
        }
    }

    /// Classifies a node that is a folder holding marker files.
    async fn look_inside(&self, node: &Node) -> Result<Option<Found>> {
        let inside = match self.inner.list_all(&node.path).await {
            Ok(entries) => entries,
            Err(error) if error.is_not_found() => return Ok(None),
            Err(error) if error.reason() == Some(ferry_store::Reason::NotAFolder) => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let file = |name: &str| {
            inside
                .iter()
                .find(|entry| entry.name() == name && entry.is_file())
        };
        // What an interrupted write of this entry left ([`staging`]): a
        // replaced file whose replacement arrived, a temporary file a
        // day old. Best effort, as in a folder's own listing.
        for entry in inside.iter().filter(|entry| entry.is_file()) {
            let spent = match Own::classify(entry.name()) {
                Some(Own::Backup { original }) => file(original).is_some(),
                Some(own) => own.is_stale(),
                None => false,
            };
            if spent {
                let _ = self.inner.delete(&entry.path).await;
            }
        }
        if file(DIR_FILE).is_some() {
            let dir_file = node.child(DIR_FILE)?;
            let bytes =
                read_small(self.inner.as_ref(), &dir_file, MAX_DIR_ID_LEN as u64 + 1).await?;
            let id = DirId::from_dir_file(&bytes).map_err(|e| from_format(&e))?;
            return Ok(Some(Found::Folder { id, modified: None }));
        }
        if let Some(inner) = file(CONTENTS_FILE) {
            return Ok(Some(Found::File {
                content: inner.path.clone(),
                inner: inner.clone(),
            }));
        }
        if let Some(inner) = file(SYMLINK_FILE) {
            return Ok(Some(Found::Link {
                target: inner.path.clone(),
                inner: inner.clone(),
            }));
        }
        // A replacement of the content that was killed between its two
        // renames: the old content is aside and is put back.
        let aside = inside.iter().find(|entry| {
            entry.is_file()
                && Own::classify(entry.name())
                    == Some(Own::Backup {
                        original: CONTENTS_FILE,
                    })
        });
        if let Some(aside) = aside {
            let content = node.child(CONTENTS_FILE)?;
            restore(self.inner.as_ref(), &aside.path, &content).await;
            if let Some(inner) = self.inner.try_stat(&content).await?
                && inner.is_file()
            {
                return Ok(Some(Found::File { content, inner }));
            }
        }
        Ok(None)
    }

    /// The ID of the folder at a cleartext path, for tests. The store
    /// itself uses the two functions below, which also say whether the
    /// answer came from memory.
    #[cfg(test)]
    async fn resolve_dir(&self, session: &Session, path: &RelPath) -> Result<DirId> {
        match self.resolve_once(session, path).await {
            (Err(error), true) if error.is_not_found() => {
                self.forget_chain(path);
                self.resolve_once(session, path).await.0
            }
            (result, _) => result,
        }
    }

    /// The ID of the folder at a cleartext path, and whether any part of
    /// the answer came from memory.
    ///
    /// "Not there" is only believed when it was read from the store just
    /// now: callers look again from the root after a miss that was
    /// reached through a remembered ID.
    async fn resolve_once(&self, session: &Session, path: &RelPath) -> (Result<DirId>, bool) {
        let mut remembered = false;
        let result = self.resolve_steps(session, path, &mut remembered).await;
        (result, remembered)
    }

    async fn resolve_steps(
        &self,
        session: &Session,
        path: &RelPath,
        remembered: &mut bool,
    ) -> Result<DirId> {
        let mut id = DirId::root();
        let mut current = RelPath::root();
        for segment in path.segments() {
            let next = current.join(segment)?;
            if let Some(hit) = self.cached(&next) {
                *remembered = true;
                id = hit;
            } else {
                let node = Self::node(session, &id, segment, &next)?;
                match self
                    .lookup(session, &node, None)
                    .await
                    .map_err(|e| readdress(e, &next))?
                {
                    Some(Found::Folder { id: child, .. }) => {
                        self.remember(&next, &child);
                        id = child;
                    }
                    Some(_) => return Err(not_a_folder(&next)),
                    None => return Err(not_found(&next)),
                }
            }
            current = next;
        }
        Ok(id)
    }

    /// The node at a cleartext path and what is there.
    async fn find(&self, session: &Session, path: &RelPath) -> Result<(Node, Found)> {
        match self.find_once(session, path).await {
            (Err(error), true) if error.is_not_found() => {
                self.forget_chain(path);
                self.find_once(session, path).await.0
            }
            (result, _) => result,
        }
    }

    async fn find_once(&self, session: &Session, path: &RelPath) -> (Result<(Node, Found)>, bool) {
        let mut remembered = false;
        let result = self.find_steps(session, path, &mut remembered).await;
        (result, remembered)
    }

    async fn find_steps(
        &self,
        session: &Session,
        path: &RelPath,
        remembered: &mut bool,
    ) -> Result<(Node, Found)> {
        let (parent, name) = split(path)?;
        // A missing parent, or a file where a parent should be, both mean
        // that nothing is at `path`, and the error names `path` itself.
        let parent_id = self
            .resolve_steps(session, &parent, remembered)
            .await
            .map_err(|e| missing_below(e, path))?;
        let node = Self::node(session, &parent_id, name, path)?;
        match self
            .lookup(session, &node, None)
            .await
            .map_err(|e| readdress(e, path))?
        {
            Some(found) => Ok((node, found)),
            None => Err(not_found(path)),
        }
    }

    // ---- entries -------------------------------------------------------

    fn file_entry(&self, session: &Session, path: &RelPath, inner: &Entry) -> Result<Entry> {
        let encrypted = inner.size.ok_or_else(|| {
            Error::internal("the inner store reported a file without a size").with_path(path)
        })?;
        let Ok(size) = session.cryptor.combo().cleartext_size(encrypted) else {
            // No file of the format has this length: a write that was
            // cut short by something other than Ferry, or a sync service
            // that gave up half-way. The name is known and the content
            // is not (SPEC §10.4, "A file that is not whole").
            return Ok(Entry::new(path.clone(), EntryKind::Other)
                .with_modified(inner.modified)
                .with_store_id(inner.store_id.clone())
                .with_hidden(path.name().starts_with('.'))
                .with_read_only(inner.read_only)
                .with_damaged(true));
        };
        Ok(Entry::file(path.clone(), size)
            .with_modified(inner.modified)
            .with_version(inner.version.clone())
            .with_store_id(inner.store_id.clone())
            .with_hidden(path.name().starts_with('.'))
            .with_read_only(inner.read_only))
    }

    fn entry(&self, session: &Session, path: &RelPath, found: &Found) -> Result<Entry> {
        let hidden = path.name().starts_with('.');
        match found {
            Found::File { inner, .. } => self.file_entry(session, path, inner),
            Found::Folder { id, modified } => {
                self.remember(path, id);
                // A folder's ID is the one thing about it that survives a
                // rename, which is exactly what a stable ID is.
                let stable = self.inner.abilities().has(Ability::StableIds);
                Ok(Entry::folder(path.clone())
                    .with_store_id(stable.then(|| StoreId::new(id.as_str())))
                    .with_modified(*modified)
                    .with_hidden(hidden))
            }
            Found::Link { inner, .. } => Ok(Entry::new(path.clone(), EntryKind::Link)
                .with_modified(inner.modified)
                .with_store_id(inner.store_id.clone())
                .with_hidden(hidden)),
        }
    }

    /// An entry that cannot be read (see [`Undecryptable`]).
    #[allow(clippy::unused_self)]
    fn unreadable(&self, error: &FormatError, dir: &RelPath) -> Result<Option<Entry>> {
        Err(from_format_at(error, dir))
    }

    /// One entry of a folder's storage as a cleartext entry, or `None`
    /// when it is not an entry of the vault. An entry that is damaged in
    /// any way is `Corrupt`, or left out when the vault was opened with
    /// [`Undecryptable::Skip`].
    async fn list_one(
        &self,
        session: &Session,
        parent: &DirId,
        dir: &RelPath,
        inner: Entry,
    ) -> Result<Option<Entry>> {
        match self.list_one_strict(session, parent, dir, inner).await {
            Err(error)
                if error.kind() == ferry_store::ErrorKind::Corrupt
                    && self.shared.options.undecryptable == Undecryptable::Skip =>
            {
                Ok(None)
            }
            other => other,
        }
    }

    async fn list_one_strict(
        &self,
        session: &Session,
        parent: &DirId,
        dir: &RelPath,
        inner: Entry,
    ) -> Result<Option<Entry>> {
        check_lock(&session.flag)?;
        let stored = inner.name().to_owned();
        let (name, node) = match StoredName::classify(&stored) {
            StoredName::Foreign | StoredName::DirIdBackup => return Ok(None),
            StoredName::Regular(stem) => {
                let name = match session.cryptor.decrypt_name(parent, stem) {
                    Ok(name) => name,
                    Err(error) => return self.unreadable(&error, dir),
                };
                let encrypted = EncryptedName {
                    full: stored.clone(),
                    shortened: None,
                };
                (
                    name,
                    Node {
                        path: inner.path.clone(),
                        name: encrypted,
                    },
                )
            }
            StoredName::Shortened => {
                if inner.kind != EntryKind::Folder {
                    return Ok(None);
                }
                let name_file = inner.path.join(NAME_FILE)?;
                let full = match read_small(self.inner.as_ref(), &name_file, MAX_SMALL_FILE).await {
                    Ok(bytes) => bytes,
                    Err(error) if error.is_not_found() => {
                        // Nothing inside is debris; content with no name
                        // is an entry that cannot be read.
                        let empty = self
                            .inner
                            .list_all(&inner.path)
                            .await
                            .map_err(|e| readdress(e, dir))?
                            .is_empty();
                        return if empty {
                            Ok(None)
                        } else {
                            self.unreadable(
                                &FormatError::corrupt_public("a long name's name.c9s is missing"),
                                dir,
                            )
                        };
                    }
                    Err(error) => return Err(readdress(error, dir)),
                };
                let Ok(full) = String::from_utf8(full.to_vec()) else {
                    return self.unreadable(
                        &FormatError::corrupt_public("a long name's name.c9s is not text"),
                        dir,
                    );
                };
                if shorten_name(&full) != stored {
                    return self.unreadable(
                        &FormatError::corrupt_public(
                            "a long name's name.c9s does not belong to its folder",
                        ),
                        dir,
                    );
                }
                let name = match session.cryptor.decrypt_full_name(parent, &full) {
                    Ok(name) => name,
                    Err(error) => return self.unreadable(&error, dir),
                };
                let encrypted = EncryptedName {
                    full,
                    shortened: Some(stored.clone()),
                };
                (
                    name,
                    Node {
                        path: inner.path.clone(),
                        name: encrypted,
                    },
                )
            }
        };
        let path = dir.join(&name)?;
        let known = (!node.is_shortened()).then_some(&inner);
        let Some(found) = self
            .lookup(session, &node, known)
            .await
            .map_err(|e| readdress(e, &path))?
        else {
            return Ok(None);
        };
        // A file too short to be one is listed as damaged: not left
        // out, which would read as deleted, and not an error, which
        // would take the whole folder with it.
        self.entry(session, &path, &found).map(Some)
    }

    /// Deals with what an interrupted write left in a folder's storage
    /// ([`staging`]), given the folder's inner listing, and returns the
    /// listing as it then is.
    ///
    /// * A replaced file still aside, with nothing under its name: it is
    ///   renamed back and listed. Leaving it would list the folder
    ///   without a file that is there.
    /// * A replaced file aside, with its replacement in place: removed.
    /// * A temporary file more than a day old: removed.
    ///
    /// All of it is best effort; a listing is not failed because a
    /// read-only store kept its litter.
    async fn settle_own(&self, mut listed: Vec<Result<Entry>>) -> Vec<Result<Entry>> {
        enum Step {
            Remove(RelPath),
            PutBack(RelPath, RelPath),
        }
        let mut steps = Vec::new();
        for entry in listed.iter().flatten() {
            if !entry.is_file() {
                continue;
            }
            match Own::classify(entry.name()) {
                Some(Own::Backup { original }) => {
                    let taken = listed
                        .iter()
                        .flatten()
                        .any(|other| other.name() == original);
                    if taken {
                        steps.push(Step::Remove(entry.path.clone()));
                    } else if let Ok(content) =
                        entry.path.parent().unwrap_or_default().join(original)
                    {
                        steps.push(Step::PutBack(entry.path.clone(), content));
                    }
                }
                Some(own @ Own::Temp { .. }) if own.is_stale() => {
                    steps.push(Step::Remove(entry.path.clone()));
                }
                _ => {}
            }
        }
        for step in steps {
            match step {
                Step::Remove(path) => {
                    let _ = self.inner.delete(&path).await;
                }
                Step::PutBack(backup, content) => {
                    restore(self.inner.as_ref(), &backup, &content).await;
                    // Whoever put it there, list what is under the name.
                    if let Ok(Some(entry)) = self.inner.try_stat(&content).await
                        && !listed
                            .iter()
                            .flatten()
                            .any(|other| other.path == entry.path)
                    {
                        listed.push(Ok(entry));
                    }
                }
            }
        }
        listed
    }

    /// Writes a file's encrypted bytes at `content`, by way of a name
    /// beside it where the inner store would otherwise show the file
    /// before it is whole ([`staging`]).
    async fn write_content(
        &self,
        content: &RelPath,
        clear: &RelPath,
        encrypted: Body,
        options: WriteOptions,
    ) -> Result<Entry> {
        let abilities = self.inner.abilities();
        let staged = !abilities.has(Ability::AtomicWrites)
            && abilities.has(Ability::Rename)
            // A version to check is checked by the write itself, and a
            // store that has versions has whole writes.
            && !matches!(options.precondition, Precondition::Version(_));
        if !staged {
            return self
                .inner
                .write(content, encrypted, options)
                .await
                .map_err(|e| readdress(e, clear));
        }
        let replace = options.precondition == Precondition::None;
        if !replace
            && self
                .inner
                .exists(content)
                .await
                .map_err(|e| readdress(e, clear))?
        {
            return Err(already_exists(clear));
        }
        let temp = temp_path(content)?;
        let mut scratch = Scratch::new(Arc::clone(&self.inner), temp.clone());
        let mut temp_options = WriteOptions::new();
        if let Some(modified) = options.modified {
            temp_options = temp_options.modified(modified);
        }
        if let Some(size) = options.expected_size {
            temp_options = temp_options.expect_size(size);
        }
        if let Err(error) = self.inner.write(&temp, encrypted, temp_options).await {
            scratch.clean().await;
            return Err(readdress(error, clear));
        }
        match scratch.place(content, replace).await {
            Ok(Some(entry)) => Ok(entry),
            Ok(None) => {
                scratch.clean().await;
                // In the way and not to be replaced: a file when the
                // write was for a new name only, a folder otherwise.
                Err(if replace {
                    is_a_folder(clear)
                } else {
                    already_exists(clear)
                })
            }
            Err(error) => {
                scratch.clean().await;
                Err(readdress(error, clear))
            }
        }
    }

    // ---- making things -------------------------------------------------

    /// Makes sure a node's folder exists and can take `payload`. For a
    /// long name that includes its `name.c9s`.
    async fn prepare_node(&self, node: &Node, clear: &RelPath, payload: Payload) -> Result<()> {
        let inside = match self.inner.list_all(&node.path).await {
            Ok(entries) => entries,
            Err(error) if error.is_not_found() => Vec::new(),
            Err(error) => return Err(readdress(error, clear)),
        };
        let has = |name: &str| inside.iter().any(|entry| entry.name() == name);
        let clash = match payload {
            Payload::File if has(DIR_FILE) => Some(is_a_folder(clear)),
            Payload::File if has(SYMLINK_FILE) => Some(already_exists(clear)),
            Payload::Folder if has(CONTENTS_FILE) || has(SYMLINK_FILE) => Some(not_a_folder(clear)),
            Payload::Link if has(DIR_FILE) || has(CONTENTS_FILE) => Some(already_exists(clear)),
            _ => None,
        };
        if let Some(clash) = clash {
            return Err(clash);
        }
        self.inner
            .create_dir(&node.path)
            .await
            .map_err(|e| readdress(e, clear))?;
        if let Some(full) = node.is_shortened().then_some(&node.name.full)
            && !has(NAME_FILE)
        {
            // Whole or not there: half a name is an entry nobody can
            // read, and its folder then cannot be listed.
            self.write_content(
                &node.child(NAME_FILE)?,
                clear,
                Body::from_bytes(full.clone().into_bytes()),
                WriteOptions::new(),
            )
            .await?;
        }
        Ok(())
    }

    /// The ID of the folder at a cleartext path, creating it and any
    /// missing parents (SPEC §10.4, "Create a folder").
    async fn ensure_dir(&self, session: &Session, path: &RelPath) -> Result<DirId> {
        let mut id = DirId::root();
        let mut current = RelPath::root();
        for segment in path.segments() {
            let next = current.join(segment)?;
            if let Some(hit) = self.cached(&next) {
                id = hit;
            } else {
                let node = Self::node(session, &id, segment, &next)?;
                let child = match self
                    .lookup(session, &node, None)
                    .await
                    .map_err(|e| readdress(e, &next))?
                {
                    Some(Found::Folder { id: child, .. }) => child,
                    Some(_) => return Err(not_a_folder(&next)),
                    None => {
                        if segment.len() > MAX_NAME_BYTES as usize {
                            return Err(name_too_long(&next));
                        }
                        self.create_folder(session, &node, &next).await?
                    }
                };
                self.remember(&next, &child);
                id = child;
            }
            current = next;
        }
        Ok(id)
    }

    /// Creates one folder: a new random ID, its storage with the ID's
    /// backup, and last the pointer that makes it visible.
    async fn create_folder(
        &self,
        session: &Session,
        node: &Node,
        clear: &RelPath,
    ) -> Result<DirId> {
        let id = DirId::generate().map_err(|e| from_format_at(&e, clear))?;
        let storage = Self::storage(session, &id)?;
        let backup = session
            .cryptor
            .encrypt_dir_id_backup(&id)
            .map_err(|e| from_format_at(&e, clear))?;
        let backup_path = storage.join(DIR_ID_BACKUP_FILE)?;
        self.inner
            .create_dir(&storage)
            .await
            .map_err(|e| readdress(e, clear))?;
        self.inner
            .write_bytes(&backup_path, Bytes::from(backup))
            .await
            .map_err(|e| readdress(e, clear))?;
        self.prepare_node(node, clear, Payload::Folder).await?;

        let dir_file = node.child(DIR_FILE)?;
        let options = if self.inner.abilities().has(Ability::WriteIfAbsent) {
            WriteOptions::new().if_absent()
        } else {
            WriteOptions::new()
        };
        let pointer = Body::from_bytes(id.as_bytes().to_vec());
        match self.write_content(&dir_file, clear, pointer, options).await {
            Ok(_) => Ok(id),
            Err(error) if is_already_exists(&error) => {
                // Someone else created this folder first. Theirs stands;
                // take back the storage made for ours.
                let _ = self.inner.delete(&backup_path).await;
                let _ = self.inner.delete(&storage).await;
                let bytes = read_small(self.inner.as_ref(), &dir_file, MAX_DIR_ID_LEN as u64 + 1)
                    .await
                    .map_err(|e| readdress(e, clear))?;
                DirId::from_dir_file(&bytes).map_err(|e| from_format_at(&e, clear))
            }
            Err(error) => Err(readdress(error, clear)),
        }
    }

    /// Removes what is left of a node once its payload is gone.
    async fn clear_node(&self, node: &Node, payload: Payload) -> Result<()> {
        if node.is_shortened() {
            ignore_not_found(self.inner.delete(&node.child(NAME_FILE)?).await)?;
        }
        if node.is_shortened() || payload != Payload::File {
            let removed = self.inner.delete(&node.path).await;
            if removed
                .as_ref()
                .is_err_and(|e| e.reason() == Some(ferry_store::Reason::FolderNotEmpty))
            {
                // What a write of this entry's content left half-made
                // ([`staging`]) is the entry's, and goes with it.
                let inside = self.inner.list_all(&node.path).await?;
                for entry in inside {
                    if entry.is_file() && Own::classify(entry.name()).is_some() {
                        ignore_not_found(self.inner.delete(&entry.path).await)?;
                    }
                }
                return ignore_not_found(self.inner.delete(&node.path).await);
            }
            ignore_not_found(removed)?;
        }
        Ok(())
    }

    fn payload_path(node: &Node, payload: Payload) -> Result<RelPath> {
        match payload {
            Payload::File if !node.is_shortened() => Ok(node.path.clone()),
            Payload::File => node.child(CONTENTS_FILE),
            Payload::Folder => node.child(DIR_FILE),
            Payload::Link => node.child(SYMLINK_FILE),
        }
    }

    fn abilities_over(inner: Abilities) -> Abilities {
        let mut abilities = inner
            // Encrypted with a key per file, so the inner store's hash is
            // of something else (ARCHITECTURE §6.3).
            .without(Ability::ContentHash)
            // Two files with one content key could have chunks swapped
            // between them, so a vault never copies encrypted bytes.
            .without(Ability::Copy)
            // The inner store's feed speaks in encrypted paths.
            .without(Ability::ChangeFeed)
            // An empty folder is a pointer file and an ID backup, both of
            // which any store keeps.
            .with(Ability::EmptyFolders)
            // Names differing in case encrypt to unrelated names.
            .with(Ability::CaseSensitive)
            // Names are normalised to Form C before they are encrypted.
            .without(Ability::NormalizationSensitive)
            // The store under a vault has pictures of nothing in it: what
            // it holds is encrypted (SPEC §9.6, §10.5).
            .with_thumbnails(false);
        abilities.names = NameRules::unrestricted().with_max_name_bytes(MAX_NAME_BYTES);
        abilities
    }
}

fn check_lock(flag: &LockFlag) -> Result<()> {
    if flag.load(Ordering::Acquire) {
        Err(locked())
    } else {
        Ok(())
    }
}

/// Turns "an ancestor is missing" and "an ancestor is a file" into
/// "nothing is at `path`", which is what both mean to someone looking for
/// `path`. Other failures pass through.
fn missing_below(error: Error, path: &RelPath) -> Error {
    let ancestor_is_a_file = error.reason() == Some(ferry_store::Reason::NotAFolder);
    if error.is_not_found() || ancestor_is_a_file {
        not_found(path)
    } else {
        error
    }
}

/// A path's parent and name. The root has neither.
fn split(path: &RelPath) -> Result<(RelPath, &str)> {
    match path.parent() {
        Some(parent) => Ok((parent, path.name())),
        None => {
            Err(Error::unsupported("the root of a vault cannot be used this way").with_path(path))
        }
    }
}

/// Reads a file expected to be small, refusing one that is not.
async fn read_small(store: &dyn Store, path: &RelPath, limit: u64) -> Result<Bytes> {
    let too_large =
        || Error::corrupt("a vault's metadata file is far larger than it can be").with_path(path);
    if store.abilities().has(Ability::RangeReads) {
        let range = Some(ByteRange::new(0, limit + 1));
        let bytes = collect_bytes(store.read(path, range).await?).await?;
        return if bytes.len() as u64 > limit {
            Err(too_large())
        } else {
            Ok(bytes)
        };
    }
    // No ranges: read from the start and stop as soon as it is too much.
    let mut stream = store.read(path, None).await?;
    let mut bytes = Vec::new();
    while let Some(piece) = stream.next().await {
        bytes.extend_from_slice(&piece?);
        if bytes.len() as u64 > limit {
            return Err(too_large());
        }
    }
    Ok(Bytes::from(bytes))
}

#[async_trait]
impl Store for VaultStore {
    fn abilities(&self) -> Abilities {
        // A handle that skips what it cannot read says so: a sync must
        // not take what such a listing leaves out for deleted, and does
        // not run through it (SPEC §10.4).
        Self::abilities_over(self.inner.abilities()).with_partial_listings(self.skips_unreadable())
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let session = self.session()?;
        // Listing a file is a conflict; listing below one is a miss.
        let place = |error: Error| {
            if error.path() == Some(dir) {
                error
            } else {
                missing_below(error, dir)
            }
        };
        let (found, remembered) = self.resolve_once(&session, dir).await;
        let mut id = match found {
            Err(error) if remembered && error.is_not_found() => {
                self.forget_chain(dir);
                self.resolve_once(&session, dir).await.0.map_err(place)?
            }
            other => other.map_err(place)?,
        };
        let mut storage = Self::storage(&session, &id)?;
        let mut listing = self.inner.list(&storage).await;
        if remembered && listing.as_ref().is_err_and(Error::is_not_found) {
            // The folder may have been replaced by another device since
            // its ID was remembered. Saying "empty" on the strength of a
            // memory would let a sync delete the other copy.
            self.forget_chain(dir);
            id = self.resolve_once(&session, dir).await.0.map_err(place)?;
            storage = Self::storage(&session, &id)?;
            listing = self.inner.list(&storage).await;
        }
        let listing = match listing {
            Ok(listing) => listing,
            Err(error) if error.is_not_found() => {
                return if self.inner.abilities().has(Ability::EmptyFolders) {
                    // The pointer is there and what it points at is not:
                    // a damaged pointer, or a delete that stopped half-way.
                    // Either way this is not known to be an empty folder,
                    // and saying so would let a sync delete the other copy.
                    Err(Error::corrupt(
                        "a folder's contents are missing from the vault; delete the folder or \
                         repair the vault with Cryptomator",
                    )
                    .with_path(dir))
                } else {
                    // A store that drops empty folders: an empty folder
                    // made by an app that wrote no ID backup looks like
                    // this.
                    Ok(entries_stream(Vec::new()))
                };
            }
            Err(error) => return Err(readdress(error, dir)),
        };
        // The whole inner listing is taken before any entry in it is
        // looked into, and the inner stream is dropped. An open listing
        // is a request in flight on the store underneath, and looking
        // into an entry is another: to ask for the second while holding
        // the first is to wait for a slot that only this call can give
        // back, and a few listings at once then wait for each other for
        // ever (SPEC §27, 2026-12-23; `ferry_store::layer::Limit`).
        let listed: Vec<Result<Entry>> = listing.collect().await;
        let listed = self.settle_own(listed).await;
        let this = self.clone();
        let dir = dir.clone();
        let entries = stream::iter(listed)
            .map(move |item| {
                let (this, session, id, dir) =
                    (this.clone(), session.clone(), id.clone(), dir.clone());
                async move {
                    match item {
                        Ok(inner) => this.list_one(&session, &id, &dir, inner).await,
                        Err(error) => Err(readdress(error, &dir)),
                    }
                }
            })
            .buffered(LIST_CONCURRENCY);
        // Entries that are not the vault's are dropped, and the first
        // error ends the stream (the trait's contract).
        Ok(Box::pin(stream::unfold(
            (Box::pin(entries), false),
            |(mut entries, done)| async move {
                if done {
                    return None;
                }
                loop {
                    match entries.next().await? {
                        Ok(None) => {}
                        Ok(Some(entry)) => return Some((Ok(entry), (entries, false))),
                        Err(error) => return Some((Err(error), (entries, true))),
                    }
                }
            },
        )))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let session = self.session()?;
        if path.is_root() {
            return Ok(Entry::folder(RelPath::root()));
        }
        let (_, found) = self.find(&session, path).await?;
        self.entry(&session, path, &found)
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let session = self.session()?;
        if path.is_root() {
            return Err(is_a_folder(path));
        }
        let (_, found) = self.find(&session, path).await?;
        let (content, inner) = match found {
            Found::File { content, inner } => (content, inner),
            Found::Folder { .. } => return Err(is_a_folder(path)),
            Found::Link { .. } => return Err(is_a_link(path)),
        };
        let total = inner.size.ok_or_else(|| {
            Error::internal("the inner store reported a file without a size").with_path(path)
        })?;
        let combo = session.cryptor.combo();
        // Refuses a file too short to be one before reading any of it.
        combo
            .cleartext_size(total)
            .map_err(|e| from_format_at(&e, path))?;
        let clear = path.clone();
        let readdressed = move |stream: ByteStream| -> ByteStream {
            let clear = clear.clone();
            Box::pin(stream.map(move |item| item.map_err(|e| e.or_path(&clear))))
        };

        let Some(range) = range else {
            let body = self
                .inner
                .read(&content, None)
                .await
                .map_err(|e| readdress(e, path))?;
            let plan = ReadPlan {
                decryptor: None,
                first_chunk: 0,
                skip: 0,
                take: None,
                expected: total,
            };
            return Ok(readdressed(decrypting(
                body,
                session.cryptor,
                session.flag,
                plan,
            )));
        };

        let span = combo
            .span(total, range.offset, range.length)
            .map_err(|e| from_format_at(&e, path))?;
        if span.len == 0 {
            return Ok(Box::pin(stream::empty()));
        }
        // Only the header and the chunks that cover the range are read
        // (SPEC §10.4, "Read a range").
        let header = collect_bytes(
            self.inner
                .read(&content, Some(ByteRange::new(0, combo.header_len() as u64)))
                .await
                .map_err(|e| readdress(e, path))?,
        )
        .await
        .map_err(|e| readdress(e, path))?;
        let file = session
            .cryptor
            .open_file(&header)
            .map_err(|e| from_format_at(&e, path))?;
        let body = self
            .inner
            .read(
                &content,
                Some(ByteRange::new(span.ciphertext_offset, span.ciphertext_len)),
            )
            .await
            .map_err(|e| readdress(e, path))?;
        let plan = ReadPlan {
            decryptor: Some(Decryptor::new(file, span.first_chunk)),
            first_chunk: span.first_chunk,
            skip: span.skip,
            take: Some(span.len),
            expected: span.ciphertext_len,
        };
        Ok(readdressed(decrypting(
            body,
            session.cryptor,
            session.flag,
            plan,
        )))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        let session = self.session()?;
        if path.is_root() {
            return Err(is_a_folder(path));
        }
        let (parent, name) = split(path)?;
        let parent_id = self.ensure_dir(&session, &parent).await?;
        let node = self.new_node(&session, &parent_id, name, path)?;
        if node.is_shortened() {
            self.prepare_node(&node, path, Payload::File).await?;
        }
        let content = Self::payload_path(&node, Payload::File)?;

        let combo = session.cryptor.combo();
        let mut inner_options = WriteOptions::new().precondition(options.precondition.clone());
        if let Some(modified) = options.modified {
            inner_options = inner_options.modified(modified);
        }
        if let Some(encrypted) = options.expected_size.and_then(|n| combo.ciphertext_size(n)) {
            inner_options = inner_options.expect_size(encrypted);
        }
        let encrypted_size = body.size().and_then(|n| combo.ciphertext_size(n));
        let expected = options.expected_size;
        let (cryptor, flag) = (session.cryptor.clone(), session.flag.clone());
        // Each attempt gets a new content key and new nonces, so a
        // restartable body stays restartable.
        let mut encrypted = body
            .map_stream(move |clear| encrypting(clear, cryptor.clone(), flag.clone(), expected));
        if let Some(size) = encrypted_size {
            encrypted = encrypted.with_size(size);
        }
        let written = self
            .write_content(&content, path, encrypted, inner_options)
            .await?;
        self.file_entry(&session, path, &written)
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        let session = self.session()?;
        self.ensure_dir(&session, path).await.map(|_| ())
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        let session = self.session()?;
        if path.is_root() {
            return Err(
                Error::unsupported("the root of a location cannot be deleted").with_path(path),
            );
        }
        let (node, found) = self.find(&session, path).await?;
        match found {
            Found::File { content, .. } => {
                self.inner
                    .delete(&content)
                    .await
                    .map_err(|e| readdress(e, path))?;
                self.clear_node(&node, Payload::File)
                    .await
                    .map_err(|e| readdress(e, path))
            }
            Found::Link { target, .. } => {
                self.inner
                    .delete(&target)
                    .await
                    .map_err(|e| readdress(e, path))?;
                self.clear_node(&node, Payload::Link)
                    .await
                    .map_err(|e| readdress(e, path))
            }
            Found::Folder { id, .. } => {
                let storage = Self::storage(&session, &id)?;
                let inside = match self.inner.list_all(&storage).await {
                    Ok(entries) => entries,
                    Err(error) if error.is_not_found() => Vec::new(),
                    Err(error) => return Err(readdress(error, path)),
                };
                // Anything but the ID backup counts, including files that
                // are not the vault's: deleting them is not ours to do.
                // What a write of Ferry's own left half-made is Ferry's,
                // holds nothing whole, and goes with the folder. (A
                // replaced file still aside is a file: it counts.)
                let debris = |entry: &Entry| {
                    entry.is_file() && matches!(Own::classify(entry.name()), Some(Own::Temp { .. }))
                };
                if inside
                    .iter()
                    .any(|entry| entry.name() != DIR_ID_BACKUP_FILE && !debris(entry))
                {
                    return Err(not_empty(path));
                }
                for entry in inside.iter().filter(|entry| debris(entry)) {
                    ignore_not_found(self.inner.delete(&entry.path).await)
                        .map_err(|e| readdress(e, path))?;
                }
                // SPEC §10.4: the storage first, then the pointer. The
                // inner store refuses to remove a storage folder that
                // someone has just written into, which is the one check
                // here that cannot be raced. If this stops half-way the
                // folder is still there and can be deleted again.
                if !inside.is_empty() {
                    ignore_not_found(self.inner.delete(&storage.join(DIR_ID_BACKUP_FILE)?).await)
                        .map_err(|e| readdress(e, path))?;
                }
                ignore_not_found(self.inner.delete(&storage).await)
                    .map_err(|e| readdress(e, path))?;
                // The two-letter folder above, if that was its last entry.
                // The inner store refuses when it is not, which is fine.
                if let Some(shard) = storage.parent() {
                    let _ = self.inner.delete(&shard).await;
                }
                self.forget(path);
                self.inner
                    .delete(&node.child(DIR_FILE)?)
                    .await
                    .map_err(|e| readdress(e, path))?;
                self.clear_node(&node, Payload::Folder)
                    .await
                    .map_err(|e| readdress(e, path))
            }
        }
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let session = self.session()?;
        if !self.inner.abilities().has(Ability::Rename) {
            return Err(Error::missing_ability("rename").with_path(from));
        }
        if from.is_root() || to.is_root() {
            return Err(
                Error::unsupported("the root of a location cannot be renamed").with_path(from),
            );
        }
        let (source, found) = self.find(&session, from).await?;
        if from == to {
            return self.entry(&session, to, &found);
        }
        if to.starts_with(from) {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(to));
        }
        let payload = match found {
            Found::File { .. } => Payload::File,
            Found::Folder { .. } => Payload::Folder,
            Found::Link { .. } => Payload::Link,
        };
        let (to_parent, to_name) = split(to)?;
        let to_parent_id = self.ensure_dir(&session, &to_parent).await?;
        let target = self.new_node(&session, &to_parent_id, to_name, to)?;
        if target.path == source.path {
            // The two names differ only in Unicode form, which a vault
            // does not keep: they are one name.
            return self.entry(&session, to, &found);
        }
        if self
            .lookup(&session, &target, None)
            .await
            .map_err(|e| readdress(e, to))?
            .is_some()
        {
            return Err(already_exists(to));
        }

        if !source.is_shortened() && !target.is_shortened() {
            // One step: the file itself, or the small folder that holds a
            // folder's ID or a link's target. A folder keeps its ID and
            // its contents never move (SPEC §10.4, "Rename").
            if payload != Payload::File {
                // What an interrupted earlier attempt may have left.
                let _ = self.inner.delete(&target.path).await;
            }
            self.inner
                .rename(&source.path, &target.path)
                .await
                .map_err(|e| readdress(e, from))?;
        } else {
            // A long name on either side: set up the new node, move the
            // one file that makes it real, then clear away the old node.
            if target.is_shortened() || payload != Payload::File {
                self.prepare_node(&target, to, payload).await?;
            }
            self.inner
                .rename(
                    &Self::payload_path(&source, payload)?,
                    &Self::payload_path(&target, payload)?,
                )
                .await
                .map_err(|e| readdress(e, from))?;
            self.clear_node(&source, payload)
                .await
                .map_err(|e| readdress(e, from))?;
        }
        if payload == Payload::Folder {
            self.forget(from);
        }
        self.stat(to).await
    }

    async fn copy(&self, from: &RelPath, _to: &RelPath) -> Result<Entry> {
        self.session()?;
        Err(Error::missing_ability("copy inside a vault").with_path(from))
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let session = self.session()?;
        if path.is_root() {
            return Err(is_a_folder(path));
        }
        let (_, found) = self.find(&session, path).await?;
        match found {
            Found::File { content, .. } => {
                let inner = self
                    .inner
                    .set_modified(&content, time)
                    .await
                    .map_err(|e| readdress(e, path))?;
                self.file_entry(&session, path, &inner)
            }
            Found::Folder { .. } => Err(is_a_folder(path)),
            Found::Link { .. } => Err(is_a_link(path)),
        }
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.session()?;
        Err(Error::missing_ability("report changes inside a vault"))
    }

    async fn usage(&self) -> Result<Usage> {
        self.session()?;
        self.inner.usage().await
    }

    async fn probe(&self) -> Result<ProbeReport> {
        self.session()?;
        // What the location under the vault can really do decides what
        // the vault can do.
        let inner = self.inner.probe().await?;
        Ok(ProbeReport::declared(
            Self::abilities_over(inner.abilities).with_partial_listings(self.skips_unreadable()),
        ))
    }

    /// Always `None`, locked or not, whatever is underneath (SPEC §9.6).
    ///
    /// The store under a vault holds encrypted files under encrypted
    /// names: it has no picture of any of them, and a picture it did have
    /// would be of noise. A picture of what is *in* the vault is made by
    /// the caller from content this handle decrypted, which it does only
    /// while unlocked; it is never asked of the store. This is written
    /// out, and not left to the trait's default, so that nobody forwards
    /// it.
    async fn thumbnail(&self, _path: &RelPath, _pixels: u32) -> Result<Option<Thumbnail>> {
        Ok(None)
    }
}
