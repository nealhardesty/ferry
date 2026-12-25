//! What Browse remembers: `favourite`, `recent`, `folder_view`,
//! `listing_cache`, `thumb`, `change_cursor`.
//!
//! None of this is needed for correctness. The listing cache and the
//! thumbnail records can be deleted at any time without loss
//! (ARCHITECTURE §8).

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::settings::{self, keys};
use crate::types::{
    Cols, DAY_MS, EntryKind, LocationId, UnixMillis, int, subtree_range, text_enum,
};

// ---------------------------------------------------------------- favourites

/// A pinned folder or file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Favourite {
    /// The row.
    pub id: i64,
    /// The location.
    pub location_id: LocationId,
    /// The path in it.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// The name shown, which the user can change.
    pub name: String,
    /// Its place in the list.
    pub position: i64,
    /// When it was pinned.
    pub created_at: UnixMillis,
}

const FAVOURITE_COLS: &str = "id, location_id, path, kind, name, position, created_at";

fn favourite_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Favourite> {
    let mut c = Cols::new(row);
    Ok(Favourite {
        id: c.get()?,
        location_id: c.get()?,
        path: c.get()?,
        kind: c.get()?,
        name: c.get()?,
        position: c.get()?,
        created_at: c.get()?,
    })
}

fn favourite_at(c: &Sqlite, location: LocationId, path: &str) -> Result<Option<Favourite>> {
    Ok(c.prepare_cached(&format!(
        "SELECT {FAVOURITE_COLS} FROM favourite WHERE location_id = ?1 AND path = ?2"
    ))?
    .query_row(params![location, path], favourite_row)
    .optional()?)
}

/// Favourites.
impl Db {
    /// Pins a folder or file at the end of the list. Pinning one that is
    /// already pinned renames it and leaves it where it is.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist.
    pub fn add_favourite(
        &self,
        location: LocationId,
        path: &str,
        kind: EntryKind,
        name: &str,
        now: UnixMillis,
    ) -> Result<Favourite> {
        self.write(|tx| {
            tx.prepare_cached(
                "INSERT INTO favourite (location_id, path, kind, name, position, created_at) \
                 VALUES (?1, ?2, ?3, ?4, (SELECT ifnull(max(position), -1) + 1 FROM favourite), ?5) \
                 ON CONFLICT (location_id, path) DO UPDATE SET name = excluded.name, kind = excluded.kind",
            )?
            .execute(params![location, path, kind, name, now])
            .map_err(|e| Error::from(e).on("favourite"))?;
            favourite_at(tx, location, path)?.ok_or_else(|| Error::not_found("favourite", path))
        })
    }

    /// Every favourite, in list order. Part of the configuration export
    /// (SPEC §13).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn favourites(&self) -> Result<Vec<Favourite>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {FAVOURITE_COLS} FROM favourite ORDER BY position, id"
                ))?
                .query_map([], favourite_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The favourite at a path, if it is pinned.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn favourite_at(&self, location: LocationId, path: &str) -> Result<Option<Favourite>> {
        self.read(|c| favourite_at(c, location, path))
    }

    /// Unpins. Returns whether it was pinned.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn remove_favourite(&self, location: LocationId, path: &str) -> Result<bool> {
        self.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM favourite WHERE location_id = ?1 AND path = ?2",
                params![location, path],
            )? > 0)
        })
    }

    /// Puts the favourites in the given order, by ID. Favourites not named
    /// follow the named ones.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reorder_favourites(&self, order: &[i64]) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE favourite SET position = position + ?1",
                [i64::try_from(order.len()).unwrap_or(i64::MAX)],
            )?;
            for (i, id) in order.iter().enumerate() {
                tx.prepare_cached("UPDATE favourite SET position = ?2 WHERE id = ?1")?
                    .execute(params![id, i64::try_from(i).unwrap_or(i64::MAX)])?;
            }
            Ok(())
        })
    }

    /// Follows a rename or move made in Ferry, so the pin stays on its
    /// item: re-keys the favourite at `from`, and any below it, under `to`.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn move_favourites(&self, location: LocationId, from: &str, to: &str) -> Result<()> {
        let (lo, hi) = subtree_range(from);
        self.write(|tx| {
            tx.execute(
                "UPDATE OR REPLACE favourite SET path = ?3 || substr(path, length(?2) + 1) \
                 WHERE location_id = ?1 AND (path = ?2 OR (path >= ?4 AND path < ?5))",
                params![location, from, to, lo, hi],
            )?;
            Ok(())
        })
    }
}

// ------------------------------------------------------------------- recents

/// An opened folder or file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// The location.
    pub location_id: LocationId,
    /// The path in it.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// When it was last opened.
    pub opened_at: UnixMillis,
}

/// Recents.
impl Db {
    /// Notes that a folder or file was opened, **applying the Recents
    /// settings in the same transaction** (SPEC §18): nothing is recorded
    /// when recents are off, for a location the user left out, or for a
    /// location inside a vault, which is always left out. The list is then
    /// cut to the number the settings allow for that kind.
    ///
    /// Returns whether it was recorded.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn record_recent(
        &self,
        location: LocationId,
        path: &str,
        kind: EntryKind,
        now: UnixMillis,
    ) -> Result<bool> {
        self.write(|tx| {
            if !settings::get(tx, &keys::RECENTS_ENABLED)? || settings::recents_excluded(tx)?.contains(&location) {
                return Ok(false);
            }
            let location_kind: Option<String> = tx
                .prepare_cached("SELECT kind FROM location WHERE id = ?1")?
                .query_row([location], |r| r.get(0))
                .optional()?;
            match location_kind.as_deref() {
                None | Some("vault") => return Ok(false),
                Some(_) => {}
            }
            tx.prepare_cached(
                "INSERT INTO recent (location_id, path, kind, opened_at) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT (location_id, path) DO UPDATE SET kind = excluded.kind, opened_at = excluded.opened_at",
            )?
            .execute(params![location, path, kind, now])?;
            let keep = match kind {
                EntryKind::File => settings::get(tx, &keys::RECENTS_FILES)?,
                EntryKind::Folder => settings::get(tx, &keys::RECENTS_FOLDERS)?,
            };
            trim_recents(tx, kind, keep)?;
            Ok(true)
        })
    }

    /// The most recently opened items, newest first: files, folders, or
    /// both when `kind` is `None`.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn recents(&self, kind: Option<EntryKind>, limit: u32) -> Result<Vec<Recent>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(
                    "SELECT location_id, path, kind, opened_at FROM recent WHERE (?1 IS NULL OR kind = ?1) \
                     ORDER BY opened_at DESC, id DESC LIMIT ?2",
                )?
                .query_map(params![kind, limit.max(1)], |r| {
                    Ok(Recent { location_id: r.get(0)?, path: r.get(1)?, kind: r.get(2)?, opened_at: r.get(3)? })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Forgets one recent. Returns whether it was there.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn remove_recent(&self, location: LocationId, path: &str) -> Result<bool> {
        self.write(|tx| {
            Ok(tx.execute(
                "DELETE FROM recent WHERE location_id = ?1 AND path = ?2",
                params![location, path],
            )? > 0)
        })
    }

    /// Forgets every recent.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_recents(&self) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM recent", [])?;
            Ok(())
        })
    }
}

/// Keeps the newest `keep` recents of one kind.
fn trim_recents(c: &Sqlite, kind: EntryKind, keep: u32) -> Result<u64> {
    let n = c
        .prepare_cached(
            "DELETE FROM recent WHERE kind = ?1 AND id NOT IN \
             (SELECT id FROM recent WHERE kind = ?1 ORDER BY opened_at DESC, id DESC LIMIT ?2)",
        )?
        .execute(params![kind, keep])?;
    Ok(n as u64)
}

/// Applies the Recents settings to what is already stored: called by
/// [`Db::prune`], so that lowering a number or switching recents off takes
/// effect without waiting for the next file to be opened.
pub(crate) fn enforce_recents_settings(c: &Sqlite) -> Result<u64> {
    if !settings::get(c, &keys::RECENTS_ENABLED)? {
        return Ok(c.execute("DELETE FROM recent", [])? as u64);
    }
    let mut removed = trim_recents(c, EntryKind::File, settings::get(c, &keys::RECENTS_FILES)?)?
        + trim_recents(
            c,
            EntryKind::Folder,
            settings::get(c, &keys::RECENTS_FOLDERS)?,
        )?;
    for location in settings::recents_excluded(c)? {
        removed += c.execute("DELETE FROM recent WHERE location_id = ?1", [location])? as u64;
    }
    removed += c.execute(
        "DELETE FROM recent WHERE location_id IN (SELECT id FROM location WHERE kind = 'vault')",
        [],
    )? as u64;
    Ok(removed)
}

// -------------------------------------------------------------- folder views

text_enum!(
    /// How a folder is shown (SPEC §17.4). Two panes is a window layout,
    /// not a folder's view, and is not remembered here.
    ViewKind {
        /// Name, size, date and sync mark.
        List => "list",
        /// A thumbnail grid.
        Icons => "icons",
        /// Folders expand in place.
        Tree => "tree",
        /// Full-screen swipe through media.
        Slideshow => "slideshow",
    }
);

text_enum!(
    /// What a folder is sorted by (SPEC §17.4).
    SortKey {
        /// By name.
        Name => "name",
        /// By modified date.
        Date => "date",
        /// By size.
        Size => "size",
        /// By kind.
        Kind => "kind",
    }
);

text_enum!(
    /// The size of icons in the icon view.
    IconSize {
        /// Small.
        Small => "small",
        /// Medium.
        Medium => "medium",
        /// Large.
        Large => "large",
    }
);

/// The view settings remembered for one folder. Each is `None` until the
/// user changes it there, and then the default in Settings applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderView {
    /// The view.
    pub view: Option<ViewKind>,
    /// What it is sorted by.
    pub sort_key: Option<SortKey>,
    /// Sorted descending.
    pub sort_descending: Option<bool>,
    /// Folders before files.
    pub folders_first: Option<bool>,
    /// The icon size.
    pub icon_size: Option<IconSize>,
    /// Hidden files shown. This switch is remembered for each location,
    /// not each folder (SPEC §17.4): it is read from and written to the
    /// location's root, `""`.
    pub show_hidden: Option<bool>,
}

impl FolderView {
    /// True when nothing is remembered.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Folder views.
impl Db {
    /// The view settings remembered for a folder: all `None` when the
    /// folder has none.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn folder_view(&self, location: LocationId, path: &str) -> Result<FolderView> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT view, sort_key, sort_descending, folders_first, icon_size, show_hidden FROM folder_view \
                 WHERE location_id = ?1 AND path = ?2",
            )?
            .query_row(params![location, path], |r| {
                Ok(FolderView {
                    view: r.get(0)?,
                    sort_key: r.get(1)?,
                    sort_descending: r.get(2)?,
                    folders_first: r.get(3)?,
                    icon_size: r.get(4)?,
                    show_hidden: r.get(5)?,
                })
            })
            .optional()?
            .unwrap_or_default())
        })
    }

    /// Remembers a folder's view settings. Setting all of them to `None`
    /// removes the row.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist.
    pub fn set_folder_view(
        &self,
        location: LocationId,
        path: &str,
        view: &FolderView,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            if view.is_default() {
                tx.execute("DELETE FROM folder_view WHERE location_id = ?1 AND path = ?2", params![location, path])?;
                return Ok(());
            }
            tx.prepare_cached(
                "INSERT OR REPLACE INTO folder_view (location_id, path, view, sort_key, sort_descending, \
                 folders_first, icon_size, show_hidden, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?
            .execute(params![
                location,
                path,
                view.view,
                view.sort_key,
                view.sort_descending,
                view.folders_first,
                view.icon_size,
                view.show_hidden,
                now
            ])
            .map_err(|e| Error::from(e).on("folder_view"))?;
            Ok(())
        })
    }

    /// Forgets every remembered view, in one location or in all: "reset
    /// all folders to the default view".
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_folder_views(&self, location: Option<LocationId>) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM folder_view WHERE ?1 IS NULL OR location_id = ?1",
                [location],
            )?;
            Ok(())
        })
    }
}

// ------------------------------------------------------------- listing cache

/// A folder's last listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedListing {
    /// When the store was listed.
    pub listed_at: UnixMillis,
    /// How many entries it has.
    pub entry_count: u32,
    /// The entries, in the caller's own encoding. This crate stores the
    /// bytes and does not read them.
    pub entries: Vec<u8>,
}

/// The listing cache. It lets Browse open instantly and work offline
/// (ARCHITECTURE §8), and supplies placeholders when the source cannot be
/// reached (SPEC §6.16).
impl Db {
    /// Stores a folder's listing, replacing the one before.
    ///
    /// Listings of locations inside a vault hold decrypted names. Whether
    /// to cache them at all is the caller's decision; this crate stores
    /// what it is given.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist.
    pub fn put_listing(
        &self,
        location: LocationId,
        path: &str,
        entries: &[u8],
        entry_count: u32,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached(
                "INSERT OR REPLACE INTO listing_cache (location_id, path, listed_at, used_at, entry_count, entries) \
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
            )?
            .execute(params![location, path, now, entry_count, entries])
            .map_err(|e| Error::from(e).on("listing_cache"))?;
            Ok(())
        })
    }

    /// A folder's cached listing, if there is one. Reading it counts as
    /// use, which is what retention goes by; the time of use is rewritten
    /// at most once a day, so browsing does not write on every folder.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn listing(
        &self,
        location: LocationId,
        path: &str,
        now: UnixMillis,
    ) -> Result<Option<CachedListing>> {
        let found = self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT listed_at, entry_count, entries, used_at FROM listing_cache WHERE location_id = ?1 AND path = ?2",
            )?
            .query_row(params![location, path], |r| {
                Ok((
                    CachedListing { listed_at: r.get(0)?, entry_count: r.get(1)?, entries: r.get(2)? },
                    r.get::<_, UnixMillis>(3)?,
                ))
            })
            .optional()?)
        })?;
        let Some((listing, used_at)) = found else {
            return Ok(None);
        };
        if now - used_at >= DAY_MS {
            self.write(|tx| {
                tx.prepare_cached(
                    "UPDATE listing_cache SET used_at = ?3 WHERE location_id = ?1 AND path = ?2",
                )?
                .execute(params![location, path, now])?;
                Ok(())
            })?;
        }
        Ok(Some(listing))
    }

    /// The cached folders at or below `dir`, in path order, with the time
    /// each was listed: where a name search looks first (SPEC §9.4).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn cached_folders(
        &self,
        location: LocationId,
        dir: &str,
    ) -> Result<Vec<(String, UnixMillis)>> {
        let (lo, hi) = subtree_range(dir);
        self.read(|c| {
            let rows = c
                .prepare_cached(
                    "SELECT path, listed_at FROM listing_cache WHERE location_id = ?1 \
                     AND (?2 = '' OR path = ?2 OR (path >= ?3 AND path < ?4)) ORDER BY path",
                )?
                .query_map(params![location, dir, lo, hi], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Drops the cached listing of `dir` and of every folder below it:
    /// after a rename, a delete, or anything else that makes them stale.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn drop_listings(&self, location: LocationId, dir: &str) -> Result<()> {
        let (lo, hi) = subtree_range(dir);
        self.write(|tx| {
            tx.execute(
                "DELETE FROM listing_cache WHERE location_id = ?1 AND (?2 = '' OR path = ?2 OR (path >= ?3 AND path < ?4))",
                params![location, dir, lo, hi],
            )?;
            Ok(())
        })
    }

    /// Drops the cached listing of `dir` alone: its own contents changed
    /// and nothing is known about the folders below it.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn drop_listing(&self, location: LocationId, dir: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM listing_cache WHERE location_id = ?1 AND path = ?2",
                params![location, dir],
            )?;
            Ok(())
        })
    }

    /// Empties the listing cache. Nothing is lost by it.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_listing_cache(&self) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM listing_cache", [])?;
            Ok(())
        })
    }
}

// ---------------------------------------------------------------- thumbnails

/// A thumbnail that was just made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewThumb {
    /// The source's location.
    pub location_id: LocationId,
    /// The source's path.
    pub path: String,
    /// What identifies this content of the source: its version tag, or its
    /// size and modified time joined (SPEC §9.6).
    pub version: String,
    /// The size class in pixels: 256 or 1,024.
    pub size_class: u32,
    /// The file's name in the thumbnail folder. Unique.
    pub file_name: String,
    /// The file's size.
    pub bytes: u64,
}

/// Thumbnails. The table is the index of the thumbnail folder; the files
/// are the caller's. Every call that removes records returns the file names
/// to delete. Thumbnails of vault files are kept in memory only (SPEC §9.6)
/// and never reach this table.
impl Db {
    /// The cached thumbnail of a file in one size, if it is of this
    /// version of the file: its file name. Finding it counts as use; the
    /// time of use is rewritten at most once an hour.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn thumb(
        &self,
        location: LocationId,
        path: &str,
        size_class: u32,
        version: &str,
        now: UnixMillis,
    ) -> Result<Option<String>> {
        let found = self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT id, file_name, last_used_at FROM thumb \
                 WHERE location_id = ?1 AND path = ?2 AND size_class = ?3 AND version = ?4",
            )?
            .query_row(params![location, path, size_class, version], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, UnixMillis>(2)?,
                ))
            })
            .optional()?)
        })?;
        let Some((id, file_name, last_used_at)) = found else {
            return Ok(None);
        };
        if now - last_used_at >= 60 * 60 * 1000 {
            self.write(|tx| {
                tx.prepare_cached("UPDATE thumb SET last_used_at = ?2 WHERE id = ?1")?
                    .execute(params![id, now])?;
                Ok(())
            })?;
        }
        Ok(Some(file_name))
    }

    /// Records a thumbnail. If one of another version was cached for the
    /// same file and size, its record is replaced and its file name is
    /// returned for deletion.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist;
    /// [`Error::Duplicate`] if the file name is already in use.
    pub fn put_thumb(&self, new: &NewThumb, now: UnixMillis) -> Result<Option<String>> {
        self.write(|tx| {
            let old: Option<(i64, String)> = tx
                .prepare_cached("SELECT id, file_name FROM thumb WHERE location_id = ?1 AND path = ?2 AND size_class = ?3")?
                .query_row(params![new.location_id, new.path, new.size_class], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            if let Some((id, _)) = &old {
                tx.prepare_cached("DELETE FROM thumb WHERE id = ?1")?.execute([id])?;
            }
            tx.prepare_cached(
                "INSERT INTO thumb (location_id, path, version, size_class, file_name, bytes, last_used_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![new.location_id, new.path, new.version, new.size_class, new.file_name, int(new.bytes)?, now])
            .map_err(|e| Error::from(e).on("thumb"))?;
            Ok(old.map(|(_, name)| name).filter(|name| *name != new.file_name))
        })
    }

    /// The bytes the cached thumbnails take.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn thumb_cache_bytes(&self) -> Result<u64> {
        self.read(|c| Ok(c.query_row("SELECT ifnull(sum(bytes), 0) FROM thumb", [], |r| r.get(0))?))
    }

    /// Brings the cache down to `max_bytes` by forgetting the least
    /// recently used thumbnails first (SPEC §9.6), and returns their file
    /// names for deletion.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn evict_thumbs(&self, max_bytes: u64) -> Result<Vec<String>> {
        self.write(|tx| {
            let mut total: u64 =
                tx.query_row("SELECT ifnull(sum(bytes), 0) FROM thumb", [], |r| r.get(0))?;
            let mut evicted = Vec::new();
            if total <= max_bytes {
                return Ok(evicted);
            }
            let victims: Vec<(i64, String, u64)> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT id, file_name, bytes FROM thumb ORDER BY last_used_at, id",
                )?;
                let mut rows = stmt.query([])?;
                let mut victims = Vec::new();
                let mut left = total;
                while left > max_bytes
                    && let Some(row) = rows.next()?
                {
                    let bytes: u64 = row.get(2)?;
                    left = left.saturating_sub(bytes);
                    victims.push((row.get(0)?, row.get(1)?, bytes));
                }
                victims
            };
            for (id, name, bytes) in victims {
                tx.prepare_cached("DELETE FROM thumb WHERE id = ?1")?
                    .execute([id])?;
                total = total.saturating_sub(bytes);
                evicted.push(name);
            }
            Ok(evicted)
        })
    }

    /// Forgets the thumbnails of `path` and of everything below it, and
    /// returns their file names for deletion: after a delete or a rename.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_thumbs(&self, location: LocationId, path: &str) -> Result<Vec<String>> {
        let (lo, hi) = subtree_range(path);
        self.write(|tx| {
            let names = tx
                .prepare_cached(
                    "DELETE FROM thumb WHERE location_id = ?1 AND (?2 = '' OR path = ?2 OR (path >= ?3 AND path < ?4)) \
                     RETURNING file_name",
                )?
                .query_map(params![location, path, lo, hi], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(names)
        })
    }

    /// Forgets every thumbnail of a location and returns the file names
    /// for deletion. Call it before [`Db::delete_location`].
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_thumbs_of_location(&self, location: LocationId) -> Result<Vec<String>> {
        self.forget_thumbs(location, "")
    }

    /// Every file name the index knows, in name order. A file in the
    /// thumbnail folder that is not in this list is an orphan and can be
    /// deleted; a name in this list with no file is forgotten with
    /// [`Db::forget_thumb_files`].
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn thumb_file_names(&self) -> Result<Vec<String>> {
        self.read(|c| {
            let rows = c
                .prepare_cached("SELECT file_name FROM thumb ORDER BY file_name")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Forgets thumbnails by file name: the system purged the cache
    /// folder, or the files are gone for another reason.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_thumb_files(&self, file_names: &[String]) -> Result<()> {
        self.write(|tx| {
            for name in file_names {
                tx.prepare_cached("DELETE FROM thumb WHERE file_name = ?1")?
                    .execute([name])?;
            }
            Ok(())
        })
    }

    /// Empties the index and returns every file name for deletion.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_thumbs(&self) -> Result<Vec<String>> {
        self.write(|tx| {
            let names = tx
                .prepare("DELETE FROM thumb RETURNING file_name")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(names)
        })
    }
}

// ------------------------------------------------------------ change cursors

/// Where a location's change feed was read up to (ARCHITECTURE §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeCursor {
    /// The store's own cursor. Opaque.
    pub cursor: String,
    /// When it was saved.
    pub updated_at: UnixMillis,
}

/// Change cursors.
impl Db {
    /// A location's saved cursor, if it has one.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn change_cursor(&self, location: LocationId) -> Result<Option<ChangeCursor>> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT cursor, updated_at FROM change_cursor WHERE location_id = ?1",
            )?
            .query_row([location], |r| {
                Ok(ChangeCursor {
                    cursor: r.get(0)?,
                    updated_at: r.get(1)?,
                })
            })
            .optional()?)
        })
    }

    /// Saves a location's cursor. Save it only after everything the feed
    /// reported up to it has been acted on: a cursor saved early skips
    /// changes for good.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist.
    pub fn set_change_cursor(
        &self,
        location: LocationId,
        cursor: &str,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached("INSERT OR REPLACE INTO change_cursor (location_id, cursor, updated_at) VALUES (?1, ?2, ?3)")?
                .execute(params![location, cursor, now])
                .map_err(|e| Error::from(e).on("change_cursor"))?;
            Ok(())
        })
    }

    /// Forgets a location's cursor, so the next run lists in full: the
    /// store said the cursor is too old, or a sync was reset.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if it had none.
    pub fn clear_change_cursor(&self, location: LocationId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "DELETE FROM change_cursor WHERE location_id = ?1",
                [location],
            )?;
            changed_one(n, "change_cursor", location)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::{LocationSpec, VaultSpec};

    fn location(db: &Db, name: &str) -> LocationId {
        db.create_location(&LocationSpec::device(name, format!("/{name}")), 1)
            .unwrap()
            .id
    }

    #[test]
    fn favourites_are_pinned_ordered_and_follow_renames() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        let docs = db
            .add_favourite(loc, "docs", EntryKind::Folder, "Docs", 1)
            .unwrap();
        let cv = db
            .add_favourite(loc, "docs/cv.pdf", EntryKind::File, "CV", 2)
            .unwrap();
        let pics = db
            .add_favourite(loc, "pics", EntryKind::Folder, "Pictures", 3)
            .unwrap();
        assert_eq!((docs.position, cv.position, pics.position), (0, 1, 2));

        let again = db
            .add_favourite(loc, "docs", EntryKind::Folder, "Documents", 9)
            .unwrap();
        assert_eq!(
            (
                again.id,
                again.name.as_str(),
                again.position,
                again.created_at
            ),
            (docs.id, "Documents", 0, 1)
        );

        db.reorder_favourites(&[pics.id, docs.id]).unwrap();
        let names = |db: &Db| {
            db.favourites()
                .unwrap()
                .into_iter()
                .map(|f| f.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&db), ["Pictures", "Documents", "CV"]);

        db.move_favourites(loc, "docs", "papers").unwrap();
        assert!(db.favourite_at(loc, "docs").unwrap().is_none());
        assert_eq!(db.favourite_at(loc, "papers").unwrap().unwrap().id, docs.id);
        assert_eq!(
            db.favourite_at(loc, "papers/cv.pdf").unwrap().unwrap().id,
            cv.id
        );

        assert!(db.remove_favourite(loc, "pics").unwrap());
        assert!(!db.remove_favourite(loc, "pics").unwrap());
        assert!(matches!(
            db.add_favourite(LocationId(404), "x", EntryKind::File, "x", 1),
            Err(Error::InUse("favourite"))
        ));

        db.delete_location(loc).unwrap();
        assert!(
            db.favourites().unwrap().is_empty(),
            "favourites go with their location"
        );
    }

    #[test]
    fn recents_are_capped_by_the_settings() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        db.set_setting(&keys::RECENTS_FILES, &3, 0).unwrap();
        db.set_setting(&keys::RECENTS_FOLDERS, &2, 0).unwrap();
        for i in 0..5 {
            assert!(
                db.record_recent(loc, &format!("f{i}"), EntryKind::File, 10 + i)
                    .unwrap()
            );
            assert!(
                db.record_recent(loc, &format!("d{i}"), EntryKind::Folder, 10 + i)
                    .unwrap()
            );
        }
        let paths = |kind| {
            db.recents(kind, 100)
                .unwrap()
                .into_iter()
                .map(|r| r.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(Some(EntryKind::File)), ["f4", "f3", "f2"]);
        assert_eq!(paths(Some(EntryKind::Folder)), ["d4", "d3"]);
        assert_eq!(paths(None).len(), 5);

        // Opening one again moves it to the front without adding a row.
        db.record_recent(loc, "f2", EntryKind::File, 99).unwrap();
        assert_eq!(paths(Some(EntryKind::File)), ["f2", "f4", "f3"]);
        assert_eq!(
            db.recents(Some(EntryKind::File), 1).unwrap()[0].opened_at,
            99
        );

        assert!(db.remove_recent(loc, "f2").unwrap());
        assert!(!db.remove_recent(loc, "f2").unwrap());
        db.clear_recents().unwrap();
        assert!(paths(None).is_empty());
    }

    #[test]
    fn recents_leave_out_what_the_settings_and_the_spec_say() {
        let db = Db::open_in_memory().unwrap();
        let (plain, private) = (location(&db, "plain"), location(&db, "private"));
        let vault = db.create_vault(&VaultSpec::new(plain, "V"), 1).unwrap();
        let inside = db
            .create_location(&LocationSpec::vault("V", vault.id), 1)
            .unwrap()
            .id;

        db.set_setting(&keys::RECENTS_EXCLUDED_LOCATIONS, &vec![private], 0)
            .unwrap();
        assert!(db.record_recent(plain, "a", EntryKind::File, 1).unwrap());
        assert!(
            !db.record_recent(private, "a", EntryKind::File, 2).unwrap(),
            "a location the user left out"
        );
        assert!(
            !db.record_recent(inside, "a", EntryKind::File, 3).unwrap(),
            "vaults are always left out"
        );
        assert!(
            !db.record_recent(LocationId(404), "a", EntryKind::File, 4)
                .unwrap()
        );
        assert_eq!(db.recents(None, 10).unwrap().len(), 1);

        db.set_setting(&keys::RECENTS_ENABLED, &false, 0).unwrap();
        assert!(!db.record_recent(plain, "b", EntryKind::File, 5).unwrap());
        assert_eq!(
            db.recents(None, 10).unwrap().len(),
            1,
            "switching off does not record; pruning clears"
        );
    }

    #[test]
    fn folder_views_remember_only_what_was_changed() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        assert!(db.folder_view(loc, "photos").unwrap().is_default());

        let view = FolderView {
            view: Some(ViewKind::Icons),
            sort_key: Some(SortKey::Date),
            sort_descending: Some(true),
            folders_first: Some(false),
            icon_size: Some(IconSize::Large),
            show_hidden: None,
        };
        db.set_folder_view(loc, "photos", &view, 1).unwrap();
        db.set_folder_view(
            loc,
            "",
            &FolderView {
                show_hidden: Some(false),
                ..Default::default()
            },
            1,
        )
        .unwrap();
        assert_eq!(db.folder_view(loc, "photos").unwrap(), view);
        assert_eq!(db.folder_view(loc, "").unwrap().show_hidden, Some(false));
        assert!(
            db.folder_view(loc, "photos/2026").unwrap().is_default(),
            "views are not inherited here"
        );

        db.set_folder_view(
            loc,
            "photos",
            &FolderView {
                view: Some(ViewKind::List),
                ..Default::default()
            },
            2,
        )
        .unwrap();
        assert_eq!(
            db.folder_view(loc, "photos").unwrap().sort_key,
            None,
            "the whole row is replaced"
        );
        db.set_folder_view(loc, "photos", &FolderView::default(), 3)
            .unwrap();
        assert_eq!(
            db.stats().unwrap().rows("folder_view"),
            1,
            "an all-default view is not stored"
        );

        let other = location(&db, "b");
        db.set_folder_view(other, "x", &view, 1).unwrap();
        db.clear_folder_views(Some(loc)).unwrap();
        assert_eq!(db.stats().unwrap().rows("folder_view"), 1);
        db.clear_folder_views(None).unwrap();
        assert_eq!(db.stats().unwrap().rows("folder_view"), 0);
        assert!(matches!(
            db.set_folder_view(LocationId(404), "", &view, 1),
            Err(Error::InUse("folder_view"))
        ));
    }

    #[test]
    fn listings_are_cached_per_folder_and_dropped_by_subtree() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        for path in ["", "docs", "docs/old", "docs2", "pics"] {
            db.put_listing(loc, path, path.as_bytes(), 3, 100).unwrap();
        }
        let hit = db.listing(loc, "docs", 200).unwrap().unwrap();
        assert_eq!(
            (hit.listed_at, hit.entry_count, hit.entries.as_slice()),
            (100, 3, &b"docs"[..])
        );
        assert!(db.listing(loc, "absent", 200).unwrap().is_none());

        db.put_listing(loc, "docs", b"new", 1, 300).unwrap();
        assert_eq!(
            db.listing(loc, "docs", 300).unwrap().unwrap().entries,
            b"new"
        );

        let under = |dir: &str| {
            db.cached_folders(loc, dir)
                .unwrap()
                .into_iter()
                .map(|(p, _)| p)
                .collect::<Vec<_>>()
        };
        assert_eq!(under("docs"), ["docs", "docs/old"]);
        assert_eq!(under("").len(), 5);

        db.drop_listings(loc, "docs").unwrap();
        assert_eq!(under(""), ["", "docs2", "pics"]);
        db.drop_listings(loc, "").unwrap();
        assert!(under("").is_empty());

        db.put_listing(loc, "x", b"", 0, 1).unwrap();
        db.clear_listing_cache().unwrap();
        assert!(db.listing(loc, "x", 1).unwrap().is_none());
        assert!(matches!(
            db.put_listing(LocationId(404), "", b"", 0, 1),
            Err(Error::InUse("listing_cache"))
        ));
    }

    #[test]
    fn reading_a_listing_counts_as_use_at_most_once_a_day() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        db.put_listing(loc, "docs", b"x", 1, 0).unwrap();
        let used = |db: &Db| {
            db.read(|c| {
                Ok(c.query_row("SELECT used_at FROM listing_cache", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap()
        };
        db.listing(loc, "docs", DAY_MS - 1).unwrap();
        assert_eq!(used(&db), 0, "within a day: no write");
        db.listing(loc, "docs", DAY_MS).unwrap();
        assert_eq!(used(&db), DAY_MS);
    }

    fn thumb(location: LocationId, path: &str, version: &str, size: u32, bytes: u64) -> NewThumb {
        NewThumb {
            location_id: location,
            path: path.into(),
            version: version.into(),
            size_class: size,
            file_name: format!("{}-{version}-{size}.jpg", path.replace('/', "_")),
            bytes,
        }
    }

    #[test]
    fn thumbnails_are_keyed_by_version_and_evicted_least_recently_used_first() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        assert_eq!(
            db.put_thumb(&thumb(loc, "a.jpg", "v1", 256, 100), 10)
                .unwrap(),
            None
        );
        assert_eq!(
            db.put_thumb(&thumb(loc, "a.jpg", "v1", 1024, 400), 11)
                .unwrap(),
            None
        );
        assert_eq!(
            db.put_thumb(&thumb(loc, "b.jpg", "v1", 256, 100), 12)
                .unwrap(),
            None
        );
        assert_eq!(
            db.put_thumb(&thumb(loc, "dir/c.jpg", "v1", 256, 100), 13)
                .unwrap(),
            None
        );

        assert_eq!(
            db.thumb(loc, "a.jpg", 256, "v1", 20).unwrap().as_deref(),
            Some("a.jpg-v1-256.jpg")
        );
        assert_eq!(
            db.thumb(loc, "a.jpg", 256, "v2", 20).unwrap(),
            None,
            "the file changed: a miss"
        );
        assert_eq!(db.thumb(loc, "a.jpg", 512, "v1", 20).unwrap(), None);

        // A new version replaces the old record and names the old file.
        let old = db
            .put_thumb(&thumb(loc, "a.jpg", "v2", 256, 150), 30)
            .unwrap();
        assert_eq!(old.as_deref(), Some("a.jpg-v1-256.jpg"));
        assert_eq!(db.thumb_cache_bytes().unwrap(), 750);

        // Using b.jpg an hour later makes it the most recently used.
        db.thumb(loc, "b.jpg", 256, "v1", 12 + 3_600_000).unwrap();
        assert!(db.evict_thumbs(750).unwrap().is_empty());
        let evicted = db.evict_thumbs(300).unwrap();
        assert_eq!(
            evicted,
            ["a.jpg-v1-1024.jpg", "dir_c.jpg-v1-256.jpg"],
            "oldest use first, until it fits"
        );
        assert_eq!(db.thumb_cache_bytes().unwrap(), 250);
        assert_eq!(
            db.thumb_file_names().unwrap(),
            ["a.jpg-v2-256.jpg", "b.jpg-v1-256.jpg"]
        );

        db.forget_thumb_files(&["b.jpg-v1-256.jpg".to_owned()])
            .unwrap();
        assert_eq!(db.thumb_file_names().unwrap(), ["a.jpg-v2-256.jpg"]);

        let mut clash = thumb(loc, "z.jpg", "v1", 256, 1);
        clash.file_name = "a.jpg-v2-256.jpg".into();
        assert!(matches!(
            db.put_thumb(&clash, 1),
            Err(Error::Duplicate("thumb"))
        ));
        assert!(matches!(
            db.put_thumb(&thumb(LocationId(404), "x", "v", 256, 1), 1),
            Err(Error::InUse("thumb"))
        ));
    }

    #[test]
    fn forgetting_thumbnails_names_the_files_to_delete() {
        let db = Db::open_in_memory().unwrap();
        let (a, b) = (location(&db, "a"), location(&db, "b"));
        for (loc, path) in [
            (a, "dir/x.jpg"),
            (a, "dir/sub/y.jpg"),
            (a, "dir2/z.jpg"),
            (b, "dir/x.jpg"),
        ] {
            let mut t = thumb(loc, path, "v", 256, 10);
            t.file_name = format!("{loc}-{}", t.file_name);
            db.put_thumb(&t, 1).unwrap();
        }
        let mut gone = db.forget_thumbs(a, "dir").unwrap();
        gone.sort();
        assert_eq!(gone.len(), 2);
        assert!(gone.iter().all(|n| n.contains("dir_")));
        assert_eq!(db.forget_thumbs_of_location(a).unwrap().len(), 1);
        assert_eq!(db.clear_thumbs().unwrap().len(), 1);
        assert_eq!(db.thumb_cache_bytes().unwrap(), 0);
    }

    #[test]
    fn change_cursors_are_saved_per_location() {
        let db = Db::open_in_memory().unwrap();
        let loc = location(&db, "a");
        assert_eq!(db.change_cursor(loc).unwrap(), None);
        db.set_change_cursor(loc, "page-1", 10).unwrap();
        db.set_change_cursor(loc, "page-2", 20).unwrap();
        assert_eq!(
            db.change_cursor(loc).unwrap(),
            Some(ChangeCursor {
                cursor: "page-2".into(),
                updated_at: 20
            })
        );
        db.clear_change_cursor(loc).unwrap();
        assert!(db.clear_change_cursor(loc).unwrap_err().is_not_found());
        assert!(matches!(
            db.set_change_cursor(LocationId(404), "x", 1),
            Err(Error::InUse("change_cursor"))
        ));
    }
}
