//! The small shared types: row IDs, enumerations, times, pages.

use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use serde::{Deserialize, Serialize};

/// A point in time: milliseconds since the Unix epoch, UTC.
///
/// Every time in the database has this form. **This crate has no clock**:
/// each call that records a time takes it as an argument, so the engine's
/// tests can run on a simulated clock.
pub type UnixMillis = i64;

/// One day, in [`UnixMillis`].
pub const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Declares a row-ID newtype. IDs of different tables cannot be mixed up.
macro_rules! id_type {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
            serde::Serialize, serde::Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub i64);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }

        impl rusqlite::types::ToSql for $name {
            fn to_sql(&self, a: rusqlite::types::Assign<'_>) -> rusqlite::Result<()> {
                self.0.to_sql(a)
            }
        }

        impl rusqlite::types::FromSql for $name {
            fn column_result(v: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                i64::column_result(v).map(Self)
            }
        }
    };
}

/// Declares an enumeration stored as short text.
///
/// The text is the stored form and the serialised form, and is part of the
/// schema: a variant's text never changes once released.
macro_rules! text_enum {
    (
        $(#[$meta:meta])*
        $name:ident { $( $(#[$vmeta:meta])* $variant:ident => $text:literal ),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $text)] $variant ),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [Self] = &[ $( Self::$variant ),+ ];

            /// The stored text.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self { $( Self::$variant => $text ),+ }
            }

            /// The value with this stored text, if there is one.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                match text { $( $text => Some(Self::$variant), )+ _ => None }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl rusqlite::types::ToSql for $name {
            fn to_sql(&self, a: rusqlite::types::Assign<'_>) -> rusqlite::Result<()> {
                self.as_str().to_sql(a)
            }
        }

        impl rusqlite::types::FromSql for $name {
            fn column_result(v: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                let text = v.as_str()?;
                Self::parse(text).ok_or_else(|| {
                    rusqlite::types::FromSqlError::Other(
                        format!(concat!("unknown ", stringify!($name), " {:?}"), text).into(),
                    )
                })
            }
        }
    };
}
pub(crate) use text_enum;

id_type!(
    /// A signed-in account.
    AccountId
);
id_type!(
    /// A server, bucket or drive.
    ConnectionId
);
id_type!(
    /// A root folder.
    LocationId
);
id_type!(
    /// A vault.
    VaultId
);
id_type!(
    /// A sync.
    SyncId
);
id_type!(
    /// The hub and one target of a sync.
    PairId
);
id_type!(
    /// One run of a sync.
    RunId
);
id_type!(
    /// One planned action in a run.
    RunItemId
);
id_type!(
    /// A conflict.
    ConflictId
);
id_type!(
    /// A file in a sync's trash.
    TrashId
);
id_type!(
    /// A row of `notice`.
    NoticeId
);
id_type!(
    /// A file handed to the system to transfer.
    SystemTransferId
);
id_type!(
    /// An exclusion.
    ExclusionId
);
id_type!(
    /// A manual job in the transfer queue.
    TransferId
);
id_type!(
    /// A git working copy.
    RepoId
);
id_type!(
    /// A web share.
    ShareId
);

text_enum!(
    /// One side of a pair. These are words for the code; the interface names
    /// the sides by what they are (SPEC §2).
    Side {
        /// The source of the sync.
        Hub => "hub",
        /// One destination.
        Target => "target",
    }
);

impl Side {
    /// The other side.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Hub => Self::Target,
            Self::Target => Self::Hub,
        }
    }
}

text_enum!(
    /// What a path is. Links and special files are never synced, cached as
    /// favourites or put in a snapshot (SPEC §6.3), so there are only two.
    EntryKind {
        /// A file.
        File => "file",
        /// A folder.
        Folder => "folder",
    }
);

/// A content hash and the algorithm that made it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContentHash {
    /// The algorithm, lower-case: `md5`, `sha1`, `sha256`, `crc32c`.
    pub kind: String,
    /// The raw digest.
    pub digest: Vec<u8>,
}

/// How one side of a path looked: the part of a storage entry
/// (ARCHITECTURE §6.2) that change detection compares (SPEC §6.1).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SideState {
    /// Bytes. Absent for folders.
    pub size: Option<u64>,
    /// The store's own modified time, if it has one.
    pub modified: Option<UnixMillis>,
    /// The store's version tag, if it has one.
    pub version: Option<String>,
    /// The store's stable identity for the item, if it has one.
    pub store_id: Option<String>,
}

impl SideState {
    /// A file's state from its size and modified time, the two details every
    /// store has.
    #[must_use]
    pub fn file(size: u64, modified: UnixMillis) -> Self {
        Self {
            size: Some(size),
            modified: Some(modified),
            version: None,
            store_id: None,
        }
    }

    /// Adds a version tag.
    #[must_use]
    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = Some(version.into());
        self
    }

    /// Adds a stable ID.
    #[must_use]
    pub fn with_store_id(mut self, store_id: impl Into<String>) -> Self {
        self.store_id = Some(store_id.into());
        self
    }
}

/// A request for one page of a long list.
///
/// Pages are cut by key, not by offset: `after` is the `next` value of the
/// page before, so a list that changes between calls never repeats or skips
/// a row that was there throughout (ARCHITECTURE §9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRequest {
    /// The `next` of the previous page; `None` for the first page.
    pub after: Option<i64>,
    /// The most rows to return. Clamped to 1..=[`PageRequest::MAX_LIMIT`].
    pub limit: u32,
}

impl PageRequest {
    /// The largest page.
    pub const MAX_LIMIT: u32 = 1000;

    /// The first page.
    #[must_use]
    pub const fn first(limit: u32) -> Self {
        Self { after: None, limit }
    }

    /// The page after one that returned `next`.
    #[must_use]
    pub const fn after(next: i64, limit: u32) -> Self {
        Self {
            after: Some(next),
            limit,
        }
    }

    pub(crate) fn clamped(self) -> i64 {
        i64::from(self.limit.clamp(1, Self::MAX_LIMIT))
    }
}

impl Default for PageRequest {
    fn default() -> Self {
        Self::first(100)
    }
}

/// One page of a long list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    /// The rows, in the list's order.
    pub items: Vec<T>,
    /// Pass this as [`PageRequest::after`] for the next page. `None` when
    /// this page is the last.
    pub next: Option<i64>,
}

impl<T> Page<T> {
    /// Builds a page from `limit + 1` fetched rows: the extra row only
    /// proves there is more.
    pub(crate) fn cut(mut rows: Vec<T>, limit: i64, key: impl Fn(&T) -> i64) -> Self {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let more = rows.len() > limit;
        rows.truncate(limit);
        let next = if more { rows.last().map(key) } else { None };
        Self { items: rows, next }
    }
}

// ------------------------------------------------------------ SQL helpers

/// A `u64` as SQLite stores it. Sizes above `i64::MAX` do not exist.
pub(crate) fn int(v: u64) -> crate::Result<i64> {
    i64::try_from(v)
        .map_err(|_| crate::Error::Unstorable(format!("{v} does not fit a signed 64-bit column")))
}

/// An optional `u64` as SQLite stores it.
pub(crate) fn opt_int(v: Option<u64>) -> crate::Result<Option<i64>> {
    v.map(int).transpose()
}

/// A JSON column, read.
pub(crate) struct Json<T>(pub(crate) T);

impl<T: serde::de::DeserializeOwned> FromSql for Json<T> {
    fn column_result(v: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = v.as_str()?;
        serde_json::from_str(text)
            .map(Json)
            .map_err(|e| FromSqlError::Other(Box::new(e)))
    }
}

/// A JSON column, written.
pub(crate) struct AsJson<'a, T>(pub(crate) &'a T);

impl<T: Serialize> ToSql for AsJson<'_, T> {
    fn to_sql(&self, a: Assign<'_>) -> rusqlite::Result<()> {
        serde_json::to_string(self.0)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?
            .to_sql(a)
    }
}

/// Reads a row's columns in order, so a record's reader lists its fields
/// once, in the order of its column list.
pub(crate) struct Cols<'r, 's> {
    row: &'r rusqlite::Row<'s>,
    next: usize,
}

impl<'r, 's> Cols<'r, 's> {
    pub(crate) fn new(row: &'r rusqlite::Row<'s>) -> Self {
        Self { row, next: 0 }
    }

    pub(crate) fn get<T: FromSql>(&mut self) -> rusqlite::Result<T> {
        let v = self.row.get(self.next)?;
        self.next += 1;
        Ok(v)
    }

    pub(crate) fn json<T: serde::de::DeserializeOwned>(&mut self) -> rusqlite::Result<T> {
        self.get::<Json<T>>().map(|j| j.0)
    }

    pub(crate) fn opt_json<T: serde::de::DeserializeOwned>(
        &mut self,
    ) -> rusqlite::Result<Option<T>> {
        self.get::<Option<Json<T>>>().map(|j| j.map(|j| j.0))
    }

    /// Four columns: size, modified, version, store ID.
    pub(crate) fn side(&mut self) -> rusqlite::Result<SideState> {
        Ok(SideState {
            size: self.get()?,
            modified: self.get()?,
            version: self.get()?,
            store_id: self.get()?,
        })
    }

    /// Two columns: hash kind and digest.
    pub(crate) fn hash(&mut self) -> rusqlite::Result<Option<ContentHash>> {
        let kind: Option<String> = self.get()?;
        let digest: Option<Vec<u8>> = self.get()?;
        Ok(match (kind, digest) {
            (Some(kind), Some(digest)) => Some(ContentHash { kind, digest }),
            _ => None,
        })
    }
}

/// The exclusive upper bound of the range of paths below `dir`: every path
/// under `dir` sorts at or after `dir/` and before `dir0`, because `0` is
/// the character after `/`.
pub(crate) fn subtree_range(dir: &str) -> (String, String) {
    (format!("{dir}/"), format!("{dir}0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_text_round_trips() {
        for side in Side::ALL {
            assert_eq!(Side::parse(side.as_str()), Some(*side));
        }
        assert_eq!(Side::parse("left"), None);
        assert_eq!(Side::Hub.other(), Side::Target);
        assert_eq!(
            serde_json::to_string(&EntryKind::Folder).unwrap(),
            "\"folder\""
        );
    }

    #[test]
    fn pages_cut_on_the_extra_row() {
        let page = Page::cut(vec![1, 2, 3], 2, |v| i64::from(*v));
        assert_eq!(page.items, vec![1, 2]);
        assert_eq!(page.next, Some(2));
        let last = Page::cut(vec![3], 2, |v| i64::from(*v));
        assert_eq!(last.next, None);
        assert_eq!(
            PageRequest {
                after: None,
                limit: 0
            }
            .clamped(),
            1
        );
        assert_eq!(PageRequest::first(1_000_000).clamped(), 1000);
    }

    #[test]
    fn subtree_range_brackets_descendants_only() {
        let (lo, hi) = subtree_range("a/b");
        for inside in ["a/b/c", "a/b/c/d", "a/b/\u{10ffff}"] {
            assert!(inside >= lo.as_str() && inside < hi.as_str(), "{inside}");
        }
        for outside in ["a/b", "a/b.txt", "a/b0", "a/bc/d", "a/c"] {
            assert!(
                !(outside >= lo.as_str() && outside < hi.as_str()),
                "{outside}"
            );
        }
    }

    #[test]
    fn sizes_that_do_not_fit_are_refused() {
        assert_eq!(int(5).unwrap(), 5);
        assert!(int(u64::MAX).is_err());
        assert_eq!(opt_int(None).unwrap(), None);
    }
}
