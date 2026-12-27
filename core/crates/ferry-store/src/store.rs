//! The storage interface (ARCHITECTURE §6.1).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;

use crate::ability::{Abilities, Ability};
use crate::body::{Body, ByteRange, ByteStream, EntryStream, collect_bytes, collect_entries};
use crate::entry::{Entry, StoreId, Timestamp, Version};
use crate::error::Result;
use crate::path::RelPath;

/// One location: a folder on a device, a share on a server, a bucket, a
/// Drive folder, a vault over any of those.
///
/// The engine, the browser, the server and the vault layer use this
/// interface and nothing else (ARCHITECTURE §6). Every path is relative to
/// the location's root.
///
/// # The contract
///
/// What every implementation does, whatever it is built on. The conformance
/// suite ([`testing::conformance`](crate::testing::conformance)) checks each
/// line against real behaviour.
///
/// **Errors.** Every failure is an [`Error`](crate::Error) with the right
/// [`ErrorKind`](crate::ErrorKind):
///
/// * a missing path is `NotFound`;
/// * finding the wrong kind of thing is `Conflict`, with
///   [`Reason::NotAFolder`](crate::Reason::NotAFolder) (listing a file,
///   creating below a file) or
///   [`Reason::IsAFolder`](crate::Reason::IsAFolder) (reading or
///   overwriting a folder);
/// * a destination that already exists is `Conflict` with
///   [`Reason::AlreadyExists`](crate::Reason::AlreadyExists);
/// * an operation the store lacks is `Unsupported` with
///   [`Reason::MissingAbility`](crate::Reason::MissingAbility), and the
///   matching [`Ability`] is off;
/// * a timeout, a refused connection or a lost network is `Unreachable`,
///   never anything else (ARCHITECTURE §5.1).
///
/// **Folders.** The root always exists and can always be listed. `write`,
/// `rename`, `copy` and `create_dir` create missing parent folders, so a
/// caller never has to care whether a store has real folders. On a store
/// without [`Ability::EmptyFolders`] a folder exists exactly while something
/// is below it: `create_dir` succeeds and creates nothing observable, and
/// listing or `stat` of a folder with nothing below it is `NotFound`.
///
/// **Nothing is overwritten by accident.** `rename` and `copy` refuse an
/// existing destination. `write` replaces an existing *file* (that is what
/// it is for) and refuses to replace a folder.
///
/// **Links are reported, never followed** (SPEC §6.3). A symbolic link is an
/// entry of kind [`Link`](crate::EntryKind::Link); reading it or reaching
/// through it is refused.
///
/// **Names are kept as written** (SPEC §3). A store that ignores case or
/// Unicode form still returns each name as it was given when created.
///
/// **Cancellation** is by dropping the future or the stream
/// ([`cancel`](crate::cancel)).
///
/// # Implementing a backend
///
/// The trait is object-safe and is used as `Arc<dyn Store>`. Methods are
/// written with [`macro@async_trait`], re-exported from this crate, so each
/// returns a boxed `Send` future; see the crate documentation for why.
/// Streams are `'static`: a backend's streams own what they need (clone the
/// handle or its inner `Arc`) rather than borrowing the store.
///
/// A backend declares its abilities honestly, maps its errors to kinds, and
/// passes the conformance suite. It does **not** retry, rate-limit, time
/// out or police names: the four layers do that for every backend alike
/// ([`layer`](crate::layer)).
#[async_trait]
pub trait Store: fmt::Debug + Send + Sync + 'static {
    /// What this store can do, as far as the backend knows without asking.
    ///
    /// Cheap and synchronous. What the location can *actually* do, on this
    /// server or volume, is [`probe`](Self::probe).
    fn abilities(&self) -> Abilities;

    /// Streams the entries directly inside one folder, in no promised
    /// order. The folder itself is not among them.
    ///
    /// Backends fetch page by page as the stream is polled; a caller that
    /// has seen enough drops the stream.
    ///
    /// # Errors
    ///
    /// `NotFound` when `dir` does not exist; `Conflict`/`NotAFolder` when it
    /// is not a folder. An error part-way through arrives as a stream item,
    /// after which the stream ends.
    async fn list(&self, dir: &RelPath) -> Result<EntryStream>;

    /// Streams every entry below a folder, at any depth, each folder before
    /// its own contents. The folder itself is not among them. Links are
    /// reported and not descended into.
    ///
    /// Uses a flat listing where the store has one (S3); otherwise repeated
    /// `list` calls ([`walk_by_listing`](crate::walk_by_listing)).
    ///
    /// # Errors
    ///
    /// As [`list`](Self::list).
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream>;

    /// Returns one entry. The root is a folder with the empty path.
    ///
    /// # Errors
    ///
    /// `NotFound` when nothing is there.
    async fn stat(&self, path: &RelPath) -> Result<Entry>;

    /// Streams a file's bytes, all of them or a range.
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`/`IsAFolder` for a folder;
    /// `Unsupported`/`IsALink` for a link.
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream>;

    /// Writes a whole file and returns its new entry.
    ///
    /// Replaces an existing file. Creates missing parent folders. The
    /// returned entry is what `stat` would return at that moment, so the
    /// caller can record the size, time, version and identity without a
    /// second round trip.
    ///
    /// On a store with [`Ability::AtomicWrites`] a failed or dropped write
    /// leaves whatever was there before. Without it a partial file may be
    /// visible during the write and left behind after a failure; the engine
    /// writes to a temporary name on such stores (SPEC §6.6).
    ///
    /// # Errors
    ///
    /// * `Corrupt`/`SizeMismatch` when [`WriteOptions::expected_size`] is
    ///   set and the body yields a different number of bytes;
    /// * `Conflict`/`AlreadyExists` or `Conflict`/`VersionMismatch` when the
    ///   [`Precondition`] does not hold;
    /// * `Unsupported`/`MissingAbility` when the options ask for something
    ///   the store's abilities do not include (a precondition it cannot
    ///   check, a time it cannot set);
    /// * `Conflict`/`IsAFolder` when `path` is a folder, and
    ///   `Conflict`/`NotAFolder` when a parent is a file.
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry>;

    /// Creates a folder and any missing parents. Succeeds when the folder
    /// is already there.
    ///
    /// # Errors
    ///
    /// `Conflict`/`NotAFolder` when the path or a parent is a file.
    async fn create_dir(&self, path: &RelPath) -> Result<()>;

    /// Deletes one file, one link, or one **empty** folder.
    ///
    /// Deliberately small: a recursive delete that fails halfway must be
    /// resumable and reportable file by file, so recursion lives above this
    /// interface, where the journal is (ARCHITECTURE §6.1).
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`/`FolderNotEmpty`; `Unsupported` for the root.
    async fn delete(&self, path: &RelPath) -> Result<()>;

    /// Renames or moves a file or a folder inside the location and returns
    /// the entry at its new path. A folder moves with everything in it.
    ///
    /// Changing only the case of a name is allowed everywhere, including on
    /// stores that ignore case.
    ///
    /// # Errors
    ///
    /// `NotFound` when `from` is missing; `Conflict`/`AlreadyExists` when
    /// `to` is taken; `Unsupported` without [`Ability::Rename`], or when
    /// `to` is inside `from`.
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry>;

    /// Copies a file inside the store, without downloading it, and returns
    /// the new entry. The copy keeps the source's modified time where the
    /// store has [`Ability::SetModified`].
    ///
    /// # Errors
    ///
    /// `NotFound`; `Conflict`/`AlreadyExists` when `to` is taken;
    /// `Conflict`/`IsAFolder` for a folder; `Unsupported` without
    /// [`Ability::Copy`].
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry>;

    /// Sets a file's modified time and returns its entry. The store keeps
    /// the time to its own precision
    /// ([`Abilities::modified_precision_ms`]).
    ///
    /// # Errors
    ///
    /// `NotFound`; `Unsupported` without [`Ability::SetModified`].
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry>;

    /// Returns what changed since `cursor`.
    ///
    /// With `None`, returns no changes and a cursor for *now*: the caller
    /// scans once, keeps the cursor, and from then on asks only for
    /// changes.
    ///
    /// # Errors
    ///
    /// `Unsupported` without [`Ability::ChangeFeed`].
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage>;

    /// Returns space used and available. A number the store does not know
    /// is `None`.
    ///
    /// # Errors
    ///
    /// `Unsupported` without [`Ability::Usage`].
    async fn usage(&self) -> Result<Usage>;

    /// Tests what the location can actually do, by doing it
    /// (ARCHITECTURE §6.3: *probed* abilities vary by server and volume).
    /// Run when a location is added; the answer is stored with it.
    ///
    /// A probe works in a scratch folder at the root, which it removes, and
    /// touches nothing else. On a location it cannot write to it reports
    /// that and returns the declared abilities for everything it could not
    /// test. Most backends implement this as
    /// [`probe::run`](crate::probe::run).
    ///
    /// # Errors
    ///
    /// Only when the location cannot be reached at all.
    async fn probe(&self) -> Result<ProbeReport>;

    /// A request that moves one file to or from this store and that
    /// another program can carry out by itself, without this store and
    /// without its credentials (ARCHITECTURE §9.4): what an iOS system
    /// transfer is handed, so that the file moves while the app is
    /// suspended.
    ///
    /// Nothing is transferred by this call. For an upload the caller
    /// checks afterwards what arrived, with [`Store::stat`]: the request
    /// itself verifies nothing. An upload made this way is for a path
    /// that holds nothing; where the store can refuse to replace
    /// ([`Ability::WriteIfAbsent`]) the request says so, and elsewhere the
    /// caller accepts that it cannot.
    ///
    /// **The request is a permission.** Whoever holds it can do what it
    /// says until it expires. It goes to the program that carries it out
    /// and nowhere else: not into a log, not into a database.
    ///
    /// # Errors
    ///
    /// `Unsupported` with [`crate::error::Reason::MissingAbility`] on every store that
    /// has no such thing, which is most of them, and for a file too large
    /// for one request; `NotFound` for a download of what is not there.
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        let _ = (path, what);
        Err(crate::error::Error::missing_ability(
            "hand a transfer to the system",
        ))
    }

    /// A small picture of a file that the store itself keeps, no larger
    /// than `pixels` on its longest side where the store lets the size be
    /// chosen (SPEC §9.6). `None` when the store has none for this file,
    /// which is the answer for every file on a store that keeps none:
    /// the caller then makes its own. Never an error for "there is no
    /// picture".
    ///
    /// A store that can answer declares
    /// [`Abilities::thumbnails`]. The answer is bounded: at most
    /// [`Thumbnail::LIMIT`] bytes, and a picture larger than that is
    /// `None`.
    ///
    /// **A vault never answers.** A store's own picture of an encrypted
    /// file would be a picture of noise, and a picture a store made of the
    /// plain file would be the plain file leaving the vault. A vault's
    /// thumbnails are made from decrypted content, by the caller, and
    /// only while it is unlocked (SPEC §10.5).
    ///
    /// # Errors
    ///
    /// `NotFound` when `path` does not exist; a transport failure as
    /// `Unreachable`.
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        let _ = (path, pixels);
        Ok(None)
    }
}

/// A picture of a file that a store supplied ([`Store::thumbnail`]).
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Thumbnail {
    /// The encoded picture.
    pub bytes: Bytes,
    /// What it is encoded as, as a file extension without the dot: `jpg`,
    /// `png`. Read from the picture's first bytes, not from what the
    /// store called it.
    pub extension: &'static str,
}

impl Thumbnail {
    /// The most bytes a store's thumbnail may be. A store that offers
    /// more is offering the picture itself, and the answer is `None`.
    pub const LIMIT: u64 = 1024 * 1024;

    /// A thumbnail from the bytes a store gave, or `None` when they are
    /// empty, over [`LIMIT`](Self::LIMIT), or not a picture this crate
    /// can name (JPEG, PNG, GIF, WebP): an error page handed back with a
    /// success status is not shown as a picture.
    #[must_use]
    pub fn from_bytes(bytes: Bytes) -> Option<Self> {
        if bytes.is_empty() || bytes.len() as u64 > Self::LIMIT {
            return None;
        }
        let extension = match &bytes[..] {
            [0xFF, 0xD8, 0xFF, ..] => "jpg",
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => "png",
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "gif",
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => "webp",
            _ => return None,
        };
        Some(Self { bytes, extension })
    }
}

impl fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Thumbnail({}, {} bytes)",
            self.extension,
            self.bytes.len()
        )
    }
}

/// A precondition on the file a write replaces (SPEC §6.6 step 5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Precondition {
    /// Write whatever is there.
    #[default]
    None,
    /// Write only when nothing is at the path. Needs
    /// [`Ability::WriteIfAbsent`].
    Absent,
    /// Write only when the file at the path still has this version. Needs
    /// [`Ability::WriteIfVersion`].
    Version(Version),
}

/// How to write a file (ARCHITECTURE §6.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct WriteOptions {
    /// The number of bytes the body must yield. A write that ends with a
    /// different count fails as `Corrupt` and, on a store with atomic
    /// writes, leaves nothing behind.
    pub expected_size: Option<u64>,
    /// The modified time to give the file. Needs [`Ability::SetModified`].
    pub modified: Option<Timestamp>,
    /// What must be true of the file being replaced.
    pub precondition: Precondition,
}

impl WriteOptions {
    /// No expectations: replace whatever is there.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requires the body to be exactly `size` bytes.
    #[must_use]
    pub fn expect_size(mut self, size: u64) -> Self {
        self.expected_size = Some(size);
        self
    }

    /// Sets the file's modified time.
    #[must_use]
    pub fn modified(mut self, time: Timestamp) -> Self {
        self.modified = Some(time);
        self
    }

    /// Sets the precondition.
    #[must_use]
    pub fn precondition(mut self, precondition: Precondition) -> Self {
        self.precondition = precondition;
        self
    }

    /// Requires that nothing is at the path.
    #[must_use]
    pub fn if_absent(self) -> Self {
        self.precondition(Precondition::Absent)
    }

    /// Requires that the file being replaced still has `version`.
    #[must_use]
    pub fn if_version(self, version: Version) -> Self {
        self.precondition(Precondition::Version(version))
    }
}

/// A position in a store's change feed. Opaque; kept by the caller between
/// runs.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ChangeCursor(Arc<str>);

impl ChangeCursor {
    /// Wraps a store's cursor.
    #[must_use]
    pub fn new(cursor: impl AsRef<str>) -> Self {
        Self(Arc::from(cursor.as_ref()))
    }

    /// The cursor as text, for the database.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ChangeCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cursor:{}", &*self.0)
    }
}

/// Which way a [`DirectRequest`] moves a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Direct {
    /// From the store.
    Download,
    /// To the store: a file of exactly `size` bytes, to a path that holds
    /// nothing.
    Upload {
        /// How many bytes will be sent.
        size: u64,
        /// The source file's modified time, to be kept with the file where
        /// the store keeps one.
        modified: Option<Timestamp>,
    },
}

/// One HTTP request that moves one file ([`Store::direct_request`]).
///
/// `Debug` shows neither the address nor the headers: either may be the
/// whole permission.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DirectRequest {
    /// `GET` or `PUT`.
    pub method: String,
    /// The address.
    pub url: String,
    /// Headers the request must carry.
    pub headers: Vec<(String, String)>,
    /// How long the request stays good, counted from when it was made.
    pub good_for: std::time::Duration,
}

impl DirectRequest {
    /// A request.
    #[must_use]
    pub fn new(
        method: impl Into<String>,
        url: impl Into<String>,
        headers: Vec<(String, String)>,
        good_for: std::time::Duration,
    ) -> Self {
        Self {
            method: method.into(),
            url: url.into(),
            headers,
            good_for,
        }
    }
}

impl std::fmt::Debug for DirectRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectRequest")
            .field("method", &self.method)
            .field("url", &"[redacted]")
            .field("headers", &self.headers.len())
            .field("good_for", &self.good_for)
            .finish()
    }
}

/// One thing that changed in a store.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    /// The entry was created or modified, or arrived by a rename.
    Upserted(Entry),
    /// The path no longer holds anything.
    Removed {
        /// Where it was.
        path: RelPath,
        /// Its identity, when the store has stable IDs, so a rename can be
        /// paired with the `Upserted` at the new path (SPEC §6.4).
        store_id: Option<StoreId>,
    },
    /// The item with this identity is no longer in this store, and the
    /// store cannot say where it was: it was deleted, or moved out of the
    /// part of the store this one covers, before this store ever listed
    /// it. Whoever keeps a listing finds the path by the identity; to
    /// anyone else it says nothing (SPEC §6.23).
    Gone {
        /// Its identity.
        store_id: StoreId,
    },
}

impl Change {
    /// The path the change is about, when the change names one.
    #[must_use]
    pub fn path(&self) -> Option<&RelPath> {
        match self {
            Self::Upserted(entry) => Some(&entry.path),
            Self::Removed { path, .. } => Some(path),
            Self::Gone { .. } => None,
        }
    }
}

/// One page of a change feed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangePage {
    /// The changes, oldest first.
    pub changes: Vec<Change>,
    /// Where to continue from.
    pub cursor: ChangeCursor,
    /// More changes are waiting: ask again with [`cursor`](Self::cursor).
    pub more: bool,
    /// The cursor was too old for the store to answer from. The caller
    /// must scan in full; `changes` is empty and `cursor` is for now.
    pub reset: bool,
}

impl ChangePage {
    /// A page of changes ending at `cursor`.
    #[must_use]
    pub fn new(changes: Vec<Change>, cursor: ChangeCursor) -> Self {
        Self {
            changes,
            cursor,
            more: false,
            reset: false,
        }
    }

    /// Marks that more pages follow.
    #[must_use]
    pub fn with_more(mut self, more: bool) -> Self {
        self.more = more;
        self
    }

    /// A page saying the old cursor is gone and a full scan is needed.
    #[must_use]
    pub fn reset(cursor: ChangeCursor) -> Self {
        Self {
            changes: Vec::new(),
            cursor,
            more: false,
            reset: true,
        }
    }
}

/// Space used and available, in bytes. `None` where the store does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Usage {
    /// Bytes in use.
    pub used: Option<u64>,
    /// Bytes this location can still take.
    pub available: Option<u64>,
    /// The store's total size.
    pub total: Option<u64>,
}

impl Usage {
    /// Usage from the numbers a store reports.
    #[must_use]
    pub fn new(used: Option<u64>, available: Option<u64>, total: Option<u64>) -> Self {
        Self {
            used,
            available,
            total,
        }
    }
}

/// What a probe found out about one ability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProbeOutcome {
    /// Tested, and the store has it.
    Present,
    /// Tested, and the store lacks it.
    Absent,
    /// Could not be tested (the location is read-only, or a step the test
    /// depends on failed). The declared value stands.
    Untested,
}

/// One line of a probe report.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProbeCheck {
    /// The ability tested.
    pub ability: Ability,
    /// What the backend declared before the test.
    pub declared: bool,
    /// What the test saw.
    pub outcome: ProbeOutcome,
    /// How it was tested or why it was not, for Diagnostics.
    pub note: String,
}

impl ProbeCheck {
    /// One finding.
    #[must_use]
    pub fn new(
        ability: Ability,
        declared: bool,
        outcome: ProbeOutcome,
        note: impl Into<String>,
    ) -> Self {
        Self {
            ability,
            declared,
            outcome,
            note: note.into(),
        }
    }

    /// Whether the store turned out to differ from what it declared.
    #[must_use]
    pub fn surprised(&self) -> bool {
        match self.outcome {
            ProbeOutcome::Present => !self.declared,
            ProbeOutcome::Absent => self.declared,
            ProbeOutcome::Untested => false,
        }
    }
}

/// What a location can actually do (ARCHITECTURE §6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ProbeReport {
    /// The abilities to store with the location: the declared ones,
    /// corrected by everything the probe observed.
    pub abilities: Abilities,
    /// The findings, one per ability tested.
    pub checks: Vec<ProbeCheck>,
    /// Anything else worth showing in Diagnostics, such as name rules the
    /// probe had to tighten.
    pub notes: Vec<String>,
}

impl ProbeReport {
    /// A report that tested nothing: the declared abilities stand.
    #[must_use]
    pub fn declared(abilities: Abilities) -> Self {
        Self {
            abilities,
            checks: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Records one finding and corrects the abilities by it.
    pub fn record(&mut self, check: ProbeCheck) {
        match check.outcome {
            ProbeOutcome::Present => self.abilities.set(check.ability, true),
            ProbeOutcome::Absent => self.abilities.set(check.ability, false),
            ProbeOutcome::Untested => {}
        }
        self.checks.push(check);
    }

    /// The finding for one ability, if it was tested.
    #[must_use]
    pub fn check(&self, ability: Ability) -> Option<&ProbeCheck> {
        self.checks.iter().find(|check| check.ability == ability)
    }

    /// The findings where the store differed from its declaration.
    pub fn surprises(&self) -> impl Iterator<Item = &ProbeCheck> {
        self.checks.iter().filter(|check| check.surprised())
    }
}

/// Conveniences over [`Store`] for callers that want a whole answer rather
/// than a stream. Implemented for every store, including `dyn Store`.
#[async_trait]
pub trait StoreExt: Store {
    /// Every entry directly inside a folder.
    async fn list_all(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        collect_entries(self.list(dir).await?).await
    }

    /// Every entry below a folder.
    async fn walk_all(&self, dir: &RelPath) -> Result<Vec<Entry>> {
        collect_entries(self.walk(dir).await?).await
    }

    /// A whole file in memory. For small files and tests.
    async fn read_all(&self, path: &RelPath) -> Result<Bytes> {
        collect_bytes(self.read(path, None).await?).await
    }

    /// Part of a file in memory.
    async fn read_range(&self, path: &RelPath, range: ByteRange) -> Result<Bytes> {
        collect_bytes(self.read(path, Some(range)).await?).await
    }

    /// Writes bytes held in memory, replacing whatever is there.
    async fn write_bytes(&self, path: &RelPath, bytes: Bytes) -> Result<Entry> {
        self.write(path, Body::from_bytes(bytes), WriteOptions::new())
            .await
    }

    /// The entry at a path, or `None` when nothing is there.
    async fn try_stat(&self, path: &RelPath) -> Result<Option<Entry>> {
        match self.stat(path).await {
            Ok(entry) => Ok(Some(entry)),
            Err(error) if error.is_not_found() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether anything is at a path.
    async fn exists(&self, path: &RelPath) -> Result<bool> {
        Ok(self.try_stat(path).await?.is_some())
    }
}

impl<S: Store + ?Sized> StoreExt for S {}

/// A store behind a shared pointer is a store. This is what lets a layer
/// hold `Arc<dyn Store>` and still be handed to code generic over `Store`.
#[async_trait]
impl<S: Store + ?Sized> Store for Arc<S> {
    fn abilities(&self) -> Abilities {
        (**self).abilities()
    }
    async fn list(&self, dir: &RelPath) -> Result<EntryStream> {
        (**self).list(dir).await
    }
    async fn walk(&self, dir: &RelPath) -> Result<EntryStream> {
        (**self).walk(dir).await
    }
    async fn stat(&self, path: &RelPath) -> Result<Entry> {
        (**self).stat(path).await
    }
    async fn read(&self, path: &RelPath, range: Option<ByteRange>) -> Result<ByteStream> {
        (**self).read(path, range).await
    }
    async fn write(&self, path: &RelPath, body: Body, options: WriteOptions) -> Result<Entry> {
        (**self).write(path, body, options).await
    }
    async fn create_dir(&self, path: &RelPath) -> Result<()> {
        (**self).create_dir(path).await
    }
    async fn delete(&self, path: &RelPath) -> Result<()> {
        (**self).delete(path).await
    }
    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        (**self).rename(from, to).await
    }
    async fn copy(&self, from: &RelPath, to: &RelPath) -> Result<Entry> {
        (**self).copy(from, to).await
    }
    async fn set_modified(&self, path: &RelPath, time: Timestamp) -> Result<Entry> {
        (**self).set_modified(path, time).await
    }
    async fn changes(&self, cursor: Option<&ChangeCursor>) -> Result<ChangePage> {
        (**self).changes(cursor).await
    }
    async fn usage(&self) -> Result<Usage> {
        (**self).usage().await
    }
    async fn probe(&self) -> Result<ProbeReport> {
        (**self).probe().await
    }
    async fn thumbnail(&self, path: &RelPath, pixels: u32) -> Result<Option<Thumbnail>> {
        (**self).thumbnail(path, pixels).await
    }
    async fn direct_request(&self, path: &RelPath, what: Direct) -> Result<DirectRequest> {
        (**self).direct_request(path, what).await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn write_options_build_up() {
        let options = WriteOptions::new()
            .expect_size(5)
            .modified(Timestamp::from_secs(9));
        assert_eq!(options.expected_size, Some(5));
        assert_eq!(options.modified, Some(Timestamp::from_secs(9)));
        assert_eq!(options.precondition, Precondition::None);
        assert_eq!(
            WriteOptions::new().if_absent().precondition,
            Precondition::Absent
        );
        assert_eq!(
            WriteOptions::new()
                .if_version(Version::new("e"))
                .precondition,
            Precondition::Version(Version::new("e"))
        );
    }

    #[test]
    fn a_probe_report_corrects_the_declaration() {
        let declared = Abilities::none()
            .with(Ability::CaseSensitive)
            .with(Ability::Rename);
        let mut report = ProbeReport::declared(declared);
        report.record(ProbeCheck::new(
            Ability::CaseSensitive,
            true,
            ProbeOutcome::Absent,
            "a and A are one file",
        ));
        report.record(ProbeCheck::new(
            Ability::EmptyFolders,
            false,
            ProbeOutcome::Present,
            "kept",
        ));
        report.record(ProbeCheck::new(
            Ability::Rename,
            true,
            ProbeOutcome::Untested,
            "read-only",
        ));
        assert!(!report.abilities.has(Ability::CaseSensitive));
        assert!(report.abilities.has(Ability::EmptyFolders));
        assert!(
            report.abilities.has(Ability::Rename),
            "untested keeps the declaration"
        );
        assert_eq!(report.surprises().count(), 2);
        assert_eq!(
            report.check(Ability::Rename).unwrap().outcome,
            ProbeOutcome::Untested
        );
        assert!(report.check(Ability::Copy).is_none());
    }

    #[test]
    fn a_thumbnail_is_named_by_its_first_bytes_and_bounded() {
        let jpeg =
            Thumbnail::from_bytes(Bytes::from_static(&[0xFF, 0xD8, 0xFF, 0xE0, 1, 2])).unwrap();
        assert_eq!(jpeg.extension, "jpg");
        let png = Thumbnail::from_bytes(Bytes::from_static(b"\x89PNG\r\n\x1a\nrest")).unwrap();
        assert_eq!(png.extension, "png");
        assert_eq!(
            Thumbnail::from_bytes(Bytes::from_static(b"GIF89a..."))
                .unwrap()
                .extension,
            "gif"
        );
        assert_eq!(
            Thumbnail::from_bytes(Bytes::from_static(b"RIFF\0\0\0\0WEBPVP8 "))
                .unwrap()
                .extension,
            "webp"
        );
        // An error page, nothing at all, and the picture itself.
        assert!(Thumbnail::from_bytes(Bytes::from_static(b"<html>Sign in</html>")).is_none());
        assert!(Thumbnail::from_bytes(Bytes::new()).is_none());
        let mut huge = vec![0xFF, 0xD8, 0xFF];
        huge.resize(Thumbnail::LIMIT as usize + 1, 0);
        assert!(Thumbnail::from_bytes(Bytes::from(huge)).is_none());
        assert!(
            !format!("{jpeg:?}").contains("255"),
            "the bytes are not printed"
        );
    }

    #[test]
    fn the_trait_is_object_safe_and_shareable() {
        fn assert_send_sync<T: Send + Sync + ?Sized>() {}
        assert_send_sync::<Arc<dyn Store>>();
        assert_send_sync::<dyn Store>();
    }
}
