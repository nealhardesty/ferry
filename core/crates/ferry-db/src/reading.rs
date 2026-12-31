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
    /// Its words are shown instead of its pages.
    pub as_text: bool,
    /// How many pages it has. 0 when that is not known, which leaves what
    /// was known before.
    pub pages: u32,
    /// The last page that is on screen with it, counted from 0: the second
    /// of two, or the lowest of several in a scroll. Less than `page` where
    /// the app does not say.
    pub last_seen: u32,
}

/// A document that was begun and not finished (Continue Reading).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadingUnderWay {
    /// Where it is.
    pub location_id: LocationId,
    /// Its path there.
    pub path: String,
    /// The page it was left at, counted from 0.
    pub page: u32,
    /// How many it has.
    pub pages: u32,
    /// When it was last read.
    pub read_at: UnixMillis,
}

/// How long a page takes someone in one document. Not a record of their
/// reading: only the last pages count, and the older ones fade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadingPace {
    /// The time spent.
    pub ms: u64,
    /// On this many pages.
    pub pages: u32,
}

impl ReadingPace {
    /// Less than this on a page is leafing, more is being away.
    const COUNTED_MS: std::ops::RangeInclusive<u64> = 3_000..=600_000;
    /// Before this many pages there is nothing to go by.
    const ENOUGH: u32 = 5;
    const FADES_AT: u32 = 40;

    /// With the time that `pages` more took.
    #[must_use]
    pub fn with(self, ms: u64, pages: u32) -> Self {
        if pages == 0 || !Self::COUNTED_MS.contains(&(ms / u64::from(pages))) {
            return self;
        }
        let all = Self {
            ms: self.ms.saturating_add(ms),
            pages: self.pages.saturating_add(pages),
        };
        if all.pages >= Self::FADES_AT {
            Self {
                ms: all.ms / 2,
                pages: all.pages / 2,
            }
        } else {
            all
        }
    }

    /// The time for one page, once there is enough to go by.
    #[must_use]
    pub fn page_ms(self) -> Option<u64> {
        (self.pages >= Self::ENOUGH).then(|| self.ms / u64::from(self.pages))
    }
}

/// Whether a location is one names may be written down for: it exists and
/// is not the inside of a vault.
pub(crate) fn may_keep(c: &Sqlite, location: LocationId) -> Result<bool> {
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
                "SELECT layout, page, right_to_left, trim_margins, as_text, pages, last_seen \
                 FROM reading_place \
                 WHERE location_id = ?1 AND path = ?2",
            )?
            .query_row(params![location, path], |r| {
                Ok(ReadingPlace {
                    layout: r.get(0)?,
                    page: r.get(1)?,
                    right_to_left: r.get(2)?,
                    trim_margins: r.get(3)?,
                    as_text: r.get(4)?,
                    pages: r.get(5)?,
                    last_seen: r.get(6)?,
                })
            })
            .optional()?)
        })
    }

    /// Remembers where a document is being read. The oldest beyond
    /// [`READING_PLACES_KEPT`] are forgotten in the same transaction.
    /// Returns whether it was kept: never for the inside of a vault. What
    /// Recents leaves out is not put into Continue Reading, also not for a
    /// time when Recents is on again.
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
            let listed = settings::get(tx, &keys::RECENTS_ENABLED)?
                && !settings::recents_excluded(tx)?.contains(&location);
            tx.prepare_cached(
                "INSERT INTO reading_place \
                 (location_id, path, layout, page, right_to_left, trim_margins, as_text, pages, \
                 last_seen, listed, used_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
                 ON CONFLICT (location_id, path) DO UPDATE SET layout = excluded.layout, \
                 page = excluded.page, right_to_left = excluded.right_to_left, \
                 trim_margins = excluded.trim_margins, as_text = excluded.as_text, \
                 pages = CASE excluded.pages WHEN 0 THEN pages ELSE excluded.pages END, \
                 last_seen = excluded.last_seen, listed = excluded.listed, used_at = excluded.used_at",
            )?
            .execute(params![
                location,
                path,
                place.layout,
                place.page,
                place.right_to_left,
                place.trim_margins,
                place.as_text,
                place.pages,
                place.last_seen,
                listed,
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

    /// The documents that were begun and not finished, the last read first
    /// (SPEC §22.10, Continue Reading). It keeps the rules of Recents: none
    /// when either is switched off, and none of a location left out there.
    /// Finished is one whose last page was on screen when it was left.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reading_under_way(&self, limit: u32) -> Result<Vec<ReadingUnderWay>> {
        self.read(|c| {
            if !settings::get(c, &keys::READING_CONTINUE)?
                || !settings::get(c, &keys::RECENTS_ENABLED)?
            {
                return Ok(Vec::new());
            }
            let left_out = settings::recents_excluded(c)?;
            let mut query = c.prepare_cached(
                "SELECT location_id, path, page, pages, used_at FROM reading_place \
                 WHERE listed = 1 AND page > 0 \
                 AND max(page, last_seen) < pages - 1 \
                 ORDER BY used_at DESC, id DESC",
            )?;
            let rows = query.query_map([], |r| {
                Ok(ReadingUnderWay {
                    location_id: r.get(0)?,
                    path: r.get(1)?,
                    page: r.get(2)?,
                    pages: r.get(3)?,
                    read_at: r.get(4)?,
                })
            })?;
            let mut found = Vec::new();
            for row in rows {
                let row = row?;
                if found.len() >= limit as usize {
                    break;
                }
                if !left_out.contains(&row.location_id) {
                    found.push(row);
                }
            }
            Ok(found)
        })
    }

    /// Takes a document out of Continue Reading, or all of them, until they
    /// are read again. Their places are kept.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn unlist_reading(&self, one: Option<(LocationId, &str)>) -> Result<()> {
        self.write(|tx| {
            match one {
                Some((location, path)) => tx.execute(
                    "UPDATE reading_place SET listed = 0 WHERE location_id = ?1 AND path = ?2",
                    params![location, path],
                )?,
                None => tx.execute("UPDATE reading_place SET listed = 0 WHERE listed = 1", [])?,
            };
            Ok(())
        })
    }

    /// Every document whose place is kept: what an app keeps of any other
    /// (a picture, words read in a scan) is to go.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reading_documents(&self) -> Result<Vec<(LocationId, String)>> {
        self.read(|c| {
            Ok(
                c.prepare_cached("SELECT location_id, path FROM reading_place")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?,
            )
        })
    }

    /// Forgets where a document was left: it is no longer at its path. Its
    /// bookmarks stay, for they go only with a deletion made in Ferry.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn forget_reading_place(&self, location: LocationId, path: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM reading_place WHERE location_id = ?1 AND path = ?2",
                params![location, path],
            )?;
            Ok(())
        })
    }

    /// How fast someone reads a document.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reading_pace(&self, location: LocationId, path: &str) -> Result<ReadingPace> {
        self.read(|c| pace(c, location, path))
    }

    /// Notes the time that some pages took. Only for a document whose place
    /// is kept, so never for the inside of a vault.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn add_reading_pace(
        &self,
        location: LocationId,
        path: &str,
        ms: u64,
        pages: u32,
    ) -> Result<ReadingPace> {
        self.write(|tx| {
            let before = pace(tx, location, path)?;
            let now = before.with(ms, pages);
            if now != before {
                tx.execute(
                    "UPDATE reading_place SET pace_ms = ?3, pace_pages = ?4 \
                     WHERE location_id = ?1 AND path = ?2",
                    params![
                        location,
                        path,
                        i64::try_from(now.ms).unwrap_or(i64::MAX),
                        now.pages
                    ],
                )?;
            }
            pace(tx, location, path)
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
}

fn pace(c: &Sqlite, location: LocationId, path: &str) -> Result<ReadingPace> {
    let found: Option<(i64, u32)> = c
        .prepare_cached(
            "SELECT pace_ms, pace_pages FROM reading_place WHERE location_id = ?1 AND path = ?2",
        )?
        .query_row(params![location, path], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(
        found.map_or_else(ReadingPace::default, |(ms, pages)| ReadingPace {
            ms: u64::try_from(ms).unwrap_or(0),
            pages,
        }),
    )
}

/// Takes out of Continue Reading what Recents leaves out: everything while
/// it is off, and the documents of an excluded location. For good, so that
/// nothing comes back when Recents is switched on again.
pub(crate) fn unlist_left_out(c: &Sqlite) -> Result<()> {
    if !settings::get(c, &keys::RECENTS_ENABLED)? {
        c.execute("UPDATE reading_place SET listed = 0 WHERE listed = 1", [])?;
        return Ok(());
    }
    for location in settings::recents_excluded(c)? {
        c.execute(
            "UPDATE reading_place SET listed = 0 WHERE location_id = ?1 AND listed = 1",
            [location],
        )?;
    }
    Ok(())
}

/// Puts what is remembered of an item under its new path, within a
/// transaction (`Db::places_follow`).
pub(crate) fn follow(tx: &Sqlite, from: (LocationId, &str), to: (LocationId, &str)) -> Result<()> {
    let (lo, hi) = subtree_range(from.1);
    // What was remembered of a file the move replaced is not mixed in: the
    // bookmarks of two documents are not one list.
    tx.execute(
        "DELETE FROM reading_bookmark WHERE location_id = ?1 AND path IN \
         (SELECT ?2 || substr(path, length(?4) + 1) FROM \
          (SELECT location_id, path FROM reading_place \
           UNION SELECT location_id, path FROM reading_bookmark) \
          WHERE location_id = ?3 AND (path = ?4 OR (path >= ?5 AND path < ?6)))",
        params![to.0, to.1, from.0, from.1, lo, hi],
    )?;
    for table in ["reading_place", "reading_bookmark"] {
        crate::places::rekey(tx, table, from, to)?;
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
            as_text: false,
            pages: 100,
            last_seen: page,
        }
    }

    fn names(db: &Db) -> Vec<String> {
        let found = db.reading_under_way(10).unwrap();
        found.into_iter().map(|one| one.path).collect()
    }

    #[test]
    fn what_was_begun_and_not_finished_is_offered_until_it_is_taken_out() {
        let db = Db::open_in_memory().unwrap();
        let (a, b) = (location(&db, "a"), location(&db, "b"));
        for (n, (place, path, page)) in [
            (a, "opened.pdf", 0),
            (a, "begun.pdf", 12),
            (a, "read.pdf", 99),
            (b, "other.pdf", 98),
        ]
        .into_iter()
        .enumerate()
        {
            db.set_reading_place(place, path, &at(page), n as i64)
                .unwrap();
        }
        // Its length was not known when it was left.
        let old = ReadingPlace { pages: 0, ..at(5) };
        db.set_reading_place(a, "old.pdf", &old, 9).unwrap();
        assert_eq!(names(&db), ["other.pdf", "begun.pdf"]);
        assert_eq!(db.reading_under_way(1).unwrap().len(), 1);
        // A place said without the length leaves it as it was.
        db.set_reading_place(a, "begun.pdf", &ReadingPlace { pages: 0, ..at(13) }, 10)
            .unwrap();
        let first = db.reading_under_way(10).unwrap().remove(0);
        assert_eq!((first.page, first.pages, first.read_at), (13, 100, 10));

        db.unlist_reading(Some((b, "other.pdf"))).unwrap();
        assert_eq!(names(&db), ["begun.pdf"]);
        assert_eq!(db.reading_place(b, "other.pdf").unwrap(), Some(at(98)));
        db.set_reading_place(b, "other.pdf", &at(98), 11).unwrap();
        assert_eq!(names(&db), ["other.pdf", "begun.pdf"]);

        db.set_setting(&keys::RECENTS_EXCLUDED_LOCATIONS, &vec![b], 1)
            .unwrap();
        assert_eq!(names(&db), ["begun.pdf"]);
        // Its own switch only hides it.
        db.set_setting(&keys::READING_CONTINUE, &false, 1).unwrap();
        assert!(names(&db).is_empty());
        db.set_setting(&keys::READING_CONTINUE, &true, 1).unwrap();
        assert_eq!(names(&db), ["begun.pdf"]);
        db.clear_recents().unwrap();
        assert!(names(&db).is_empty());
        assert!(db.reading_place(a, "begun.pdf").unwrap().is_some());
    }

    #[test]
    fn it_is_finished_when_its_last_page_was_on_screen_whatever_the_layout() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        // Two pages chosen, and one shown at a time: the last is to come.
        db.set_reading_place(a, "one.pdf", &at(98), 1).unwrap();
        // Two side by side, and the end of a scroll with three in sight.
        for (path, page) in [("two.pdf", 98), ("slides.pdf", 97)] {
            let place = ReadingPlace {
                last_seen: 99,
                ..at(page)
            };
            db.set_reading_place(a, path, &place, 2).unwrap();
            assert_eq!(db.reading_place(a, path).unwrap(), Some(place));
        }
        // An app that does not say it: the page itself counts.
        let silent = ReadingPlace {
            last_seen: 0,
            ..at(99)
        };
        db.set_reading_place(a, "silent.pdf", &silent, 3).unwrap();
        assert_eq!(names(&db), ["one.pdf"]);
        // Gone back in, it is being read again.
        db.set_reading_place(a, "two.pdf", &at(40), 4).unwrap();
        assert_eq!(names(&db), ["two.pdf", "one.pdf"]);
    }

    #[test]
    fn what_recents_leaves_out_does_not_come_back_with_recents() {
        let db = Db::open_in_memory().unwrap();
        let (a, b) = (location(&db, "a"), location(&db, "b"));
        db.set_reading_place(a, "before.pdf", &at(5), 1).unwrap();
        db.set_setting(&keys::RECENTS_ENABLED, &false, 1).unwrap();
        db.set_reading_place(a, "meanwhile.pdf", &at(5), 2).unwrap();
        db.set_setting(&keys::RECENTS_ENABLED, &true, 1).unwrap();
        assert!(names(&db).is_empty());
        assert!(db.reading_place(a, "meanwhile.pdf").unwrap().is_some());

        // The same for one location, also by the key alone, and for a
        // document that is moved there.
        db.set_reading_place(b, "b.pdf", &at(5), 3).unwrap();
        db.set_reading_place(a, "a.pdf", &at(5), 4).unwrap();
        db.set_reading_place(a, "moved.pdf", &at(5), 5).unwrap();
        let key = "recents.excluded_locations";
        db.set_setting_json(key, &serde_json::json!([b.0]), 1)
            .unwrap();
        db.set_reading_place(b, "c.pdf", &at(5), 6).unwrap();
        db.places_follow((a, "moved.pdf"), (b, "moved.pdf"))
            .unwrap();
        db.set_setting_json(key, &serde_json::json!([]), 1).unwrap();
        assert_eq!(names(&db), ["a.pdf"]);
        // Read again, it is there again.
        db.set_reading_place(b, "b.pdf", &at(6), 7).unwrap();
        assert_eq!(names(&db), ["b.pdf", "a.pdf"]);
    }

    #[test]
    fn a_place_whose_document_is_gone_is_forgotten_without_its_bookmarks() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        for path in ["x.pdf", "y.pdf"] {
            db.set_reading_place(a, path, &at(5), 1).unwrap();
        }
        db.set_reading_bookmark(a, "x.pdf", 5, true, 1).unwrap();
        db.forget_reading_place(a, "x.pdf").unwrap();
        assert_eq!(db.reading_documents().unwrap(), [(a, "y.pdf".to_owned())]);
        assert_eq!(names(&db), ["y.pdf"]);
        assert_eq!(db.reading_bookmarks(a, "x.pdf").unwrap(), [5]);
    }

    #[test]
    fn a_pace_needs_a_few_pages_and_the_older_ones_fade() {
        let db = Db::open_in_memory().unwrap();
        let a = location(&db, "a");
        // Nothing is kept of a document that has no place.
        assert_eq!(
            db.add_reading_pace(a, "x.pdf", 60_000, 1).unwrap(),
            ReadingPace::default()
        );
        db.set_reading_place(a, "x.pdf", &at(1), 1).unwrap();
        for _ in 0..4 {
            assert_eq!(
                db.add_reading_pace(a, "x.pdf", 60_000, 1)
                    .unwrap()
                    .page_ms(),
                None
            );
        }
        // Leafed through, and left lying: neither is reading.
        db.add_reading_pace(a, "x.pdf", 2_000, 1).unwrap();
        db.add_reading_pace(a, "x.pdf", 4_000_000, 1).unwrap();
        db.add_reading_pace(a, "x.pdf", 60_000, 0).unwrap();
        // Two side by side.
        db.add_reading_pace(a, "x.pdf", 120_000, 2).unwrap();
        assert_eq!(
            db.reading_pace(a, "x.pdf").unwrap(),
            ReadingPace {
                ms: 360_000,
                pages: 6
            }
        );
        assert_eq!(db.reading_pace(a, "x.pdf").unwrap().page_ms(), Some(60_000));
        for _ in 0..200 {
            db.add_reading_pace(a, "x.pdf", 30_000, 1).unwrap();
        }
        let now = db.reading_pace(a, "x.pdf").unwrap();
        assert!(now.pages < 40 && now.page_ms().unwrap() < 31_000, "{now:?}");
        // Turning a page keeps it, and it goes with the file.
        db.set_reading_place(a, "x.pdf", &at(2), 2).unwrap();
        db.places_follow((a, "x.pdf"), (a, "y.pdf")).unwrap();
        assert_eq!(db.reading_pace(a, "y.pdf").unwrap(), now);
        assert_eq!(db.reading_pace(a, "x.pdf").unwrap(), ReadingPace::default());
    }

    #[test]
    fn a_file_of_before_keeps_its_places_and_dark_pages_become_black_paper() {
        let dir = crate::testutil::TempDir::new("paper");
        for (was, is) in [("true", "black"), ("false", "white")] {
            let path = dir.path().join(format!("{was}.db"));
            let step = crate::migrate::MIGRATIONS
                .iter()
                .position(|m| m.version == 11)
                .unwrap();
            {
                let db = Db::open_migrating(
                    &path,
                    crate::OpenOptions::default(),
                    &crate::migrate::MIGRATIONS[..step],
                )
                .unwrap();
                db.write(|tx| {
                    tx.execute(
                        "INSERT INTO setting (key, value, updated_at) VALUES ('reading.dark_pages', ?1, 1)",
                        [was],
                    )?;
                    tx.execute_batch(
                        "INSERT INTO location (id, name, kind, root_path, created_at, updated_at) \
                         VALUES (70, 'Books', 'device', '/books', 1, 1); \
                         INSERT INTO reading_place \
                         (location_id, path, layout, page, right_to_left, used_at) \
                         VALUES (70, 'x.pdf', 'double_title', 6, 1, 1);",
                    )?;
                    Ok(())
                })
                .unwrap();
            }
            let db = Db::open(&path).unwrap();
            assert_eq!(db.setting(&keys::READING_PAPER).unwrap(), is);
            let books = LocationId(70);
            let kept = db.reading_place(books, "x.pdf").unwrap();
            let unknown = ReadingPlace {
                pages: 0,
                last_seen: 0,
                ..at(6)
            };
            assert_eq!(kept, Some(unknown));
            assert_eq!(
                db.setting(&keys::READING_DARK_PAGES).unwrap(),
                was == "true"
            );
            // Its length is not known, so how far one is cannot be said.
            assert!(names(&db).is_empty());
            db.set_reading_place(books, "x.pdf", &at(6), 2).unwrap();
            assert_eq!(names(&db), ["x.pdf"]);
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
        db.places_follow((a, "docs"), (a, "old/docs")).unwrap();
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
        db.places_follow((a, "old/docs/x.pdf"), (b, "x.pdf"))
            .unwrap();
        assert_eq!(db.reading_place(b, "x.pdf").unwrap(), Some(at(1)));
        assert_eq!(db.reading_bookmarks(b, "x.pdf").unwrap(), [1]);
        assert!(!db.has_reading(a, "old/docs/x.pdf").unwrap());

        assert!(db.has_reading(a, "old").unwrap());
        db.forget_places(a, "old").unwrap();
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
        db.places_follow((a, "will.pdf"), (inside, "will.pdf"))
            .unwrap();
        assert!(!db.has_reading(a, "will.pdf").unwrap());
        assert!(!db.has_reading(inside, "will.pdf").unwrap());
    }
}
