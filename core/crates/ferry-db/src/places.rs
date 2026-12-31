//! What is kept of a file or folder by its path, and has to go where the
//! item goes: favourites, recents, and where a document was left with its
//! bookmarks (SPEC §17.6). One rule in one place, for every way an item is
//! renamed, moved or deleted in Ferry.

use rusqlite::{Connection as Sqlite, params};

use crate::Db;
use crate::error::Result;
use crate::reading::{self, may_keep};
use crate::settings;
use crate::types::{LocationId, subtree_range};

const TABLES: [&str; 4] = ["favourite", "recent", "reading_place", "reading_bookmark"];

impl Db {
    /// Whether anything is kept of a file, or of a folder and what is
    /// below it. A read, so that a move of ten thousand files does not
    /// become as many writes.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn has_places(&self, location: LocationId, path: &str) -> Result<bool> {
        self.read(|c| {
            for table in TABLES {
                if any(c, table, location, path)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    /// Follows a rename or move made in Ferry, of a file or of a folder
    /// with everything below it, also into another location. What was kept
    /// of an item that it replaced is gone with that item. Into a vault
    /// nothing follows: its names are not written down (SPEC §10.5).
    ///
    /// Returns whether the favourites changed.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn places_follow(&self, from: (LocationId, &str), to: (LocationId, &str)) -> Result<bool> {
        if from == to || !self.has_places(from.0, from.1)? {
            return Ok(false);
        }
        self.write(|tx| {
            let favourites = any(tx, "favourite", from.0, from.1)?;
            if !may_keep(tx, to.0)? {
                forget(tx, from.0, from.1)?;
                return Ok(favourites);
            }
            // A favourite is shown by its item's name.
            tx.execute(
                "UPDATE favourite SET name = ?4 WHERE location_id = ?1 AND path = ?2 AND name = ?3",
                params![from.0, from.1, last(from.1), last(to.1)],
            )?;
            rekey(tx, "favourite", from, to)?;
            if settings::recents_excluded(tx)?.contains(&to.0) {
                clear(tx, "recent", from.0, from.1)?;
            } else {
                rekey(tx, "recent", from, to)?;
            }
            reading::follow(tx, from, to)?;
            reading::unlist_left_out(tx)?;
            Ok(favourites)
        })
    }

    /// Forgets an item that was deleted, and everything below it. Returns
    /// whether the favourites changed.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_places(&self, location: LocationId, path: &str) -> Result<bool> {
        if !self.has_places(location, path)? {
            return Ok(false);
        }
        self.write(|tx| {
            let favourites = any(tx, "favourite", location, path)?;
            forget(tx, location, path)?;
            Ok(favourites)
        })
    }
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn any(c: &Sqlite, table: &str, location: LocationId, path: &str) -> Result<bool> {
    let (lo, hi) = subtree_range(path);
    Ok(c.prepare_cached(&format!(
        "SELECT EXISTS (SELECT 1 FROM {table} WHERE location_id = ?1 \
         AND (path = ?2 OR (path >= ?3 AND path < ?4)))"
    ))?
    .query_row(params![location, path, lo, hi], |r| r.get(0))?)
}

fn forget(c: &Sqlite, location: LocationId, path: &str) -> Result<()> {
    for table in TABLES {
        clear(c, table, location, path)?;
    }
    Ok(())
}

fn clear(c: &Sqlite, table: &str, location: LocationId, path: &str) -> Result<()> {
    let (lo, hi) = subtree_range(path);
    c.execute(
        &format!(
            "DELETE FROM {table} WHERE location_id = ?1 \
             AND (path = ?2 OR (path >= ?3 AND path < ?4))"
        ),
        params![location, path, lo, hi],
    )?;
    Ok(())
}

/// Puts the rows of an item, and of everything below it, under its new
/// path: the item itself and `from/…`, never a name that only begins alike.
pub(crate) fn rekey(
    c: &Sqlite,
    table: &str,
    from: (LocationId, &str),
    to: (LocationId, &str),
) -> Result<()> {
    let (lo, hi) = subtree_range(from.1);
    c.execute(
        &format!(
            "UPDATE OR REPLACE {table} \
             SET location_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
             WHERE location_id = ?3 AND (path = ?4 OR (path >= ?5 AND path < ?6))"
        ),
        params![to.0, to.1, from.0, from.1, lo, hi],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::locations::{LocationSpec, VaultSpec};
    use crate::{EntryKind, keys};

    fn location(db: &Db, name: &str) -> LocationId {
        db.create_location(&LocationSpec::device(name, format!("/{name}")), 1)
            .unwrap()
            .id
    }

    fn pins(db: &Db) -> Vec<(i64, String, String)> {
        db.favourites()
            .unwrap()
            .into_iter()
            .map(|f| (f.location_id.0, f.path, f.name))
            .collect()
    }

    fn recents(db: &Db) -> Vec<String> {
        db.recents(None, 50)
            .unwrap()
            .into_iter()
            .map(|r| r.path)
            .collect()
    }

    fn keep(db: &Db, at: LocationId, path: &str, now: i64) {
        db.add_favourite(at, path, EntryKind::Folder, last(path), now)
            .unwrap();
        db.record_recent(at, path, EntryKind::Folder, now).unwrap();
        db.set_reading_bookmark(at, path, 3, true, now).unwrap();
    }

    #[test]
    fn a_folder_takes_what_is_below_it_and_not_a_name_that_begins_alike() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        for (i, path) in ["Notes", "Notes/x.pdf", "Notes 2", "Notes.pdf"]
            .into_iter()
            .enumerate()
        {
            keep(&db, a, path, i as i64 + 1);
        }
        assert!(db.places_follow((a, "Notes"), (a, "old/Papers")).unwrap());
        let paths: Vec<_> = pins(&db).into_iter().map(|(_, p, n)| (p, n)).collect();
        let pair = |p: &str, n: &str| (p.to_owned(), n.to_owned());
        assert_eq!(
            paths,
            [
                pair("old/Papers", "Papers"),
                pair("old/Papers/x.pdf", "x.pdf"),
                pair("Notes 2", "Notes 2"),
                pair("Notes.pdf", "Notes.pdf"),
            ]
        );
        assert_eq!(
            recents(&db),
            ["Notes.pdf", "Notes 2", "old/Papers/x.pdf", "old/Papers"]
        );
        assert_eq!(db.reading_bookmarks(a, "old/Papers/x.pdf").unwrap(), [3]);
        assert_eq!(db.reading_bookmarks(a, "Notes 2").unwrap(), [3]);

        assert!(db.forget_places(a, "old").unwrap());
        assert_eq!(recents(&db), ["Notes.pdf", "Notes 2"]);
        assert_eq!(pins(&db).len(), 2);
        assert!(!db.forget_places(a, "old").unwrap(), "nothing left to say");
    }

    #[test]
    fn into_another_location_but_never_into_a_vault_or_a_list_it_is_left_out_of() {
        let db = Db::open_in_memory().unwrap();
        let (a, b) = (location(&db, "a"), location(&db, "b"));
        keep(&db, a, "x", 1);
        db.set_setting(&keys::RECENTS_EXCLUDED_LOCATIONS, &vec![b], 1)
            .unwrap();
        assert!(db.places_follow((a, "x"), (b, "in/y")).unwrap());
        assert_eq!(pins(&db), [(b.0, "in/y".to_owned(), "y".to_owned())]);
        assert!(recents(&db).is_empty());

        let storage = location(&db, "enc");
        let vault = db
            .create_vault(&VaultSpec::new(storage, "Secrets"), 1)
            .unwrap();
        let inside = db
            .create_location(&LocationSpec::vault("Secrets", vault.id), 1)
            .unwrap()
            .id;
        assert!(db.places_follow((b, "in/y"), (inside, "y")).unwrap());
        assert!(pins(&db).is_empty());
        assert!(!db.has_reading(b, "in/y").unwrap() && !db.has_reading(inside, "y").unwrap());
    }
}
