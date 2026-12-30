//! SMB shares (ARCHITECTURE §7.3, SPEC §8.3), on the pure-Rust `smb2`
//! client.
//!
//! ```no_run
//! # async fn demo() -> ferry_store::Result<()> {
//! use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbStore};
//! use ferry_store::{Store, layer};
//! use std::sync::Arc;
//!
//! let config = SmbConfig::new("nas.local", "media")
//!     .with_away_host("nas.example.ts.net")
//!     .with_credentials(SmbCredentials::account("alice", "secret"));
//! // What does this server offer?
//! let shares = ferry_store::backend::smb::list_shares(&config).await?;
//! // Sign in, then find out what this share can really do.
//! let store = SmbStore::connect(config).await?.probed().await?;
//! let store = layer::stack(Arc::new(store), &layer::LayerConfig::default());
//! # Ok(())
//! # }
//! ```
//!
//! # What it promises, and what it leaves to others
//!
//! * **SMB 2 and 3 only.** The client has no SMB 1 code at all (SPEC §8.3).
//! * **Signed, and encrypted when the server can.** A session for a named
//!   account is always signed. Encryption is asked for first and given up
//!   only when the server cannot do it ([`SmbEncryption::WhenOffered`]). A
//!   guest session can be neither: the protocol gives it no key.
//! * **A wrong password is `Auth`, never a guest session.** A server set to
//!   map failed sign-ins to guest answers a wrong password with a guest
//!   session; the client refuses it.
//! * **Honest abilities.** A write is *not* atomic (the engine writes to a
//!   temporary name and renames, SPEC §6.6). Rename is one step. Stable IDs
//!   are the file's index number and the share's volume serial number.
//!   Whether names are case-sensitive depends on the server and is found by
//!   [`Store::probe`]; [`SmbStore::probed`] makes the declaration match.
//! * **One share, or all of them.** [`SmbStore`] is one share, or a
//!   folder of one. [`SmbServer`] is every share of a server the account
//!   can open, as folders at its top (SPEC §8.11); its
//!   [`share_store`](SmbServer::share_store) gives the `SmbStore` of any
//!   of them on the same connection, which is what a sync's side is.
//! * **One connection, brought back when it drops.** See `session`. Every
//!   share in use is open on it, each opened when first used. A
//!   call that meets a dead connection fails as `Unreachable`; the next
//!   call dials again, the home address first and then the away one
//!   (SPEC §8.8). Nothing is repeated here: that is the retry layer's
//!   decision.
//! * **Names are the server's, to the letter** (SPEC §6.5). SMB cannot
//!   carry `\ : * ? " < > |`, control characters, or a name ending in a dot
//!   or a space. macOS, and the client library, smuggle such names across
//!   as private-use characters (U+F001 to U+F029). Ferry does not: a path
//!   with one of those characters is refused before it reaches the wire,
//!   and a name that already holds the private-use form on the server is
//!   listed exactly as stored. See `wire`.
//! * **Links.** A reparse point that stands for another name (a Windows
//!   junction or symbolic link) is an entry of kind
//!   [`EntryKind::Link`] and is never read through. A symbolic link on a
//!   Samba server is followed *by the server* and cannot be told from the
//!   thing it points at; that is the server's setting, not Ferry's.
//!
//! Finding servers is not here: Bonjour browsing goes through each
//! platform's own API (ARCHITECTURE §7.3).

mod config;
mod error;
mod server;
#[cfg(test)]
mod server_tests;
mod session;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::{StreamExt, stream};
use smb2::client::FileWriter;
use smb2::{DirectoryEntry, DirectoryReader, FileAttributes, FileReader, FileTimes, ListOptions};

use crate::ability::{Abilities, Ability, NameRules};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, EntryKind, StoreId, Timestamp};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Precondition, ProbeReport, Store, Usage, WriteOptions,
};
use crate::walk::walk_by_listing;

pub use config::{
    DEFAULT_PORT, SmbAddress, SmbConfig, SmbCredentials, SmbEncryption, is_tailnet_host,
};
pub use server::SmbServer;
pub use session::{SmbSessionInfo, SmbShare, list_shares};

use error::status;
use session::{Live, Sessions};

/// How long deleting a folder waits for files in it that are already
/// deleted and only held open (by a read given up a moment ago, or by
/// another client that is closing).
const DEPARTING_WAIT: Duration = Duration::from_secs(5);

/// How much of a file one read request asks for. SPEC §9.1 moves files in
/// 1 MB pieces, so memory does not grow with file size.
const READ_CHUNK: u64 = 1024 * 1024;

/// How many read requests are kept on the wire ahead of the caller. With
/// 1 MB pieces this bounds a download's memory at a few megabytes while
/// keeping a slow link busy.
const READ_AHEAD: usize = 4;

/// One location on an SMB share: the share itself, or a folder inside it.
///
/// Cheap to clone; clones share one connection. So does every store that
/// [`SmbServer::share_store`] hands out for the same server.
#[derive(Clone)]
pub struct SmbStore {
    sessions: Arc<Sessions>,
    /// The share, as the caller spelled it.
    share: Arc<str>,
    /// The folder inside the share this store is rooted at.
    root: RelPath,
    abilities: Abilities,
}

impl std::fmt::Debug for SmbStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let config = self.sessions.config();
        f.debug_struct("SmbStore")
            .field("addresses", &config.addresses())
            .field("share", &self.share)
            .field("root", &self.root)
            .field("credentials", config.credentials())
            .finish_non_exhaustive()
    }
}

impl SmbStore {
    /// A store for `config` that has not connected yet: the first call
    /// dials. For building a location without touching the network.
    #[must_use]
    pub fn new(config: SmbConfig) -> Self {
        let share = Arc::from(config.share());
        let root = config.root().clone();
        Self::on(Arc::new(Sessions::new(config)), share, root)
    }

    /// The folder `root` of `share`, on a connection that other stores
    /// may be using too.
    fn on(sessions: Arc<Sessions>, share: Arc<str>, root: RelPath) -> Self {
        Self {
            sessions,
            share,
            root,
            abilities: Self::usual_abilities(),
        }
    }

    /// This store's share, open on the live connection.
    async fn live(&self) -> Result<Arc<Live>> {
        self.sessions.live(&self.share).await
    }

    /// The share this store is on.
    #[must_use]
    pub fn share(&self) -> &str {
        &self.share
    }

    /// The folder inside the share this store is rooted at.
    #[must_use]
    pub fn root(&self) -> &RelPath {
        &self.root
    }

    /// Connects and signs in, so that a wrong password, a missing share or
    /// an unreachable host is reported now rather than at the first use.
    ///
    /// # Errors
    ///
    /// `Auth` for refused credentials, and for a guest the share does not
    /// admit; `Unreachable` when no address answers; `NotFound` for a
    /// missing share or root folder; `Unsupported` when encryption is
    /// [required](SmbEncryption::Required) and the server has none.
    pub async fn connect(config: SmbConfig) -> Result<Self> {
        let store = Self::new(config);
        // The location's root must be a folder.
        let live = store.live().await?;
        let top = RelPath::root();
        let wire = store.wire(&top)?;
        let found = store
            .stat_on(&live, &top, &wire)
            .await
            .map_err(|error| error.with_path(&store.root))?;
        if !found.is_folder() {
            return Err(Error::conflict("the location's root is not a folder")
                .with_reason(Reason::NotAFolder)
                .with_path(&store.root));
        }
        Ok(store)
    }

    /// What an SMB share can usually do (ARCHITECTURE §6.3). Two answers
    /// vary by server and are settled by [`probe`](Store::probe): whether
    /// names are case-sensitive (a Windows or default Samba share is not;
    /// a Samba share set to be is) and whether the two Unicode forms of a
    /// name are told apart.
    #[must_use]
    pub fn usual_abilities() -> Abilities {
        Abilities::none()
            .with(Ability::Write)
            .with(Ability::ModifiedTimes)
            .with(Ability::SetModified)
            .with(Ability::StableIds)
            .with(Ability::Rename)
            .with(Ability::AtomicRename)
            .with(Ability::Copy)
            .with(Ability::EmptyFolders)
            .with(Ability::NormalizationSensitive)
            .with(Ability::WriteIfAbsent)
            .with(Ability::RangeReads)
            .with(Ability::Usage)
            // SMB keeps times in steps of 100 nanoseconds.
            .with_modified_precision_ms(1)
            .with_names(NameRules::portable())
    }

    /// This store declaring `abilities`: the ones a probe found and the
    /// database kept with the location. Shares the connection.
    #[must_use]
    pub fn with_abilities(&self, abilities: Abilities) -> Self {
        Self {
            abilities,
            ..self.clone()
        }
    }

    /// Probes the share and returns this store declaring what was found.
    ///
    /// # Errors
    ///
    /// When the share cannot be reached.
    pub async fn probed(&self) -> Result<Self> {
        let report = self.probe().await?;
        Ok(self.with_abilities(report.abilities))
    }

    /// The settings of the connection this store uses. Its share and root
    /// are [`share`](Self::share) and [`root`](Self::root): the ones in
    /// the settings are only where a store made by [`new`](Self::new)
    /// took them from.
    #[must_use]
    pub fn config(&self) -> &SmbConfig {
        self.sessions.config()
    }

    /// What was negotiated on the connection in use, connecting first if
    /// need be.
    ///
    /// # Errors
    ///
    /// As [`connect`](Self::connect).
    pub async fn session(&self) -> Result<SmbSessionInfo> {
        Ok(self.live().await?.info.clone())
    }

    /// How many times this store has made a connection: one, plus one for
    /// every drop it recovered from. For Diagnostics and tests.
    #[must_use]
    pub fn connections_made(&self) -> u64 {
        self.sessions.connects()
    }

    /// How many times a share has been opened on this store's connection,
    /// by this store or any other that uses it. For Diagnostics and tests.
    #[must_use]
    pub fn shares_opened(&self) -> u64 {
        self.sessions.tree_connects()
    }

    /// Closes the connection. The next call opens a new one.
    pub async fn disconnect(&self) {
        self.sessions.close().await;
    }

    /// Sets or clears the hidden and read-only flags of a file or folder
    /// (SPEC §8.3). `None` leaves a flag as it is.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Permission` on a read-only share.
    pub async fn set_flags(
        &self,
        path: &RelPath,
        hidden: Option<bool>,
        read_only: Option<bool>,
    ) -> Result<Entry> {
        let wire = self.wire(path)?;
        let live = self.live().await?;
        live.closing.settle(&[&wire]).await;
        let mut conn = live.conn();
        let info = match live.tree.stat(&mut conn, &wire).await {
            Ok(info) => info,
            Err(refused) => return Err(self.fail_reading(&live, refused, path)),
        };
        let mut bits = info.attributes.0 & FileAttributes::SETTABLE;
        for (flag, wanted) in [
            (FileAttributes::HIDDEN, hidden),
            (FileAttributes::READONLY, read_only),
        ] {
            match wanted {
                Some(true) => bits |= flag,
                Some(false) => bits &= !flag,
                None => {}
            }
        }
        // Zero means "leave the attributes alone" on the wire; NORMAL is
        // how "no attributes" is spelled.
        if bits == 0 {
            bits = FileAttributes::NORMAL;
        }
        let times = FileTimes::new().set_attributes(FileAttributes(bits));
        if let Err(refused) = live.tree.set_times(&mut conn, &wire, times).await {
            return Err(self.fail_reading(&live, refused, path));
        }
        self.stat_on(&live, path, &wire).await
    }

    // --- paths ---------------------------------------------------------

    /// The path the client library is given for `path`: below the
    /// location's root, `/` between names, empty for the share's top.
    ///
    /// # Errors
    ///
    /// `Unsupported` with the name rule broken, for a name SMB cannot
    /// carry. See `wire`.
    fn wire(&self, path: &RelPath) -> Result<String> {
        wire::check(path)?;
        Ok(self.root.join_path(path).as_str().to_owned())
    }

    /// Whether everything in the folder at `dir` is a file already deleted
    /// and only waiting for its last handle to close. Any doubt is "no".
    async fn holds_only_the_departing(&self, live: &Live, dir: &RelPath) -> bool {
        let Ok(mut listing) = self.list(dir).await else {
            return false;
        };
        let mut conn = live.conn();
        while let Some(entry) = listing.next().await {
            let Ok(entry) = entry else {
                return false;
            };
            let Ok(wire) = self.wire(&entry.path) else {
                return false;
            };
            let gone = match live.tree.stat(&mut conn, &wire).await {
                Ok(_) => false,
                Err(refused) => matches!(
                    refused.status().map(|s| s.0),
                    Some(status::DELETE_PENDING | status::OBJECT_NAME_NOT_FOUND)
                ),
            };
            if !gone {
                return false;
            }
        }
        true
    }

    // --- failures ------------------------------------------------------

    /// Notes a dead connection, so the next call dials again; or a share
    /// the server has closed, so the next call opens it again and the
    /// other shares on the connection are left alone.
    fn note(&self, live: &Live, refused: &smb2::Error) {
        if error::ends_the_share(refused) {
            live.retire();
        } else if error::ends_the_connection(refused) {
            self.sessions.retire(live.generation);
        }
    }

    /// A failure of a call that only looks: anything that says "the path
    /// does not lead anywhere" is `NotFound`, including a path that runs
    /// through a file.
    fn fail_reading(&self, live: &Live, refused: smb2::Error, path: &RelPath) -> Error {
        self.note(live, &refused);
        if refused.status().map(|s| s.0) == Some(status::NOT_A_DIRECTORY) {
            return Error::not_found_at(path).with_source(refused);
        }
        error::map_at(refused, path)
    }

    /// A failure of a call that changes something.
    fn fail(&self, live: &Live, refused: smb2::Error, path: &RelPath) -> Error {
        self.note(live, &refused);
        error::map_at(refused, path)
    }

    // --- pieces the operations share -------------------------------------

    async fn stat_on(&self, live: &Live, path: &RelPath, wire: &str) -> Result<Entry> {
        let mut conn = live.conn();
        match live.tree.stat_with_identity(&mut conn, wire).await {
            Ok((info, identity)) => Ok(convert::entry(
                path.clone(),
                &convert::Raw {
                    is_directory: info.is_directory,
                    is_link: info.is_link(),
                    size: info.size,
                    modified: info.modified.0,
                    attributes: info.attributes.0,
                    index_number: identity.map(|identity| identity.index_number),
                },
                live.info.volume_serial,
            )),
            Err(refused) => Err(self.fail_reading(live, refused, path)),
        }
    }

    /// What is at `path`, or `None` for nothing. Failures other than
    /// "nothing there" are passed on.
    async fn look(&self, live: &Live, path: &RelPath, wire: &str) -> Result<Option<Entry>> {
        match self.stat_on(live, path, wire).await {
            Ok(entry) => Ok(Some(entry)),
            Err(missing) if missing.is_not_found() => Ok(None),
            Err(other) => Err(other),
        }
    }

    /// Creates `path` and whatever is missing above it. `path` is relative
    /// to the location root, as the caller gave it.
    async fn make_folders(&self, live: &Live, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Ok(());
        }
        // Try the folder itself first: the usual case is that its parent
        // exists, and then this is one round trip.
        let mut missing = Vec::new();
        let mut at = path.clone();
        loop {
            let wire = self.wire(&at)?;
            let mut conn = live.conn();
            match live.tree.create_directory(&mut conn, &wire).await {
                Ok(()) => break,
                Err(refused) => match refused.status().map(|s| s.0) {
                    Some(status::OBJECT_NAME_COLLISION) => {
                        // Something is there already. A folder is what was
                        // wanted; anything else is in the way.
                        match self.look(live, &at, &wire).await? {
                            Some(entry) if entry.is_folder() => break,
                            _ => return Err(not_a_folder(&at)),
                        }
                    }
                    Some(status::OBJECT_PATH_NOT_FOUND | status::OBJECT_NAME_NOT_FOUND) => {
                        match at.parent() {
                            Some(parent) if !parent.is_root() => {
                                missing.push(at);
                                at = parent;
                            }
                            // The share's top is missing: nothing to build on.
                            _ => return Err(self.fail(live, refused, &at)),
                        }
                    }
                    Some(status::NOT_A_DIRECTORY) => return Err(not_a_folder(&at)),
                    _ => return Err(self.fail(live, refused, &at)),
                },
            }
        }
        // Then come back down, creating what was missing.
        while let Some(next) = missing.pop() {
            let wire = self.wire(&next)?;
            let mut conn = live.conn();
            match live.tree.create_directory(&mut conn, &wire).await {
                Ok(()) => {}
                // Someone else made it in the meantime.
                Err(refused)
                    if refused.status().map(|s| s.0) == Some(status::OBJECT_NAME_COLLISION) =>
                {
                    match self.look(live, &next, &wire).await? {
                        Some(entry) if entry.is_folder() => {}
                        _ => return Err(not_a_folder(&next)),
                    }
                }
                Err(refused) => return Err(self.fail(live, refused, &next)),
            }
        }
        Ok(())
    }

    async fn open_writer(
        &self,
        live: &Arc<Live>,
        wire: &str,
        exclusive: bool,
    ) -> std::result::Result<Writing, smb2::Error> {
        let (on, at) = (Arc::clone(live), wire.to_owned());
        let open = async move {
            let writer = if exclusive {
                on.tree.create_file_writer_exclusive(on.conn(), &at).await?
            } else {
                on.tree.create_file_writer(on.conn(), &at).await?
            };
            Ok(Writing {
                writer: Some(writer),
                live: on,
                wire: at,
            })
        };
        live.closing.see_through(wire, open).await
    }

    /// Whether `inner` is `outer` or below it, as this server compares
    /// names.
    fn is_within(&self, inner: &RelPath, outer: &RelPath) -> bool {
        let sensitive = self.abilities.has(Ability::CaseSensitive);
        inner.key(sensitive).starts_with(&outer.key(sensitive))
    }
}

fn not_a_folder(path: &RelPath) -> Error {
    Error::conflict("a file is where a folder is needed")
        .with_reason(Reason::NotAFolder)
        .with_path(path)
}

fn missing_parent(refused: &smb2::Error) -> bool {
    matches!(
        refused.status().map(|s| s.0),
        Some(status::OBJECT_PATH_NOT_FOUND | status::NOT_A_DIRECTORY)
    )
}

/// The state of one listing in progress.
struct Listing {
    store: SmbStore,
    live: Arc<Live>,
    dir: RelPath,
    wire: String,
    reader: Option<DirectoryReader>,
    ready: VecDeque<DirectoryEntry>,
}

impl Drop for Listing {
    fn drop(&mut self) {
        // A listing dropped before its end still holds the folder open.
        if let Some(reader) = self.reader.take() {
            self.live.closing.close_later(&self.wire, async move {
                let _ = reader.close().await;
            });
        }
    }
}

/// A file open for reading, closed on the server when the last piece of
/// the stream reading it is gone.
struct Reading {
    reader: Option<Arc<FileReader>>,
    live: Arc<Live>,
    wire: String,
}

impl Drop for Reading {
    fn drop(&mut self) {
        let Some(mut reader) = self.reader.take() else {
            return;
        };
        self.live.closing.close_later(&self.wire, async move {
            // Reads still in flight hold the file too; they are dropped
            // with the stream, a moment before or after this.
            let mut pause = Duration::from_millis(1);
            loop {
                match Arc::try_unwrap(reader) {
                    Ok(reader) => {
                        let _ = reader.close().await;
                        return;
                    }
                    Err(shared) => reader = shared,
                }
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_millis(100));
            }
        });
    }
}

/// A file open for writing. Dropped before [`finish`](Self::finish), the
/// write is given up and the handle closed, counted like a reader's: the
/// next write to that path waits for it.
///
/// Each step takes the writer and gives it back, and goes on to its end
/// when the caller leaves in the middle of it. The library must not be
/// asked to close a handle it is already closing, and only the step itself
/// knows whether it is.
struct Writing {
    writer: Option<FileWriter>,
    live: Arc<Live>,
    wire: String,
}

impl Writing {
    async fn step<T, F, Fut>(self, work: F) -> std::result::Result<T, smb2::Error>
    where
        T: Send + 'static,
        F: FnOnce(Self) -> Fut,
        Fut: Future<Output = std::result::Result<T, smb2::Error>> + Send + 'static,
    {
        let (closing, wire) = (Arc::clone(&self.live.closing), self.wire.clone());
        closing.see_through(&wire, work(self)).await
    }

    async fn write_chunk(self, chunk: Bytes) -> std::result::Result<Self, smb2::Error> {
        self.step(|mut this| async move {
            if let Some(writer) = &mut this.writer
                && let Err(refused) = writer.write_chunk(&chunk).await
            {
                // The library has closed what it could, and its own `Drop`
                // knows whether anything is left to close.
                drop(this.writer.take());
                return Err(refused);
            }
            Ok(this)
        })
        .await
    }

    async fn set_times(self, times: FileTimes) -> std::result::Result<Self, smb2::Error> {
        self.step(|mut this| async move {
            if let Some(writer) = &mut this.writer
                && let Err(refused) = writer.set_times(times).await
            {
                drop(this.writer.take());
                return Err(refused);
            }
            Ok(this)
        })
        .await
    }

    /// Flushes to the server's disk, then closes.
    async fn finish(self) -> std::result::Result<(), smb2::Error> {
        self.step(|mut this| async move {
            if let Some(writer) = this.writer.take() {
                writer.finish().await?;
            }
            Ok(())
        })
        .await
    }

    /// Gives the write up, and waits until the handle is closed.
    async fn abort(self) {
        let _ = self
            .step(|mut this| async move {
                if let Some(writer) = this.writer.take() {
                    writer.abort().await?;
                }
                Ok(())
            })
            .await;
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            self.live.closing.close_later(&self.wire, async move {
                let _ = writer.abort().await;
            });
        }
    }
}

/// The destination of a copy on the server, claimed and not yet whole.
/// Dropped, it is removed once the server has let go of it: the handles of
/// such a copy are the library's own, and the next copy to that path has
/// to wait for them too.
struct Claimed {
    live: Arc<Live>,
    wire: String,
    whole: bool,
}

impl Drop for Claimed {
    fn drop(&mut self) {
        if self.whole {
            return;
        }
        let (live, wire) = (Arc::clone(&self.live), self.wire.clone());
        self.live.closing.close_later(&self.wire, async move {
            let started = std::time::Instant::now();
            let mut conn = live.conn();
            let mut removed = false;
            while started.elapsed() < DEPARTING_WAIT {
                // Once deleted, the name stays until the last handle goes.
                let answer = if removed {
                    live.tree.stat(&mut conn, &wire).await.map(drop)
                } else {
                    live.tree.delete_file(&mut conn, &wire).await
                };
                match answer {
                    Ok(()) if removed => return,
                    Ok(()) => removed = true,
                    Err(refused) => match refused.status().map(|s| s.0) {
                        Some(status::DELETE_PENDING) => removed = true,
                        Some(status::SHARING_VIOLATION) => {}
                        _ => return,
                    },
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
    }
}

#[async_trait]
impl Store for SmbStore {
    fn abilities(&self) -> Abilities {
        self.abilities
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        let wire = self.wire(dir)?;
        let live = self.live().await?;
        let options = ListOptions::new().index_numbers(true);
        let open = {
            let (store, live, dir, wire) =
                (self.clone(), Arc::clone(&live), dir.clone(), wire.clone());
            async move {
                let reader = live
                    .tree
                    .open_directory_reader_with(live.conn(), &wire, options)
                    .await?;
                Ok(Listing {
                    store,
                    live,
                    dir,
                    wire,
                    reader: Some(reader),
                    ready: VecDeque::new(),
                })
            }
        };
        let listing = match live.closing.see_through(&wire, open).await {
            Ok(listing) => listing,
            Err(refused) => {
                // "Not a directory" is said both of a file being listed
                // and of a path that runs through one. Only the first is
                // a conflict; the second is a path that leads nowhere.
                if refused.status().map(|s| s.0) == Some(status::NOT_A_DIRECTORY)
                    && let Some(entry) = self.look(&live, dir, &wire).await?
                    && !entry.is_folder()
                {
                    return Err(not_a_folder(dir));
                }
                return Err(self.fail_reading(&live, refused, dir));
            }
        };
        Ok(Box::pin(stream::unfold(
            listing,
            |mut listing| async move {
                loop {
                    while let Some(raw) = listing.ready.pop_front() {
                        let serial = listing.live.info.volume_serial;
                        if let Some(entry) = convert::listed(&listing.dir, &raw, serial) {
                            return Some((Ok(entry), listing));
                        }
                    }
                    let reader = listing.reader.as_mut()?;
                    match reader.next_batch().await {
                        Ok(Some(batch)) => listing.ready.extend(batch),
                        Ok(None) => return None,
                        Err(refused) => {
                            let failure =
                                listing
                                    .store
                                    .fail_reading(&listing.live, refused, &listing.dir);
                            listing.reader = None;
                            return Some((Err(failure), listing));
                        }
                    }
                }
            },
        )))
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        let wire = self.wire(path)?;
        let live = self.live().await?;
        self.stat_on(&live, path, &wire).await
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        let wire = self.wire(path)?;
        let live = self.live().await?;
        let open = {
            let (live, wire) = (Arc::clone(&live), wire.clone());
            async move {
                let reader = Arc::new(live.tree.open_file_reader(live.conn(), &wire).await?);
                let reading = Reading {
                    reader: Some(Arc::clone(&reader)),
                    live,
                    wire,
                };
                Ok((reader, reading))
            }
        };
        let (reader, reading) = match live.closing.see_through(&wire, open).await {
            Ok(opened) => opened,
            Err(refused) => return Err(self.fail_reading(&live, refused, path)),
        };
        if reader.info().is_link() {
            return Err(Error::unsupported("links are reported, never followed")
                .with_reason(Reason::IsALink)
                .with_path(path));
        }
        if reader.info().is_directory {
            return Err(Error::conflict("a folder cannot be read")
                .with_reason(Reason::IsAFolder)
                .with_path(path));
        }
        let size = reader.size();
        // From here on only `reading` holds it.
        drop(reader);
        let (start, end) = range.map_or((0, size), |range| range.clamp(size));
        // The handle is given back when the last piece has been handed
        // over, not when the caller gets round to dropping the stream: a
        // file read to its end is a file that can be deleted or renamed.
        let reading = Arc::new(std::sync::Mutex::new(Some(reading)));
        let release = {
            let reading = Arc::clone(&reading);
            move || {
                if let Ok(mut held) = reading.lock() {
                    held.take();
                }
            }
        };
        let finished = release.clone();
        let store = self.clone();
        let path = path.clone();
        let offsets = (start..end).step_by(READ_CHUNK as usize);
        let chunks = stream::iter(offsets)
            .map(move |offset| {
                let reader = reading
                    .lock()
                    .ok()
                    .and_then(|held| held.as_ref().and_then(|reading| reading.reader.clone()));
                let length = READ_CHUNK.min(end - offset);
                async move {
                    let piece = match reader {
                        Some(reader) => reader.read_at(offset, length).await,
                        None => Err(smb2::Error::Cancelled),
                    };
                    (piece, length)
                }
            })
            .buffered(READ_AHEAD)
            .scan(false, move |ended, (chunk, wanted)| {
                // After a failure, or a piece cut short by the file
                // shrinking under the read, there is nothing more to say.
                if *ended {
                    return std::future::ready(None);
                }
                let item = match chunk {
                    Ok(bytes) => {
                        if (bytes.len() as u64) < wanted {
                            *ended = true;
                        }
                        Ok(Bytes::from(bytes))
                    }
                    Err(refused) => {
                        *ended = true;
                        Err(store.fail_reading(&live, refused, &path))
                    }
                };
                if *ended {
                    release();
                }
                std::future::ready(Some(item))
            })
            .map(Some)
            // Runs once, when everything before it has been taken.
            .chain(stream::once(async move {
                finished();
                None
            }))
            .filter_map(|item| {
                std::future::ready(
                    item.filter(|item| !matches!(item, Ok(bytes) if bytes.is_empty())),
                )
            });
        Ok(Box::pin(chunks))
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        if path.is_root() {
            return Err(Error::conflict("the location's root is a folder")
                .with_reason(Reason::IsAFolder)
                .with_path(path));
        }
        let exclusive = match &options.precondition {
            Precondition::None => false,
            Precondition::Absent => true,
            Precondition::Version(_) => {
                return Err(
                    Error::missing_ability("check a file's version before replacing it")
                        .with_path(path),
                );
            }
            // A precondition this build does not know is one it cannot
            // honour.
            #[allow(unreachable_patterns)]
            _ => {
                return Err(Error::missing_ability("check this precondition").with_path(path));
            }
        };
        let wire = self.wire(path)?;
        let live = self.live().await?;
        live.closing.settle(&[&wire]).await;

        let mut writer = match self.open_writer(&live, &wire, exclusive).await {
            Ok(writer) => writer,
            Err(refused) if missing_parent(&refused) => {
                if let Some(parent) = path.parent() {
                    self.make_folders(&live, &parent).await?;
                }
                match self.open_writer(&live, &wire, exclusive).await {
                    Ok(writer) => writer,
                    Err(refused) => return Err(self.fail(&live, refused, path)),
                }
            }
            Err(refused) => return Err(self.fail(&live, refused, path)),
        };

        let expected = options.expected_size;
        let mut written: u64 = 0;
        let mut content = body.into_stream();
        while let Some(chunk) = content.next().await {
            let chunk = match chunk {
                Ok(chunk) => chunk,
                Err(source_failed) => {
                    writer.abort().await;
                    return Err(source_failed);
                }
            };
            written = written.saturating_add(chunk.len() as u64);
            if expected.is_some_and(|expected| written > expected) {
                writer.abort().await;
                return Err(size_mismatch(expected, written, true, path));
            }
            writer = match writer.write_chunk(chunk).await {
                Ok(writer) => writer,
                Err(refused) => return Err(self.fail(&live, refused, path)),
            };
        }
        if expected.is_some_and(|expected| written != expected) {
            writer.abort().await;
            return Err(size_mismatch(expected, written, false, path));
        }
        if let Some(time) = options.modified {
            // On the writer's own handle, before it closes: a time set by
            // path while the handle is open is overwritten by the close.
            let times = FileTimes::new().set_modified(SystemTime::from(time));
            writer = match writer.set_times(times).await {
                Ok(writer) => writer,
                Err(refused) => return Err(self.fail(&live, refused, path)),
            };
        }
        // Flushes to the server's disk, then closes.
        if let Err(refused) = writer.finish().await {
            return Err(self.fail(&live, refused, path));
        }
        self.stat_on(&live, path, &wire).await
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.wire(path)?;
        let live = self.live().await?;
        self.make_folders(&live, path).await
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        if path.is_root() {
            return Err(Error::unsupported("the location's root cannot be deleted").with_path(path));
        }
        let wire = self.wire(path)?;
        let live = self.live().await?;
        live.closing.settle(&[&wire]).await;
        let mut conn = live.conn();
        let refused = match live.tree.delete_file(&mut conn, &wire).await {
            Ok(()) => return Ok(()),
            Err(refused) => refused,
        };
        if refused.status().map(|s| s.0) != Some(status::FILE_IS_A_DIRECTORY) {
            return Err(self.fail_reading(&live, refused, path));
        }
        // It is a folder, or a link that stands for one.
        let started = std::time::Instant::now();
        loop {
            let refused = match live.tree.delete_directory(&mut conn, &wire).await {
                Ok(()) => return Ok(()),
                Err(refused) => refused,
            };
            // A file deleted while anyone still has it open is only
            // *marked*: it goes when the last handle closes, and until then
            // the folder is "not empty". A folder whose every entry is on
            // its way out is given a moment; one with anything real in it
            // is refused at once.
            if refused.status().map(|s| s.0) == Some(status::DIRECTORY_NOT_EMPTY)
                && started.elapsed() < DEPARTING_WAIT
                && self.holds_only_the_departing(&live, path).await
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            return Err(self.fail(&live, refused, path));
        }
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if from.is_root() || to.is_root() {
            return Err(Error::unsupported("the location's root cannot be renamed").with_path(from));
        }
        let from_wire = self.wire(from)?;
        let to_wire = self.wire(to)?;
        if from != to && self.is_within(to, from) && to.depth() > from.depth() {
            return Err(Error::unsupported("a folder cannot be moved into itself").with_path(to));
        }
        let live = self.live().await?;
        live.closing.settle(&[&from_wire, &to_wire]).await;
        let mut conn = live.conn();
        if from == to {
            return self.stat_on(&live, to, &to_wire).await;
        }
        match live.tree.rename(&mut conn, &from_wire, &to_wire).await {
            Ok(()) => {}
            Err(refused)
                if error::judge(&refused).kind == ErrorKind::NotFound
                    || missing_parent(&refused) =>
            {
                // Either the source is missing or the destination's folder
                // is. The server's answer does not say which.
                if self.look(&live, from, &from_wire).await?.is_none() {
                    return Err(Error::not_found_at(from).with_source(refused));
                }
                if let Some(parent) = to.parent() {
                    self.make_folders(&live, &parent).await?;
                }
                if let Err(refused) = live.tree.rename(&mut conn, &from_wire, &to_wire).await {
                    return Err(self.fail(&live, refused, to));
                }
            }
            Err(refused) => {
                let at = if error::judge(&refused).reason == Some(Reason::AlreadyExists) {
                    to
                } else {
                    from
                };
                return Err(self.fail(&live, refused, at));
            }
        }
        self.stat_on(&live, to, &to_wire).await
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if !self.abilities.has(Ability::Copy) {
            return Err(Error::missing_ability("copy inside the share").with_path(from));
        }
        let from_wire = self.wire(from)?;
        let to_wire = self.wire(to)?;
        let live = self.live().await?;
        live.closing.settle(&[&from_wire, &to_wire]).await;
        let source = self.stat_on(&live, from, &from_wire).await?;
        match source.kind {
            EntryKind::File => {}
            EntryKind::Folder => {
                return Err(Error::conflict("a folder cannot be copied in one step")
                    .with_reason(Reason::IsAFolder)
                    .with_path(from));
            }
            _ => {
                return Err(Error::unsupported("links are reported, never followed")
                    .with_reason(Reason::IsALink)
                    .with_path(from));
            }
        }
        // Claim the destination first, refusing one that exists, so that
        // the copy below can never replace someone else's file.
        let claim = match self.open_writer(&live, &to_wire, true).await {
            Ok(claim) => claim,
            Err(refused) if missing_parent(&refused) => {
                if let Some(parent) = to.parent() {
                    self.make_folders(&live, &parent).await?;
                }
                match self.open_writer(&live, &to_wire, true).await {
                    Ok(claim) => claim,
                    Err(refused) => return Err(self.fail(&live, refused, to)),
                }
            }
            Err(refused) => return Err(self.fail(&live, refused, to)),
        };
        if let Err(refused) = claim.finish().await {
            return Err(self.fail(&live, refused, to));
        }
        let mut claimed = Claimed {
            live: Arc::clone(&live),
            wire: to_wire.clone(),
            whole: false,
        };
        let mut conn = live.conn();
        let copied = live
            .tree
            .server_side_copy_file(&mut conn, &from_wire, &to_wire)
            .await;
        let stamped = match copied {
            Ok(_) => match source.modified {
                Some(time) => {
                    let times = FileTimes::new().set_modified(SystemTime::from(time));
                    live.tree.set_times(&mut conn, &to_wire, times).await
                }
                None => Ok(()),
            },
            Err(refused) => Err(refused),
        };
        if let Err(refused) = stamped {
            // Do not leave the empty or half-made claim behind.
            let removed = live.tree.delete_file(&mut conn, &to_wire).await;
            claimed.whole = removed.is_ok();
            let failure = self.fail(&live, refused, from);
            return Err(if failure.kind() == ErrorKind::Unsupported {
                failure.with_reason(Reason::MissingAbility)
            } else {
                failure
            });
        }
        claimed.whole = true;
        self.stat_on(&live, to, &to_wire).await
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        let wire = self.wire(path)?;
        let live = self.live().await?;
        let mut conn = live.conn();
        let times = FileTimes::new().set_modified(SystemTime::from(time));
        if let Err(refused) = live.tree.set_times(&mut conn, &wire, times).await {
            return Err(self.fail_reading(&live, refused, path));
        }
        self.stat_on(&live, path, &wire).await
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        // SMB has change notices (SPEC §8.3: "used later"). They are a
        // hint while connected, not a feed that can be resumed.
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        let live = self.live().await?;
        let mut conn = live.conn();
        match live.tree.fs_info(&mut conn).await {
            Ok(info) => Ok(Usage::new(
                Some(info.total_bytes.saturating_sub(info.total_free_bytes)),
                Some(info.free_bytes),
                Some(info.total_bytes),
            )),
            Err(refused) => Err(self.fail(&live, refused, &RelPath::root())),
        }
    }

    async fn probe(&self) -> Result<ProbeReport> {
        let mut report = crate::probe::run(self).await?;
        let info = self.session().await?;
        report.notes.push(format!(
            "{} at {}{}; {}; {}{}",
            info.dialect,
            info.address,
            if info.away { " (away address)" } else { "" },
            if info.signed { "signed" } else { "not signed" },
            if info.encrypted {
                "encrypted"
            } else {
                "not encrypted"
            },
            if info.guest { "; guest session" } else { "" },
        ));
        if info.volume_serial == 0 {
            report.notes.push(
                "the server gives no volume serial number; stable IDs rest on index numbers alone"
                    .to_owned(),
            );
        }
        Ok(report)
    }
}

fn size_mismatch(expected: Option<u64>, written: u64, at_least: bool, path: &RelPath) -> Error {
    Error::corrupt(format!(
        "the content was {}{written} bytes where {} were promised",
        if at_least { "at least " } else { "" },
        expected.unwrap_or_default(),
    ))
    .with_reason(Reason::SizeMismatch)
    .with_path(path)
}

/// Names on the wire (SPEC §6.5: Ferry never rewrites a name to make it
/// fit).
///
/// SMB takes its name syntax from Windows. The client library works around
/// that the way macOS does, by swapping each forbidden character for one
/// in Unicode's private-use area on the way out and swapping back on the
/// way in. That is a rewrite, and Ferry's rule is that it makes none. So:
///
/// * [`check`] refuses a path the library would have to rewrite. With the
///   name-rules layer in place (ARCHITECTURE §6.4) such a path never gets
///   this far; the check is here so that the rule holds without it.
/// * [`literal`] undoes the library's swapping-back in listings, so that
///   an entry carries the name the server really stores. A file that a Mac
///   saved as `What?.txt` is listed with U+F025 where the question mark
///   was, which is what is on the server, and it can be read, renamed and
///   deleted under that name.
///
/// One gap is inherent to the library's scheme: a name on the server with
/// U+F028 or U+F029 (a mapped trailing space or dot) somewhere *other
/// than* its end is handed over with a plain space or dot there, and
/// cannot be told from one stored that way. Only a client that maps names
/// differently from macOS can create such a name.
pub(super) mod wire {
    use std::borrow::Cow;

    use crate::ability::NameRules;
    use crate::error::{Error, Reason, Result};
    use crate::path::RelPath;

    /// The names the client library would rewrite: exactly the characters
    /// and endings in SPEC §6.5's first row.
    const RULES: NameRules = NameRules {
        forbid_reserved_characters: true,
        forbid_control_characters: true,
        forbid_trailing_dot_or_space: true,
        ..NameRules::unrestricted()
    };

    /// Refuses a path that SMB cannot carry as written.
    pub(crate) fn check(path: &RelPath) -> Result<()> {
        RULES.check_path(path).map_err(|violation| {
            Error::unsupported("SMB cannot carry this name as written")
                .with_reason(Reason::Name(violation))
                .with_path(path)
        })
    }

    /// The name the server stores, given the name the library reports.
    pub(crate) fn literal(reported: &str) -> Cow<'_, str> {
        smb2::encode_name(reported)
    }
}

/// From the client library's records to Ferry's [`Entry`].
pub(super) mod convert {
    use super::{
        DirectoryEntry, Entry, EntryKind, FileAttributes, RelPath, StoreId, Timestamp, wire,
    };

    /// The facts an entry is made from, whichever call supplied them.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Raw {
        pub(crate) is_directory: bool,
        pub(crate) is_link: bool,
        pub(crate) size: u64,
        /// 100-nanosecond steps since 1601; zero for "not known".
        pub(crate) modified: u64,
        pub(crate) attributes: u32,
        pub(crate) index_number: Option<u64>,
    }

    /// Milliseconds between 1601-01-01 and 1970-01-01.
    const EPOCH_GAP_MS: i64 = 11_644_473_600_000;

    /// A Windows file time as a [`Timestamp`]. Zero means the server did
    /// not say.
    pub(crate) fn timestamp(filetime: u64) -> Option<Timestamp> {
        if filetime == 0 {
            return None;
        }
        let millis = i64::try_from(filetime / 10_000).unwrap_or(i64::MAX);
        Some(Timestamp::from_millis(millis.saturating_sub(EPOCH_GAP_MS)))
    }

    /// The stable ID of SPEC §8.3: the share's volume serial number and
    /// the file's index number. A server that reports index zero has no
    /// index numbers, and then there is no ID.
    pub(crate) fn store_id(volume_serial: u32, index_number: Option<u64>) -> Option<StoreId> {
        match index_number {
            Some(index) if index != 0 => {
                Some(StoreId::new(format!("{volume_serial:08x}-{index:016x}")))
            }
            _ => None,
        }
    }

    pub(crate) fn entry(path: RelPath, raw: &Raw, volume_serial: u32) -> Entry {
        let kind = if raw.is_link {
            EntryKind::Link
        } else if raw.is_directory {
            EntryKind::Folder
        } else {
            EntryKind::File
        };
        let attributes = FileAttributes(raw.attributes);
        // SPEC §17.4: hidden means a name beginning with a dot, or the
        // hidden or system flag.
        let hidden = path.name().starts_with('.')
            || attributes.is_hidden()
            || raw.attributes & FileAttributes::SYSTEM != 0;
        Entry::new(path, kind)
            .with_size((kind == EntryKind::File).then_some(raw.size))
            .with_modified(timestamp(raw.modified))
            .with_store_id(store_id(volume_serial, raw.index_number))
            .with_hidden(hidden)
            .with_read_only(attributes.is_readonly())
    }

    /// One line of a listing as an entry, or `None` for the lines that are
    /// not entries: `.`, `..`, and a name that cannot be a path segment.
    pub(crate) fn listed(dir: &RelPath, raw: &DirectoryEntry, volume_serial: u32) -> Option<Entry> {
        if raw.name == "." || raw.name == ".." {
            return None;
        }
        let path = dir.join(wire::literal(&raw.name)).ok()?;
        Some(entry(
            path,
            &Raw {
                is_directory: raw.is_directory,
                is_link: raw.is_link(),
                size: raw.size,
                modified: raw.modified.0,
                attributes: raw.attributes.0,
                index_number: raw.index_number,
            },
            volume_serial,
        ))
    }
}
