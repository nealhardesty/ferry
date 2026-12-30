//! Where a document was left, and its bookmarks: `reading_place`,
//! `reading_bookmark` (SPEC §22.10).
//!
//! A document is known by its location and path. Nothing is ever written
//! for the inside of a vault (SPEC §10.5): the calls here refuse it by
//! themselves, whatever the caller checked.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::Result;
use crate::settings::{self, keys};
use crate::types::{LocationId, UnixMillis, subtree_range, text_enum};

/// The places of this many documents are kept, the last read ones.
pub const READING_PLACES_KEPT: u32 = 1000;

text_enum!(
    /// How a document's pages stand on the screen (SPEC §22.10).
    ReadingLayout {
        /// One page under the other, scrolled.
        Continuous => "continuous",
        /// One page at a time, turned.
        Single => "single",
        /// Two side by side, turned: 1 and 2, then 3 and 4.
        Double => "double",
        /// Two side by side with the title page alone: 1, then 2 and 3.
        DoubleTitle => "double_title",
    }
);

/// How and where a document was being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingPlace {
    /// How its pages stand.
    pub layout: ReadingLayout,
    /// The page it was left at, counted from 0.
    pub page: u32,
    /// The pages run from right to left.
    pub right_to_left: bool,
    /// The empty margins are cut off on the screen.
    pub trim_margins: bool,
}

/// Whether a location is one names may be written down for: it exists and
/// is not the inside of a vault.
fn may_keep(c: &Sqlite, location: LocationId) -> Result<bool> {
    let kind: Option<String> = c
        .prepare_cached("SELECT kind FROM location WHERE id = ?1")?
        .query_row([location], |r| r.get(0))
        .optional()?;
    Ok(kind.is_some_and(|kind| kind != "vault"))
}

impl Db {
    /// Where a document was left, or `None` for one that was never read or
    /// is forgotten.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reading_place(&self, location: LocationId, path: &str) -> Result<Option<ReadingPlace>> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT layout, page, right_to_left, trim_margins FROM reading_place \
                 WHERE location_id = ?1 AND path = ?2",
            )?
            .query_row(params![location, path], |r| {
                Ok(ReadingPlace {
                    layout: r.get(0)?,
                    page: r.get(1)?,
                    right_to_left: r.get(2)?,
                    trim_margins: r.get(3)?,
                })
            })
            .optional()?)
        })
    }

    /// Remembers where a document is being read. The oldest beyond
    /// [`READING_PLACES_KEPT`] are forgotten in the same transaction.
    /// Returns whether it was kept: never for the inside of a vault.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_reading_place(
        &self,
        location: LocationId,
        path: &str,
        place: &ReadingPlace,
        now: UnixMillis,
    ) -> Result<bool> {
        self.write(|tx| {
            if !may_keep(tx, location)? {
                return Ok(false);
            }
            tx.prepare_cached(
                "INSERT INTO reading_place \
                 (location_id, path, layout, page, right_to_left, trim_margins, used_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                 ON CONFLICT (location_id, path) DO UPDATE SET layout = excluded.layout, \
                 page = excluded.page, right_to_left = excluded.right_to_left, \
                 trim_margins = excluded.trim_margins, used_at = excluded.used_at",
            )?
            .execute(params![
                location,
                path,
                place.layout,
                place.page,
                place.right_to_left,
                place.trim_margins,
                now
            ])?;
            tx.prepare_cached(
                "DELETE FROM reading_place WHERE id IN (SELECT id FROM reading_place \
                 ORDER BY used_at DESC, id DESC LIMIT -1 OFFSET ?1)",
            )?
            .execute([READING_PLACES_KEPT])?;
            Ok(true)
        })
    }

    /// The layout a document that was never read opens with: the last one
    /// chosen for any.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn default_reading_layout(&self) -> Result<ReadingLayout> {
        self.read(|c| {
            let text = settings::get(c, &keys::READING_LAYOUT)?;
            Ok(ReadingLayout::parse(&text).unwrap_or(ReadingLayout::Continuous))
        })
    }

    /// The bookmarked pages of a document, counted from 0, in page order.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reading_bookmarks(&self, location: LocationId, path: &str) -> Result<Vec<u32>> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT page FROM reading_bookmark WHERE location_id = ?1 AND path = ?2 ORDER BY page",
            )?
            .query_map(params![location, path], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Bookmarks a page, or takes its bookmark away. Returns whether that
    /// could be done: never for the inside of a vault.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn set_reading_bookmark(
        &self,
        location: LocationId,
        path: &str,
        page: u32,
        on: bool,
        now: UnixMillis,
    ) -> Result<bool> {
        self.write(|tx| {
            if !may_keep(tx, location)? {
                return Ok(false);
            }
            if on {
                tx.execute(
                    "INSERT OR IGNORE INTO reading_bookmark (location_id, path, page, created_at) \
                     VALUES (?1, ?2, ?3, ?4)",
                    params![location, path, page, now],
                )?;
            } else {
                tx.execute(
                    "DELETE FROM reading_bookmark WHERE location_id = ?1 AND path = ?2 AND page = ?3",
                    params![location, path, page],
                )?;
            }
            Ok(true)
        })
    }

    /// Whether anything is remembered of a path or of what is below it.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn has_reading(&self, location: LocationId, path: &str) -> Result<bool> {
        let (lo, hi) = subtree_range(path);
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT EXISTS (SELECT 1 FROM reading_place WHERE location_id = ?1 \
                   AND (path = ?2 OR (path >= ?3 AND path < ?4))) \
                 OR EXISTS (SELECT 1 FROM reading_bookmark WHERE location_id = ?1 \
                   AND (path = ?2 OR (path >= ?3 AND path < ?4)))",
            )?
            .query_row(params![location, path, lo, hi], |r| r.get(0))?)
        })
    }

    /// Follows a rename or move made in Ferry, of a document or of a folder
    /// with documents in it, also into another location. Into a vault
    /// nothing follows, and what was remembered is forgotten.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn move_reading(&self, from: (LocationId, &str), to: (LocationId, &str)) -> Result<()> {
        if from == to || !self.has_reading(from.0, from.1)? {
            return Ok(());
        }
        let (lo, hi) = subtree_range(from.1);
        self.write(|tx| {
            if !may_keep(tx, to.0)? {
                return forget(tx, from.0, from.1);
            }
            // What was remembered of a file the move replaced is not mixed
            // in: the bookmarks of two documents are not one list.
            tx.execute(
                "DELETE FROM reading_bookmark WHERE location_id = ?1 AND path IN \
                 (SELECT ?2 || substr(path, length(?4) + 1) FROM \
                  (SELECT location_id, path FROM reading_place \
                   UNION SELECT location_id, path FROM reading_bookmark) \
                  WHERE location_id = ?3 AND (path = ?4 OR (path >= ?5 AND path < ?6)))",
                params![to.0, to.1, from.0, from.1, lo, hi],
            )?;
            for table in ["reading_place", "reading_bookmark"] {
                tx.execute(
                    &format!(
                        "UPDATE OR REPLACE {table} \
                         SET location_id = ?1, path = ?2 || substr(path, length(?4) + 1) \
                         WHERE location_id = ?3 AND (path = ?4 OR (path >= ?5 AND path < ?6))"
                    ),
                    params![to.0, to.1, from.0, from.1, lo, hi],
                )?;
            }
            Ok(())
        })
    }

    /// Forgets a document that was deleted, or every one below a folder.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_reading(&self, location: LocationId, path: &str) -> Result<()> {
        self.write(|tx| forget(tx, location, path))
    }
}

fn forget(c: &Sqlite, location: LocationId, path: &str) -> Result<()> {
    let (lo, hi) = subtree_range(path);
    for table in ["reading_place", "reading_bookmark"] {
        c.execute(
            &format!(
                "DELETE FROM {table} WHERE location_id = ?1 \
                 AND (path = ?2 OR (path >= ?3 AND path < ?4))"
            ),
            params![location, path, lo, hi],
        )?;
    }
    Ok(())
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

    fn at(page: u32) -> ReadingPlace {
        ReadingPlace {
            layout: ReadingLayout::DoubleTitle,
            page,
            right_to_left: true,
            trim_margins: false,
        }
    }

    #[test]
    fn a_document_is_found_where_it_was_left_with_its_bookmarks() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        assert_eq!(db.reading_place(a, "book.pdf").unwrap(), None);
        assert!(db.set_reading_place(a, "book.pdf", &at(3), 1).unwrap());
        assert!(db.set_reading_place(a, "book.pdf", &at(11), 2).unwrap());
        assert_eq!(db.reading_place(a, "book.pdf").unwrap(), Some(at(11)));
        for page in [9, 2, 9] {
            assert!(
                db.set_reading_bookmark(a, "book.pdf", page, true, 3)
                    .unwrap()
            );
        }
        assert_eq!(db.reading_bookmarks(a, "book.pdf").unwrap(), [2, 9]);
        db.set_reading_bookmark(a, "book.pdf", 2, false, 4).unwrap();
        assert_eq!(db.reading_bookmarks(a, "book.pdf").unwrap(), [9]);
        assert!(db.reading_bookmarks(a, "other.pdf").unwrap().is_empty());
    }

    #[test]
    fn it_follows_a_move_of_the_document_or_of_its_folder_and_goes_with_a_deletion() {
        let db = Db::open_in_memory().unwrap();
        let (a, b) = (location(&db, "a"), location(&db, "b"));
        for (path, page) in [("docs/x.pdf", 1), ("docs/sub/y.pdf", 2), ("docs2/z.pdf", 3)] {
            db.set_reading_place(a, path, &at(page), 1).unwrap();
            db.set_reading_bookmark(a, path, page, true, 1).unwrap();
        }
        db.move_reading((a, "docs"), (a, "old/docs")).unwrap();
        assert_eq!(
            db.reading_place(a, "old/docs/sub/y.pdf").unwrap(),
            Some(at(2))
        );
        assert_eq!(db.reading_place(a, "docs/x.pdf").unwrap(), None);
        assert_eq!(db.reading_place(a, "docs2/z.pdf").unwrap(), Some(at(3)));

        // Into another location, onto a file that was read and marked: the
        // two lists of bookmarks are not mixed.
        db.set_reading_place(b, "x.pdf", &at(40), 2).unwrap();
        db.set_reading_bookmark(b, "x.pdf", 40, true, 2).unwrap();
        db.move_reading((a, "old/docs/x.pdf"), (b, "x.pdf"))
            .unwrap();
        assert_eq!(db.reading_place(b, "x.pdf").unwrap(), Some(at(1)));
        assert_eq!(db.reading_bookmarks(b, "x.pdf").unwrap(), [1]);
        assert!(!db.has_reading(a, "old/docs/x.pdf").unwrap());

        assert!(db.has_reading(a, "old").unwrap());
        db.forget_reading(a, "old").unwrap();
        assert!(!db.has_reading(a, "old").unwrap());
        assert!(db.has_reading(a, "docs2/z.pdf").unwrap());
        // And with the location.
        db.delete_location(b).unwrap();
        assert_eq!(db.reading_place(b, "x.pdf").unwrap(), None);
    }

    #[test]
    fn the_oldest_places_are_forgotten_and_bookmarks_are_not() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        db.set_reading_bookmark(a, "0.pdf", 5, true, 0).unwrap();
        for n in 0..=READING_PLACES_KEPT {
            db.set_reading_place(a, &format!("{n}.pdf"), &at(n), i64::from(n))
                .unwrap();
        }
        assert_eq!(db.reading_place(a, "0.pdf").unwrap(), None);
        assert_eq!(db.reading_place(a, "1.pdf").unwrap(), Some(at(1)));
        assert_eq!(db.reading_bookmarks(a, "0.pdf").unwrap(), [5]);
    }

    #[test]
    fn nothing_is_written_down_for_the_inside_of_a_vault() {
        let db = Db::open_in_memory().unwrap();
        let storage = location(&db, "enc");
        let vault = db
            .create_vault(&VaultSpec::new(storage, "Secrets"), 1)
            .unwrap();
        let inside = db
            .create_location(&LocationSpec::vault("Secrets", vault.id), 1)
            .unwrap()
            .id;
        assert!(!db.set_reading_place(inside, "will.pdf", &at(1), 1).unwrap());
        assert!(
            !db.set_reading_bookmark(inside, "will.pdf", 1, true, 1)
                .unwrap()
        );
        assert!(!db.has_reading(inside, "").unwrap());
        // Moved in, it is forgotten where it was.
        let a = location(&db, "a");
        db.set_reading_place(a, "will.pdf", &at(1), 1).unwrap();
        db.set_reading_bookmark(a, "will.pdf", 1, true, 1).unwrap();
        db.move_reading((a, "will.pdf"), (inside, "will.pdf"))
            .unwrap();
        assert!(!db.has_reading(a, "will.pdf").unwrap());
        assert!(!db.has_reading(inside, "will.pdf").unwrap());
    }
}
