//! The last listing of a location with a change feed: `scan_entry` and
//! `scan_state` (migration 4, SPEC §6.23).
//!
//! The database does not know what an entry is: it keeps the engine's JSON
//! for each path, with the stable ID beside it. The listing and the
//! cursor it is current to always change together, in one transaction, so
//! a crash can never leave a listing ahead of or behind its cursor.

use rusqlite::{OptionalExtension, params};

use crate::db::Db;
use crate::error::Result;
use crate::types::{LocationId, UnixMillis};

/// One entry of a kept listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    /// Its path below the location's root.
    pub path: String,
    /// Its stable ID, when the store has them.
    pub store_id: Option<String>,
    /// The entry, as the engine wrote it.
    pub entry: String,
}

/// What a kept listing is current to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanState {
    /// The feed's cursor.
    pub cursor: String,
    /// When the location was last listed in full.
    pub full_at: UnixMillis,
    /// How many times the feed has been applied since.
    pub feed_scans: u32,
}

impl Db {
    /// What a location's kept listing is current to. `None` when none is
    /// kept, and the location must be listed in full.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn scan_state(&self, location: LocationId) -> Result<Option<ScanState>> {
        self.read(|c| {
            Ok(c.prepare_cached(
                "SELECT cursor, full_at, feed_scans FROM scan_state WHERE location_id = ?1",
            )?
            .query_row([location], |r| {
                Ok(ScanState {
                    cursor: r.get(0)?,
                    full_at: r.get(1)?,
                    feed_scans: r.get(2)?,
                })
            })
            .optional()?)
        })
    }

    /// A location's kept listing, in path order.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn load_scan(&self, location: LocationId) -> Result<Vec<ScanRow>> {
        self.read(|c| {
            let mut statement = c.prepare_cached(
                "SELECT path, store_id, entry FROM scan_entry WHERE location_id = ?1 ORDER BY path",
            )?;
            let rows = statement.query_map([location], |r| {
                Ok(ScanRow {
                    path: r.get(0)?,
                    store_id: r.get(1)?,
                    entry: r.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Replaces a location's kept listing with a full one, current to
    /// `cursor`.
    ///
    /// # Errors
    ///
    /// If the location does not exist or the database cannot be written.
    pub fn replace_scan(
        &self,
        location: LocationId,
        rows: &[ScanRow],
        cursor: &str,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM scan_entry WHERE location_id = ?1", [location])?;
            {
                let mut insert = tx.prepare_cached(
                    "INSERT OR REPLACE INTO scan_entry (location_id, path, store_id, entry) VALUES (?1, ?2, ?3, ?4)",
                )?;
                for row in rows {
                    insert.execute(params![location, row.path, row.store_id, row.entry])?;
                }
            }
            tx.prepare_cached(
                "INSERT OR REPLACE INTO scan_state (location_id, cursor, full_at, feed_scans) VALUES (?1, ?2, ?3, 0)",
            )?
            .execute(params![location, cursor, now])
            .map_err(|e| crate::error::Error::from(e).on("scan_state"))?;
            Ok(())
        })
    }

    /// Applies what a feed reported to a kept listing and moves its
    /// cursor, together. Removals are applied first.
    ///
    /// # Errors
    ///
    /// If no listing is kept for the location, or the database cannot be
    /// written.
    pub fn apply_scan_changes(
        &self,
        location: LocationId,
        removed: &[String],
        put: &[ScanRow],
        cursor: &str,
    ) -> Result<()> {
        self.write(|tx| {
            {
                let mut delete = tx.prepare_cached(
                    "DELETE FROM scan_entry WHERE location_id = ?1 AND path = ?2",
                )?;
                for path in removed {
                    delete.execute(params![location, path])?;
                }
                let mut insert = tx.prepare_cached(
                    "INSERT OR REPLACE INTO scan_entry (location_id, path, store_id, entry) VALUES (?1, ?2, ?3, ?4)",
                )?;
                for row in put {
                    insert.execute(params![location, row.path, row.store_id, row.entry])?;
                }
            }
            let n = tx
                .prepare_cached(
                    "UPDATE scan_state SET cursor = ?2, feed_scans = feed_scans + 1 WHERE location_id = ?1",
                )?
                .execute(params![location, cursor])?;
            crate::accounts::changed_one(n, "scan_state", location)
        })
    }

    /// Forgets a location's kept listing, so that it is listed in full
    /// next time. Forgetting one that is not kept is not an error.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_scan(&self, location: LocationId) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM scan_entry WHERE location_id = ?1", [location])?;
            tx.execute("DELETE FROM scan_state WHERE location_id = ?1", [location])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    fn remote_location(db: &Db) -> LocationId {
        db.write(|tx| {
            tx.execute_batch(
                "INSERT INTO location (id, kind, name, root_path, created_at, updated_at) \
                 VALUES (1, 'device', 'Drive', '', 1, 1);",
            )?;
            Ok(())
        })
        .unwrap();
        LocationId(1)
    }

    fn row(path: &str, id: &str) -> ScanRow {
        ScanRow {
            path: path.to_owned(),
            store_id: Some(id.to_owned()),
            entry: format!("{{\"p\":\"{path}\"}}"),
        }
    }

    #[test]
    fn a_listing_and_its_cursor_change_together() {
        let db = db();
        let location = remote_location(&db);
        assert_eq!(db.scan_state(location).unwrap(), None);
        assert!(db.load_scan(location).unwrap().is_empty());
        // Nothing to apply changes to yet.
        assert!(db.apply_scan_changes(location, &[], &[], "c1").is_err());

        db.replace_scan(location, &[row("b", "2"), row("a", "1")], "c1", 100)
            .unwrap();
        let state = db.scan_state(location).unwrap().unwrap();
        assert_eq!(
            (state.cursor.as_str(), state.full_at, state.feed_scans),
            ("c1", 100, 0)
        );
        let paths: Vec<String> = db
            .load_scan(location)
            .unwrap()
            .into_iter()
            .map(|r| r.path)
            .collect();
        assert_eq!(paths, ["a", "b"]);

        db.apply_scan_changes(
            location,
            &["a".to_owned()],
            &[row("c", "3"), row("b", "9")],
            "c2",
        )
        .unwrap();
        let rows = db.load_scan(location).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].path.as_str(), rows[0].store_id.as_deref()),
            ("b", Some("9"))
        );
        assert_eq!(rows[1].path, "c");
        let state = db.scan_state(location).unwrap().unwrap();
        assert_eq!(
            (state.cursor.as_str(), state.full_at, state.feed_scans),
            ("c2", 100, 1)
        );

        // A full listing starts the count again.
        db.replace_scan(location, &[row("z", "7")], "c3", 200)
            .unwrap();
        let state = db.scan_state(location).unwrap().unwrap();
        assert_eq!(
            (state.cursor.as_str(), state.full_at, state.feed_scans),
            ("c3", 200, 0)
        );
        assert_eq!(db.load_scan(location).unwrap().len(), 1);

        db.clear_scan(location).unwrap();
        db.clear_scan(location).unwrap();
        assert_eq!(db.scan_state(location).unwrap(), None);
        assert!(db.load_scan(location).unwrap().is_empty());
    }

    #[test]
    fn a_kept_listing_goes_with_its_location() {
        let db = db();
        let location = remote_location(&db);
        db.replace_scan(location, &[row("a", "1")], "c1", 100)
            .unwrap();
        db.delete_location(location).unwrap();
        assert_eq!(db.scan_state(location).unwrap(), None);
        assert!(db.load_scan(location).unwrap().is_empty());
    }
}
