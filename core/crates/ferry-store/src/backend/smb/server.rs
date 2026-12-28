//! Every share of an SMB server as one store (SPEC §8.11).
//!
//! The top of the store lists the shares the signed-in account can open,
//! as folders; a path is `<share>/<the rest>`. Everything below a share is
//! that share's own [`SmbStore`], on the one connection the server's
//! stores have in common: a share is opened the first time it is used and
//! kept.
//!
//! # The rules
//!
//! * **What is listed.** Disk shares only: never `IPC$`, a printer or a
//!   device. Of those, only the ones this account can open: each is
//!   opened to find out, and one that refuses is left out of the list
//!   rather than failing it. A share the server hides (a name ending in
//!   `$`, such as `C$`) is listed when it can be opened, and marked
//!   hidden, so it is seen exactly when hidden files are.
//! * **A share that is not listed can still be named.** A path that
//!   begins with a share's name is tried whether or not the share was
//!   listed, and answers what the server answers: `NotFound` for a share
//!   that does not exist, `Permission` for one that refuses this account.
//! * **The top holds shares and nothing else.** Nothing can be made,
//!   renamed or deleted there: `Unsupported`, reason
//!   [`ShareLevel`](Reason::ShareLevel).
//! * **Between two shares** a rename cannot be one step, and the server's
//!   own copy reaches only inside a share. So a copy from one share to
//!   another is read from the one and written to the other, and a move is
//!   that copy followed by deleting the source, file by file, a source
//!   deleted only once its copy is whole. Inside one share both are the
//!   share's own.
//! * **Under the layers, the work between shares is done above them.**
//!   The timeout layer gives a rename thirty seconds, which is right for
//!   a rename and wrong for a film read from one share and written to
//!   another. [`SmbServer::above_layers`] wraps the layered store so that
//!   such a move is made of reads, writes and deletes the layers see one
//!   by one, each timed by its own progress.
//! * **Abilities are declared for the whole.** Free space belongs to a
//!   share, so the store as a whole does not declare [`Ability::Usage`]
//!   ([`SmbServer::share_store`] gives a share's own store, which does).
//!   Names are declared case-blind, the safe answer where shares may
//!   differ. A sync never runs on this store: its side is a folder of one
//!   share, opened as that share's [`SmbStore`] and probed by itself.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::{StreamExt, stream};

use super::config::SmbConfig;
use super::session::{Sessions, SmbShare, share_key};
use super::{SmbStore, wire};
use crate::ability::{Abilities, Ability};
use crate::body::{Body, ByteRange, ByteStream, EntryStream};
use crate::entry::{Entry, EntryKind, Timestamp};
use crate::error::{Error, ErrorKind, Reason, Result};
use crate::path::RelPath;
use crate::store::{
    ChangeCursor, ChangePage, Direct, DirectRequest, ProbeReport, Store, StoreExt, Thumbnail,
    Usage, WriteOptions,
};
use crate::walk::walk_by_listing;

/// How long a share that refused to open is left out of the list without
/// asking again. Listing the top opens every share to see which admit
/// this account; a server that records refused attempts should not get
/// one for every look at the list. Naming the share in a path always
/// asks.
const REFUSAL_REMEMBERED: Duration = Duration::from_secs(60);

/// Where the shares come from. The wire, or a test's stand-in.
#[async_trait]
pub(super) trait Shares: fmt::Debug + Send + Sync + 'static {
    /// Proves the address and the sign-in without opening a share.
    async fn signed_in(&self) -> Result<()>;
    /// The disk shares the server lists, hidden ones included and marked.
    async fn offered(&self) -> Result<Vec<SmbShare>>;
    /// The store of a share's top folder. Does not connect.
    fn open(&self, share: &str) -> Arc<dyn Store>;
}

struct Wire(Arc<Sessions>);

impl fmt::Debug for Wire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Wire")
            .field(&self.0.config().addresses())
            .finish()
    }
}

#[async_trait]
impl Shares for Wire {
    async fn signed_in(&self) -> Result<()> {
        self.0.signed_in().await
    }

    async fn offered(&self) -> Result<Vec<SmbShare>> {
        self.0.shares().await
    }

    fn open(&self, share: &str) -> Arc<dyn Store> {
        Arc::new(SmbStore::on(
            Arc::clone(&self.0),
            Arc::from(share),
            RelPath::root(),
        ))
    }
}

/// Every share of one SMB server, as one store (SPEC §8.11).
///
/// Cheap to clone; clones, and every store from
/// [`share_store`](Self::share_store), share one connection.
///
/// ```no_run
/// # async fn demo() -> ferry_store::Result<()> {
/// use ferry_store::backend::smb::{SmbConfig, SmbCredentials, SmbServer};
/// use ferry_store::{RelPath, Store, StoreExt};
///
/// let config = SmbConfig::server("nas.local")
///     .with_credentials(SmbCredentials::account("alice", "secret"));
/// let server = SmbServer::new(config);
/// // The shares this account can open, as folders.
/// let shares = server.list_all(&RelPath::root()).await?;
/// // A path begins with a share's name.
/// let photos = server.list_all(&RelPath::new("media/photos")?).await?;
/// // One side of a sync is a folder of one share, as a store of its own.
/// let side = server.share_store("media", RelPath::new("photos")?);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct SmbServer {
    shares: Arc<dyn Shares>,
    /// `None` only for a test's stand-in.
    sessions: Option<Arc<Sessions>>,
    /// The shares that refused to open, by [`share_key`], and when.
    refused: Arc<Mutex<HashMap<String, Instant>>>,
}

/// A path on the server, taken apart.
enum Place {
    /// The top, where the shares are.
    Top,
    /// A share (`rest` is the root) or something inside one.
    In { share: String, rest: RelPath },
}

fn place(path: &RelPath) -> Place {
    let mut segments = path.segments();
    match segments.next() {
        None => Place::Top,
        Some(share) => Place::In {
            share: share.to_owned(),
            // Segments of a valid path make a valid path.
            rest: RelPath::from_segments(segments).unwrap_or_else(|_| RelPath::root()),
        },
    }
}

/// A share's name as a path of one segment.
fn share_path(share: &str) -> RelPath {
    RelPath::root()
        .join(share)
        .unwrap_or_else(|_| RelPath::root())
}

/// The refusal for anything that would change the top level.
fn share_level(path: &RelPath, words: &str) -> Error {
    Error::unsupported(words)
        .with_reason(Reason::ShareLevel)
        .with_path(path)
}

const NOT_MADE_HERE: &str = "A share cannot be made here; make folders inside a share.";
const NOT_PUT_HERE: &str = "A file cannot be put here; put it inside a share.";
const NOT_RENAMED: &str = "A share cannot be renamed or moved from here.";
const NOT_DELETED: &str = "A share cannot be deleted from here.";

/// An error of a share's store, with its path as this store knows it. A
/// share that is missing or refuses the account says so without a path
/// (it is the share's door that answered): that names the share.
fn outward(prefix: &RelPath, error: Error) -> Error {
    match error.path().cloned() {
        Some(path) => error.with_path(&prefix.join_path(&path)),
        None if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Permission) => {
            error.with_path(prefix)
        }
        None => error,
    }
}

fn entries(prefix: RelPath, inner: EntryStream) -> EntryStream {
    Box::pin(inner.map(move |item| match item {
        Ok(entry) => {
            let path = prefix.join_path(&entry.path);
            Ok(entry.at(path))
        }
        Err(error) => Err(outward(&prefix, error)),
    }))
}

/// Whether a share's answer to being opened means "not for this account"
/// rather than "the server cannot be asked just now".
fn is_refusal(error: &Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Permission | ErrorKind::NotFound | ErrorKind::Auth | ErrorKind::Unsupported
    )
}

impl SmbServer {
    /// A store for every share of the server in `config`, not connected
    /// yet: the first call dials. The share and the root in `config` are
    /// not used.
    #[must_use]
    pub fn new(config: SmbConfig) -> Self {
        let sessions = Arc::new(Sessions::new(config));
        Self {
            shares: Arc::new(Wire(Arc::clone(&sessions))),
            sessions: Some(sessions),
            refused: Arc::default(),
        }
    }

    /// A server whose shares come from `shares`, for tests.
    #[cfg(test)]
    pub(super) fn over(shares: Arc<dyn Shares>) -> Self {
        Self {
            shares,
            sessions: None,
            refused: Arc::default(),
        }
    }

    /// Connects and signs in, so that a wrong password or an unreachable
    /// host is reported now rather than at the first use. No share is
    /// opened.
    ///
    /// # Errors
    ///
    /// `Auth` for refused credentials; `Unreachable` when no address
    /// answers; `Unsupported` when encryption is required and the server
    /// has none.
    pub async fn connect(config: SmbConfig) -> Result<Self> {
        let server = Self::new(config);
        server.shares.signed_in().await?;
        Ok(server)
    }

    /// What the store declares (see the module's rules): what an SMB
    /// share usually can, less free space, which belongs to a share.
    #[must_use]
    pub fn usual_abilities() -> Abilities {
        SmbStore::usual_abilities().without(Ability::Usage)
    }

    /// The folder `root` of the share `share` as a store of its own, on
    /// this server's connection. Its paths have no share in them, and it
    /// is in every way the store of a connection to that one share: this
    /// is what one side of a sync is (SPEC §8.11).
    ///
    /// # Panics
    ///
    /// Never for a server made by [`new`](Self::new) or
    /// [`connect`](Self::connect).
    #[must_use]
    pub fn share_store(&self, share: &str, root: RelPath) -> SmbStore {
        let sessions = self
            .sessions
            .as_ref()
            .map_or_else(|| unreachable!("a stand-in has no wire"), Arc::clone);
        SmbStore::on(sessions, Arc::from(share), root)
    }

    /// Wraps this server's store, once it is under the layers of
    /// ARCHITECTURE §6.4, so that a copy or a move between two shares is
    /// carried out above them.
    ///
    /// Without this the whole of such a move is one `rename` to the
    /// timeout layer, cut off after its allowance however well it is
    /// going, and tried again by the retry layer over what the first try
    /// left. With it the move is made of the layered store's own reads,
    /// writes and deletes: a read is timed piece by piece, a write by the
    /// pieces it takes, and each is retried by its own rule. Everything
    /// else passes straight through.
    #[must_use]
    pub fn above_layers(layered: Arc<dyn Store>) -> Arc<dyn Store> {
        Arc::new(Across { inner: layered })
    }

    /// How many times a connection has been made: one, plus one for every
    /// drop recovered from. For Diagnostics and tests.
    #[must_use]
    pub fn connections_made(&self) -> u64 {
        self.sessions.as_ref().map_or(0, |s| s.connects())
    }

    /// How many times a share has been opened on the connection. A share
    /// is opened once and kept, so this grows only with new shares and
    /// after a drop. For Diagnostics and tests.
    #[must_use]
    pub fn shares_opened(&self) -> u64 {
        self.sessions.as_ref().map_or(0, |s| s.tree_connects())
    }

    /// Closes the connection. The next call opens a new one.
    pub async fn disconnect(&self) {
        if let Some(sessions) = &self.sessions {
            sessions.close().await;
        }
    }

    // --- shares ----------------------------------------------------------

    fn refusals(&self) -> std::sync::MutexGuard<'_, HashMap<String, Instant>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The store of a share, after checking its name can go on the wire.
    fn share(&self, share: &str) -> Result<Arc<dyn Store>> {
        wire::check(&share_path(share))?;
        Ok(self.shares.open(share))
    }

    /// The entry a share is listed as.
    fn share_entry(name: &str) -> Entry {
        Entry::folder(share_path(name))
            .with_share(true)
            .with_hidden(name.ends_with('$'))
    }

    /// Opens a share to see whether this account may. `Ok(false)`: it may
    /// not, or the share is not there.
    async fn admits(&self, name: &str) -> Result<bool> {
        let key = share_key(name);
        let store = self.share(name)?;
        match store.stat(&RelPath::root()).await {
            Ok(top) => {
                self.refusals().remove(&key);
                Ok(top.is_folder())
            }
            Err(error) if is_refusal(&error) => {
                self.refusals().insert(key, Instant::now());
                Ok(false)
            }
            Err(error) => Err(outward(&share_path(name), error)),
        }
    }

    /// The shares this account can open, in name order.
    async fn openable(&self) -> Result<Vec<Entry>> {
        let offered = self.shares.offered().await.map_err(|error| {
            if error.kind() == ErrorKind::Permission {
                Error::permission(
                    "This server does not let this account list its shares. \
                     Name one share in the connection instead.",
                )
                .with_reason(Reason::SharesNotListed)
                .with_path(&RelPath::root())
                .with_source(error)
            } else {
                error
            }
        })?;
        let mut found = Vec::with_capacity(offered.len());
        for share in offered {
            // A name that cannot be a path segment cannot be reached.
            if RelPath::root().join(&share.name).is_err()
                || wire::check(&share_path(&share.name)).is_err()
            {
                continue;
            }
            let lately_refused = self
                .refusals()
                .get(&share_key(&share.name))
                .is_some_and(|when| when.elapsed() < REFUSAL_REMEMBERED);
            if lately_refused {
                continue;
            }
            if self.admits(&share.name).await? {
                found.push(Self::share_entry(&share.name).with_hidden(share.hidden));
            }
        }
        Ok(found)
    }

    // --- between two shares ------------------------------------------------

    /// Copies one file from one share to another by reading and writing.
    /// The destination must not exist. `from` and `to` are the paths
    /// inside their shares.
    async fn carry(
        source: &Entry,
        from: (&Arc<dyn Store>, &RelPath),
        to: (&Arc<dyn Store>, &RelPath),
    ) -> Result<Entry> {
        let content = from.0.read(from.1, None).await?;
        let mut options = WriteOptions::new().if_absent();
        if let Some(size) = source.size {
            options = options.expect_size(size);
        }
        if let Some(modified) = source.modified {
            options = options.modified(modified);
        }
        match to.0.write(to.1, Body::from_stream(content), options).await {
            Ok(written) => Ok(written),
            Err(error) => {
                // What was made and not finished is ours to take away. A
                // name that was taken already is someone else's.
                if error.reason() != Some(Reason::AlreadyExists) {
                    let _ = to.0.delete(to.1).await;
                }
                Err(error)
            }
        }
    }

    /// Whether the file at `path` is still the one `seen`.
    async fn unchanged(store: &Arc<dyn Store>, path: &RelPath, seen: &Entry) -> Result<bool> {
        let now = store.stat(path).await?;
        Ok(now.kind == seen.kind && now.size == seen.size && now.modified == seen.modified)
    }

    /// Moves a file or a folder from one share to another: copy, then
    /// delete the source. Nothing of the source is deleted until all of
    /// it has been copied, and a source file that changed after it was
    /// copied is left where it is.
    async fn move_across(
        from: (&Arc<dyn Store>, &RelPath),
        to: (&Arc<dyn Store>, &RelPath),
    ) -> Result<()> {
        let (src, from_path) = from;
        let (dst, to_path) = to;
        let source = src.stat(from_path).await?;
        if dst.try_stat(to_path).await?.is_some() {
            return Err(Error::conflict("something already has that name")
                .with_reason(Reason::AlreadyExists)
                .with_path(to_path));
        }
        match source.kind {
            EntryKind::File => {
                Self::carry(&source, (src, from_path), (dst, to_path)).await?;
                if !Self::unchanged(src, from_path, &source).await? {
                    let _ = dst.delete(to_path).await;
                    return Err(Error::conflict("the file changed while it was being moved")
                        .with_path(from_path));
                }
                if let Err(error) = src.delete(from_path).await {
                    let _ = dst.delete(to_path).await;
                    return Err(error);
                }
                return Ok(());
            }
            EntryKind::Folder => {}
            _ => {
                return Err(Error::unsupported("links are reported, never followed")
                    .with_reason(Reason::IsALink)
                    .with_path(from_path));
            }
        }

        // A folder: everything below it, parents before children.
        let mut below = src.walk_all(from_path).await?;
        below.sort_by(|a, b| {
            a.path
                .depth()
                .cmp(&b.path.depth())
                .then(a.path.cmp(&b.path))
        });
        if let Some(odd) = below
            .iter()
            .find(|entry| !matches!(entry.kind, EntryKind::File | EntryKind::Folder))
        {
            return Err(
                Error::unsupported("the folder holds something that cannot be copied")
                    .with_reason(Reason::IsALink)
                    .with_path(&odd.path),
            );
        }
        let target_of = |entry: &Entry| -> Result<RelPath> {
            entry
                .path
                .strip_prefix(from_path)
                .map(|tail| to_path.join_path(&tail))
                .ok_or_else(|| Error::internal("a walk left its folder").with_path(&entry.path))
        };

        // What this call made at the destination, in the order made, so
        // that a failure takes away exactly that and nothing else.
        let mut made: Vec<RelPath> = Vec::with_capacity(below.len() + 1);
        let copied: Result<()> = async {
            dst.create_dir(to_path).await?;
            made.push(to_path.clone());
            for entry in &below {
                let target = target_of(entry)?;
                if entry.is_folder() {
                    dst.create_dir(&target).await?;
                } else {
                    Self::carry(entry, (src, &entry.path), (dst, &target)).await?;
                }
                made.push(target);
            }
            Ok(())
        }
        .await;
        if let Err(error) = copied {
            for path in made.iter().rev() {
                // A folder someone else has put something in stays.
                let _ = dst.delete(path).await;
            }
            return Err(error);
        }

        // All of it is across. Now the source goes: files first, then the
        // folders from the deepest up. A file that changed since it was
        // copied stays, and so do the folders above it.
        let mut first_failure = Ok(());
        let mut keep = |failure: Error| {
            if first_failure.is_ok() {
                first_failure = Err(failure);
            }
        };
        for entry in below.iter().filter(|entry| entry.is_file()) {
            match Self::unchanged(src, &entry.path, entry).await {
                Ok(true) => {
                    if let Err(error) = src.delete(&entry.path).await
                        && !error.is_not_found()
                    {
                        keep(error);
                    }
                }
                Ok(false) => keep(
                    Error::conflict("the file changed while it was being moved")
                        .with_path(&entry.path),
                ),
                Err(error) if error.is_not_found() => {}
                Err(error) => keep(error),
            }
        }
        for entry in below.iter().rev().filter(|entry| entry.is_folder()) {
            if let Err(error) = src.delete(&entry.path).await
                && !error.is_not_found()
            {
                keep(error);
            }
        }
        if let Err(error) = src.delete(from_path).await
            && !error.is_not_found()
        {
            keep(error);
        }
        first_failure
    }
}

#[async_trait]
impl Store for SmbServer {
    fn abilities(&self) -> Abilities {
        Self::usual_abilities()
    }

    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        match place(dir) {
            Place::Top => {
                let shares = self.openable().await?;
                Ok(Box::pin(stream::iter(shares.into_iter().map(Ok))))
            }
            Place::In { share, rest } => {
                let prefix = share_path(&share);
                let inner = self
                    .share(&share)?
                    .list(&rest)
                    .await
                    .map_err(|error| outward(&prefix, error))?;
                Ok(entries(prefix, inner))
            }
        }
    }

    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        walk_by_listing(Arc::new(self.clone()), dir).await
    }

    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        match place(path) {
            Place::Top => {
                self.shares.signed_in().await?;
                Ok(Entry::folder(RelPath::root()))
            }
            Place::In { share, rest } => {
                let prefix = share_path(&share);
                let found = self
                    .share(&share)?
                    .stat(&rest)
                    .await
                    .map_err(|error| outward(&prefix, error))?;
                if rest.is_root() {
                    self.refusals().remove(&share_key(&share));
                    return Ok(Self::share_entry(&share));
                }
                let path = prefix.join_path(&found.path);
                Ok(found.at(path))
            }
        }
    }

    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        match place(path) {
            Place::Top => Err(Error::conflict("a folder cannot be read")
                .with_reason(Reason::IsAFolder)
                .with_path(path)),
            Place::In { share, rest } => {
                let prefix = share_path(&share);
                let inner = self
                    .share(&share)?
                    .read(&rest, range)
                    .await
                    .map_err(|error| outward(&prefix, error))?;
                Ok(Box::pin(inner.map(move |piece| {
                    piece.map_err(|error| outward(&prefix, error))
                })))
            }
        }
    }

    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        match place(path) {
            Place::In { share, rest } if !rest.is_root() => {
                let prefix = share_path(&share);
                match self.share(&share)?.write(&rest, body, options).await {
                    Ok(written) => {
                        let path = prefix.join_path(&written.path);
                        Ok(written.at(path))
                    }
                    Err(error) => Err(outward(&prefix, error)),
                }
            }
            _ => Err(share_level(path, NOT_PUT_HERE)),
        }
    }

    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        match place(path) {
            // Asking for a folder that is there is not an error.
            Place::Top => Ok(()),
            Place::In { share, rest } if rest.is_root() => {
                match self.share(&share)?.stat(&rest).await {
                    Ok(_) => Ok(()),
                    Err(error) if error.is_not_found() => Err(share_level(path, NOT_MADE_HERE)),
                    Err(error) => Err(outward(&share_path(&share), error)),
                }
            }
            Place::In { share, rest } => self
                .share(&share)?
                .create_dir(&rest)
                .await
                .map_err(|error| outward(&share_path(&share), error)),
        }
    }

    async fn delete(&self, path: &RelPath) -> Result<()> {
        match place(path) {
            Place::In { share, rest } if !rest.is_root() => self
                .share(&share)?
                .delete(&rest)
                .await
                .map_err(|error| outward(&share_path(&share), error)),
            _ => Err(share_level(path, NOT_DELETED)),
        }
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let (
            Place::In { share, rest },
            Place::In {
                share: to_share,
                rest: to_rest,
            },
        ) = (place(from), place(to))
        else {
            return Err(share_level(from, NOT_RENAMED));
        };
        if rest.is_root() {
            return Err(share_level(from, NOT_RENAMED));
        }
        if to_rest.is_root() {
            return Err(share_level(to, NOT_MADE_HERE));
        }
        let prefix = share_path(&to_share);
        let source = self.share(&share)?;
        if share_key(&share) == share_key(&to_share) {
            return match source.rename(&rest, &to_rest).await {
                Ok(moved) => {
                    let path = prefix.join_path(&moved.path);
                    Ok(moved.at(path))
                }
                Err(error) => Err(outward(&prefix, error)),
            };
        }
        let target = self.share(&to_share)?;
        Self::move_across((&source, &rest), (&target, &to_rest))
            .await
            .map_err(|error| {
                // The error names a path in one share or the other; which
                // one is not kept, so name the place the move was to.
                error.with_path(to)
            })?;
        let moved = target
            .stat(&to_rest)
            .await
            .map_err(|error| outward(&prefix, error))?;
        let path = prefix.join_path(&moved.path);
        Ok(moved.at(path))
    }

    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        let (
            Place::In { share, rest },
            Place::In {
                share: to_share,
                rest: to_rest,
            },
        ) = (place(from), place(to))
        else {
            return Err(share_level(to, NOT_PUT_HERE));
        };
        if to_rest.is_root() {
            return Err(share_level(to, NOT_PUT_HERE));
        }
        let from_prefix = share_path(&share);
        let prefix = share_path(&to_share);
        let source = self.share(&share)?;
        if share_key(&share) == share_key(&to_share) {
            return match source.copy(&rest, &to_rest).await {
                Ok(copied) => {
                    let path = prefix.join_path(&copied.path);
                    Ok(copied.at(path))
                }
                Err(error) => Err(outward(&prefix, error)),
            };
        }
        let seen = source
            .stat(&rest)
            .await
            .map_err(|error| outward(&from_prefix, error))?;
        match seen.kind {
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
        let target = self.share(&to_share)?;
        match Self::carry(&seen, (&source, &rest), (&target, &to_rest)).await {
            Ok(copied) => {
                let path = prefix.join_path(&copied.path);
                Ok(copied.at(path))
            }
            Err(error) => Err(error.with_path(to)),
        }
    }

    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        match place(path) {
            Place::In { share, rest } if !rest.is_root() => {
                let prefix = share_path(&share);
                match self.share(&share)?.set_modified(&rest, time).await {
                    Ok(entry) => {
                        let path = prefix.join_path(&entry.path);
                        Ok(entry.at(path))
                    }
                    Err(error) => Err(outward(&prefix, error)),
                }
            }
            _ => Err(share_level(path, NOT_RENAMED)),
        }
    }

    async fn changes(&self, _cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        Err(Error::missing_ability("report changes"))
    }

    async fn usage(&self) -> Result<Usage> {
        // Space is a share's. Which share is not a question this call
        // can ask; `share_store` gives a store that answers it.
        Err(Error::missing_ability(
            "say how much space is free for all shares at once",
        ))
    }

    async fn probe(&self) -> Result<ProbeReport> {
        // Nothing can be written at the top, so nothing is tested there:
        // signing in is the proof, and the declaration stands. A sync's
        // folder is probed as its share's own store.
        self.shares.signed_in().await?;
        let mut report = ProbeReport::declared(self.abilities());
        report.notes.push(
            "all shares of the server; each share is tested when a sync first uses it".to_owned(),
        );
        Ok(report)
    }

    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        match place(path) {
            Place::Top => Ok(None),
            Place::In { share, rest } => self
                .share(&share)?
                .thumbnail(&rest, pixels)
                .await
                .map_err(|error| outward(&share_path(&share), error)),
        }
    }

    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        match place(path) {
            Place::Top => Err(Error::missing_ability("hand out a direct request")),
            Place::In { share, rest } => self
                .share(&share)?
                .direct_request(&rest, what)
                .await
                .map_err(|error| outward(&share_path(&share), error)),
        }
    }
}

/// A layered [`SmbServer`], with the work between two shares done here,
/// above the layers. See [`SmbServer::above_layers`].
#[derive(Debug)]
struct Across {
    inner: Arc<dyn Store>,
}

/// Whether two paths are inside two different shares, below the shares
/// themselves: the case a server cannot do in one step.
fn between_shares(from: &RelPath, to: &RelPath) -> bool {
    match (place(from), place(to)) {
        (
            Place::In { share, rest },
            Place::In {
                share: to_share,
                rest: to_rest,
            },
        ) => !rest.is_root() && !to_rest.is_root() && share_key(&share) != share_key(&to_share),
        _ => false,
    }
}

#[async_trait]
impl Store for Across {
    fn abilities(&self) -> Abilities {
        self.inner.abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.list(dir).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        self.inner.walk(dir).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        self.inner.stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        self.inner.read(path, range).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        self.inner.write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        self.inner.create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        self.inner.delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if !between_shares(from, to) {
            return self.inner.rename(from, to).await;
        }
        SmbServer::move_across((&self.inner, from), (&self.inner, to)).await?;
        self.inner.stat(to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        if !between_shares(from, to) {
            return self.inner.copy(from, to).await;
        }
        let seen = self.inner.stat(from).await?;
        match seen.kind {
            EntryKind::File => {
                SmbServer::carry(&seen, (&self.inner, from), (&self.inner, to)).await
            }
            EntryKind::Folder => Err(Error::conflict("a folder cannot be copied in one step")
                .with_reason(Reason::IsAFolder)
                .with_path(from)),
            _ => Err(Error::unsupported("links are reported, never followed")
                .with_reason(Reason::IsALink)
                .with_path(from)),
        }
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        self.inner.set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        self.inner.changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        self.inner.usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        self.inner.probe().await
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        self.inner.thumbnail(path, pixels).await
    }
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        self.inner.direct_request(path, what).await
    }
}
