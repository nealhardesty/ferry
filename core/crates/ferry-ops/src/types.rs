//! The plain records that cross the binding (ARCHITECTURE §9.1).

use ferry_db::LocationId;
use ferry_store::{Entry, EntryKind, RelPath};

use crate::names::{extension, is_temporary};

/// What an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// A file.
    File,
    /// A folder.
    Folder,
    /// A symbolic link. Shown, never followed (SPEC §6.3).
    Link,
    /// Anything else the store reports: a device node, a Google Doc.
    Other,
}

impl From<EntryKind> for ItemKind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::File => Self::File,
            EntryKind::Folder => Self::Folder,
            EntryKind::Link => Self::Link,
            _ => Self::Other,
        }
    }
}

/// A place: a location and a path inside it. The root is the empty path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemRef {
    /// The location.
    pub location: LocationId,
    /// The path, relative to the location's root.
    pub path: String,
}

impl ItemRef {
    /// A place.
    #[must_use]
    pub fn new(location: LocationId, path: impl Into<String>) -> Self {
        Self {
            location,
            path: path.into(),
        }
    }
}

/// The mark Browse draws on a row (SPEC §17.2). Supplied by the caller
/// through an [`Overlay`](crate::Overlay); this crate only carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Mark {
    /// Matches the other side as of the last run.
    Synced,
    /// Changed here, not yet synced.
    WaitingToUpload,
    /// Changed there, not yet synced.
    WaitingToDownload,
    /// Has an open conflict.
    Conflict,
    /// Excluded: a placeholder. Opening it goes to the source.
    NotOnThisDevice,
    /// Excluded, with the copy kept.
    KeptNotSyncing,
    /// Sync cannot handle it; the reason is under Issues.
    Skipped,
}

/// One row of a file list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The location the row belongs to.
    pub location: LocationId,
    /// Its path in that location.
    pub path: String,
    /// Its name, as written. Extensions are always shown (SPEC §17.4).
    pub name: String,
    /// What it is.
    pub kind: ItemKind,
    /// Bytes. Absent for folders.
    pub size: Option<u64>,
    /// The store's modified time, Unix milliseconds.
    pub modified: Option<i64>,
    /// The store's version tag. Hand it back when saving an edit.
    pub version: Option<String>,
    /// The store's stable identity, where it has one.
    pub store_id: Option<String>,
    /// Hidden: the name begins with a dot, or the store flags it
    /// (SPEC §17.4). Shown dimmed.
    pub hidden: bool,
    /// The store says it cannot be changed.
    pub read_only: bool,
    /// The extension in lower case, without the dot. For icons and for
    /// sorting by kind.
    pub extension: String,
    /// The sync mark, when the caller supplied one.
    pub mark: Option<Mark>,
    /// Set when the row is a placeholder (SPEC §6.16): nothing is here, and
    /// opening it goes to this place instead.
    pub source: Option<ItemRef>,
    /// Something is under this name that cannot be read: a vault's file
    /// that was cut short (SPEC §10.4). Its kind is [`ItemKind::Other`];
    /// it cannot be opened or copied, and it can be deleted.
    pub damaged: bool,
}

impl Item {
    /// The row for a store's entry.
    #[must_use]
    pub fn from_entry(location: LocationId, entry: &Entry) -> Self {
        let name = entry.name().to_owned();
        Self {
            location,
            path: entry.path.as_str().to_owned(),
            hidden: entry.hidden || name.starts_with('.'),
            extension: if entry.is_folder() {
                String::new()
            } else {
                extension(&name)
            },
            name,
            kind: entry.kind.into(),
            size: entry.size,
            modified: entry.modified.map(ferry_store::Timestamp::as_millis),
            version: entry.version.as_ref().map(|v| v.as_str().to_owned()),
            store_id: entry.store_id.as_ref().map(|id| id.as_str().to_owned()),
            read_only: entry.read_only,
            mark: None,
            source: None,
            damaged: entry.damaged,
        }
    }

    /// Whether it is a folder.
    #[must_use]
    pub fn is_folder(&self) -> bool {
        self.kind == ItemKind::Folder
    }

    /// Whether it is a placeholder for something that is elsewhere.
    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        self.source.is_some()
    }

    /// Where it is.
    #[must_use]
    pub fn place(&self) -> ItemRef {
        ItemRef::new(self.location, self.path.clone())
    }
}

/// Whether a list should show an entry at all. Ferry's own temporary files
/// are never shown (SPEC §6.6).
pub(crate) fn is_listable(entry: &Entry) -> bool {
    !is_temporary(entry.name())
}

/// What is known about a file at one moment: enough to tell later whether
/// it changed (SPEC §6.1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileStamp {
    /// Bytes.
    pub size: Option<u64>,
    /// Modified time, Unix milliseconds.
    pub modified: Option<i64>,
    /// Version tag.
    pub version: Option<String>,
    /// The location's [`place_number`](ferry_db::Location::place_number)
    /// before it was read. Under another number it was another place, where
    /// a size, a time and a tag say nothing about the file that is there
    /// now. `None`: not known, and not asked about.
    pub place: Option<i64>,
}

impl FileStamp {
    /// The stamp of an entry.
    #[must_use]
    pub fn of(entry: &Entry) -> Self {
        Self {
            size: entry.size,
            modified: entry.modified.map(ferry_store::Timestamp::as_millis),
            version: entry.version.as_ref().map(|v| v.as_str().to_owned()),
            place: None,
        }
    }

    /// The same, read at the place with this number.
    #[must_use]
    pub fn at_place(mut self, place: i64) -> Self {
        self.place = Some(place);
        self
    }

    /// Whether an entry, read at the place with this number, still looks
    /// like this.
    #[must_use]
    pub(crate) fn matches_at(&self, entry: &Entry, place: i64) -> bool {
        self.place.is_none_or(|then| then == place) && self.matches(entry)
    }

    /// Whether an entry still looks like this. A version tag settles it
    /// where both have one; otherwise size and modified time do, exactly:
    /// both readings come from the same store.
    #[must_use]
    pub fn matches(&self, entry: &Entry) -> bool {
        let other = Self::of(entry);
        match (&self.version, &other.version) {
            (Some(mine), Some(theirs)) => mine == theirs,
            _ => self.size == other.size && self.modified == other.modified,
        }
    }
}

/// Joins a folder and a name that came across the binding.
pub(crate) fn child(dir: &RelPath, name: &str) -> ferry_store::Result<RelPath> {
    dir.join(name)
}
