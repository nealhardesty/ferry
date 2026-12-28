//! The record every listing and `stat` returns (ARCHITECTURE §6.2).

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::path::RelPath;

/// A moment in time: UTC milliseconds since 1970 (SPEC §3).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Timestamp(i64);

impl Timestamp {
    /// SPEC §3: two modified times within this many milliseconds are the
    /// same time. It covers file systems that keep times in 2-second steps.
    /// A constant, not a setting.
    pub const TOLERANCE_MS: i64 = 2_000;

    /// 1970-01-01T00:00:00Z.
    pub const EPOCH: Self = Self(0);

    /// From milliseconds since 1970.
    #[must_use]
    pub const fn from_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// From whole seconds since 1970.
    #[must_use]
    pub const fn from_secs(secs: i64) -> Self {
        Self(secs.saturating_mul(1_000))
    }

    /// Milliseconds since 1970.
    #[must_use]
    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// The system clock's idea of now.
    #[must_use]
    pub fn now() -> Self {
        Self::from(SystemTime::now())
    }

    /// Whether two modified times count as equal (SPEC §3, §6.1).
    #[must_use]
    pub const fn same_as(self, other: Self) -> bool {
        self.0.abs_diff(other.0) <= Self::TOLERANCE_MS as u64
    }

    /// This time rounded down to a multiple of `step_ms`, which is what a
    /// store with coarser times will hand back.
    #[must_use]
    pub const fn truncated_to(self, step_ms: u32) -> Self {
        if step_ms <= 1 {
            return self;
        }
        Self(self.0 - self.0.rem_euclid(step_ms as i64))
    }

    /// This time moved by `millis`, saturating.
    #[must_use]
    pub const fn plus_millis(self, millis: i64) -> Self {
        Self(self.0.saturating_add(millis))
    }
}

impl From<SystemTime> for Timestamp {
    fn from(time: SystemTime) -> Self {
        let millis = match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
            Err(before) => {
                // Round towards minus infinity so truncation is monotonic.
                let d = before.duration();
                let mut ms = i64::try_from(d.as_millis()).unwrap_or(i64::MAX);
                if d.subsec_nanos() % 1_000_000 != 0 {
                    ms = ms.saturating_add(1);
                }
                -ms
            }
        };
        Self(millis)
    }
}

impl From<Timestamp> for SystemTime {
    fn from(time: Timestamp) -> Self {
        let magnitude = Duration::from_millis(time.0.unsigned_abs());
        if time.0 >= 0 {
            UNIX_EPOCH + magnitude
        } else {
            UNIX_EPOCH - magnitude
        }
    }
}

impl fmt::Debug for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}ms", self.0)
    }
}

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EntryKind {
    /// A file with content.
    File,
    /// A folder.
    Folder,
    /// A symbolic link. Reported, never followed and never copied
    /// (SPEC §6.3).
    Link,
    /// A socket, a device, or anything else that is not content.
    Other,
}

/// An opaque tag that changes when a file's content changes: an ETag, a
/// Drive version. Compared for equality and nothing else.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Version(Arc<str>);

impl Version {
    /// Wraps a store's tag.
    #[must_use]
    pub fn new(tag: impl AsRef<str>) -> Self {
        Self(Arc::from(tag.as_ref()))
    }

    /// The tag as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{:?}", &*self.0)
    }
}

/// A stable identity that survives renames: a file number, a Drive file ID.
/// Compared for equality and nothing else. Meaningful only within the
/// location it came from.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StoreId(Arc<str>);

impl StoreId {
    /// Wraps a store's identifier.
    #[must_use]
    pub fn new(id: impl AsRef<str>) -> Self {
        Self(Arc::from(id.as_ref()))
    }

    /// The identifier as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for StoreId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", &*self.0)
    }
}

/// The algorithm of a [`ContentHash`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HashAlgorithm {
    /// MD5: what Google Drive and single-part S3 uploads supply.
    Md5,
    /// SHA-1.
    Sha1,
    /// SHA-256.
    Sha256,
    /// CRC32C, as some S3 providers supply.
    Crc32c,
}

/// A content hash the store supplied **without reading the file**
/// (ARCHITECTURE §6.2). A store that would have to read the file to produce
/// one leaves the field empty.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ContentHash {
    /// Which algorithm produced the digest.
    pub algorithm: HashAlgorithm,
    /// The digest, as raw bytes.
    pub digest: Arc<[u8]>,
}

impl ContentHash {
    /// A hash from its raw digest.
    #[must_use]
    pub fn new(algorithm: HashAlgorithm, digest: impl AsRef<[u8]>) -> Self {
        Self {
            algorithm,
            digest: Arc::from(digest.as_ref()),
        }
    }

    /// The digest in lowercase hexadecimal.
    #[must_use]
    pub fn to_hex(&self) -> String {
        use fmt::Write as _;
        let mut hex = String::with_capacity(self.digest.len() * 2);
        for byte in &*self.digest {
            let _ = write!(hex, "{byte:02x}");
        }
        hex
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}:{}", self.algorithm, self.to_hex())
    }
}

/// One file, folder or link in a store (ARCHITECTURE §6.2).
///
/// Every listing and every `stat` returns this same record. A field a store
/// does not have is `None` (or `false` for the flags); a store never invents
/// one. Which fields a store fills is declared by its
/// [`Abilities`](crate::Abilities).
///
/// Built with [`Entry::file`], [`Entry::folder`] or [`Entry::new`] and the
/// `with_` methods, so that a field added later does not break a backend.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Entry {
    /// Where the entry is, relative to the location root.
    pub path: RelPath,
    /// File, folder, link, or other.
    pub kind: EntryKind,
    /// Bytes. `None` for folders.
    pub size: Option<u64>,
    /// The store's modified time, if it has one.
    pub modified: Option<Timestamp>,
    /// A tag that changes when the content changes, if the store has one.
    pub version: Option<Version>,
    /// An identity that survives renames, if the store has one.
    pub store_id: Option<StoreId>,
    /// A content hash, only when the store supplies it without reading.
    pub hash: Option<ContentHash>,
    /// The store marks the entry hidden (a dot-file, a hidden attribute).
    pub hidden: bool,
    /// The store marks the entry read-only.
    pub read_only: bool,
    /// Something is at this name and the store cannot say what it holds:
    /// a vault's file whose encrypted form is too short to be one
    /// (SPEC §10.4). Its kind is [`EntryKind::Other`], so nothing reads it
    /// as content; it is listed so that it can be seen and deleted, and
    /// so that a sync never takes it for a file that was removed.
    pub damaged: bool,
    /// This folder is a share of a server, listed at the top of a
    /// connection to all of the server's shares (SPEC §8.11). A share is
    /// entered like any folder; it cannot be made, renamed or deleted from
    /// here, and nothing but shares is at that level.
    pub share: bool,
}

impl Entry {
    /// An entry of `kind` with every optional field empty.
    #[must_use]
    pub fn new(path: RelPath, kind: EntryKind) -> Self {
        Self {
            path,
            kind,
            size: None,
            modified: None,
            version: None,
            store_id: None,
            hash: None,
            hidden: false,
            read_only: false,
            damaged: false,
            share: false,
        }
    }

    /// Marks the entry as a share of a server (SPEC §8.11).
    #[must_use]
    pub fn with_share(mut self, share: bool) -> Self {
        self.share = share;
        self
    }

    /// A file of `size` bytes.
    #[must_use]
    pub fn file(path: RelPath, size: u64) -> Self {
        Self {
            size: Some(size),
            ..Self::new(path, EntryKind::File)
        }
    }

    /// A folder.
    #[must_use]
    pub fn folder(path: RelPath) -> Self {
        Self::new(path, EntryKind::Folder)
    }

    /// The entry's name: the last segment of its path.
    #[must_use]
    pub fn name(&self) -> &str {
        self.path.name()
    }

    /// Whether this is a file.
    #[must_use]
    pub fn is_file(&self) -> bool {
        self.kind == EntryKind::File
    }

    /// Whether this is a folder.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }

    /// Sets the size.
    #[must_use]
    pub fn with_size(mut self, size: Option<u64>) -> Self {
        self.size = size;
        self
    }

    /// Sets the modified time.
    #[must_use]
    pub fn with_modified(mut self, modified: Option<Timestamp>) -> Self {
        self.modified = modified;
        self
    }

    /// Sets the version tag.
    #[must_use]
    pub fn with_version(mut self, version: Option<Version>) -> Self {
        self.version = version;
        self
    }

    /// Sets the stable identity.
    #[must_use]
    pub fn with_store_id(mut self, store_id: Option<StoreId>) -> Self {
        self.store_id = store_id;
        self
    }

    /// Sets the content hash.
    #[must_use]
    pub fn with_hash(mut self, hash: Option<ContentHash>) -> Self {
        self.hash = hash;
        self
    }

    /// Sets the hidden flag.
    #[must_use]
    pub fn with_hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
        self
    }

    /// Sets the read-only flag.
    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    /// Sets the damaged flag.
    #[must_use]
    pub fn with_damaged(mut self, damaged: bool) -> Self {
        self.damaged = damaged;
        self
    }

    /// The same entry at another path (after a rename, or when a wrapping
    /// location such as a vault re-roots it).
    #[must_use]
    pub fn at(mut self, path: RelPath) -> Self {
        self.path = path;
        self
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn timestamps_round_trip_through_system_time() {
        for ms in [0, 1, 999, 1_000, 1_766_361_600_123, -1, -1_500, -86_400_000] {
            let t = Timestamp::from_millis(ms);
            assert_eq!(Timestamp::from(SystemTime::from(t)), t, "{ms}");
        }
        // Sub-millisecond precision rounds down on both sides of 1970.
        let after = UNIX_EPOCH + Duration::from_nanos(1_999_999);
        assert_eq!(Timestamp::from(after).as_millis(), 1);
        let before = UNIX_EPOCH - Duration::from_nanos(1_000_001);
        assert_eq!(Timestamp::from(before).as_millis(), -2);
    }

    #[test]
    fn two_seconds_is_the_same_time() {
        let t = Timestamp::from_secs(1_000);
        assert!(t.same_as(t.plus_millis(2_000)));
        assert!(t.same_as(t.plus_millis(-2_000)));
        assert!(!t.same_as(t.plus_millis(2_001)));
        assert!(!t.same_as(t.plus_millis(-2_001)));
    }

    #[test]
    fn truncation_rounds_down() {
        assert_eq!(
            Timestamp::from_millis(3_999)
                .truncated_to(2_000)
                .as_millis(),
            2_000
        );
        assert_eq!(
            Timestamp::from_millis(3_999).truncated_to(1).as_millis(),
            3_999
        );
        assert_eq!(
            Timestamp::from_millis(3_999).truncated_to(0).as_millis(),
            3_999
        );
        assert_eq!(
            Timestamp::from_millis(-1).truncated_to(1_000).as_millis(),
            -1_000
        );
    }

    #[test]
    fn entries_start_empty_and_build_up() {
        let path = RelPath::new("docs/a.txt").unwrap();
        let entry = Entry::file(path.clone(), 3);
        assert_eq!(entry.name(), "a.txt");
        assert!(entry.is_file());
        assert_eq!(entry.size, Some(3));
        assert_eq!(entry.modified, None);
        assert!(!entry.hidden && !entry.read_only);

        let full = entry
            .with_modified(Some(Timestamp::from_secs(5)))
            .with_version(Some(Version::new("etag")))
            .with_store_id(Some(StoreId::new("42")))
            .with_hash(Some(ContentHash::new(HashAlgorithm::Md5, [0xab, 0x01])))
            .with_hidden(true)
            .with_read_only(true);
        assert_eq!(full.version.as_ref().unwrap().as_str(), "etag");
        assert_eq!(full.store_id.as_ref().unwrap().as_str(), "42");
        assert_eq!(full.hash.as_ref().unwrap().to_hex(), "ab01");
        assert!(full.hidden && full.read_only);

        let folder = Entry::folder(RelPath::root());
        assert!(folder.is_folder());
        assert_eq!(folder.size, None);
        assert_eq!(folder.name(), "");
    }
}
