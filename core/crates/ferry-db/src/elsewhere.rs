//! A side of a sync that comes to lead elsewhere (SPEC §6.19): its
//! connection gets another address, its location another folder.
//!
//! What a sync remembers was learned from the folders it had. Read against
//! another one, every file that is missing there would look deleted, and be
//! deleted on the other side. So the change and the forgetting are one
//! transaction: there is no moment in which the new place is known together
//! with the old place's memory. The copies, moves and deletions that had not
//! finished are ended in it too: their paths were chosen at the old place.

use rusqlite::{Connection as Sqlite, params};

use crate::accounts::{Account, AccountSpec, Connection, ConnectionSpec};
use crate::db::Db;
use crate::error::Result;
use crate::locations::{Location, LocationSpec};
use crate::syncs::{discard_snapshot, touch_sync};
use crate::types::{AccountId, ConnectionId, LocationId, PairId, SyncId, UnixMillis, VaultId};

/// What is reached through something: the locations on it, the folders in
/// those, the vaults kept in any of them, and what is in the vaults.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reached {
    /// The locations, hidden ones included.
    pub locations: Vec<LocationId>,
    /// The vaults whose encrypted files are in one of them.
    pub vaults: Vec<VaultId>,
    /// The syncs with a side in one of them.
    pub syncs: Vec<SyncId>,
}

/// Where looking begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Through {
    /// Everything on the connections that sign in with an account.
    Account(AccountId),
    /// Everything on a connection.
    Connection(ConnectionId),
    /// A location and what is in it.
    Location(LocationId),
}

fn reached(c: &Sqlite, through: Through) -> Result<Reached> {
    let (begin, id) = match through {
        Through::Account(id) => (
            "connection_id IN (SELECT id FROM connection WHERE account_id = ?1)",
            id.0,
        ),
        Through::Connection(id) => ("connection_id = ?1", id.0),
        Through::Location(id) => ("id = ?1", id.0),
    };
    let found = format!(
        "WITH RECURSIVE found (id) AS (SELECT id FROM location WHERE {begin} \
         UNION SELECT location.id FROM location JOIN found ON location.parent_location_id = found.id \
         UNION SELECT location.id FROM location JOIN vault ON location.vault_id = vault.id \
         JOIN found ON vault.location_id = found.id) "
    );
    let ids = |query: &str| -> Result<Vec<i64>> {
        Ok(c.prepare(&format!("{found}{query}"))?
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    };
    Ok(Reached {
        locations: ids("SELECT id FROM found ORDER BY id")?
            .into_iter()
            .map(LocationId)
            .collect(),
        vaults: ids("SELECT id FROM vault WHERE location_id IN found ORDER BY id")?
            .into_iter()
            .map(VaultId)
            .collect(),
        syncs: ids(
            "SELECT id FROM sync WHERE hub_location_id IN found OR id IN \
             (SELECT sync_id FROM sync_pair WHERE target_location_id IN found) ORDER BY id",
        )?
        .into_iter()
        .map(SyncId)
        .collect(),
    })
}

/// Discards what every pair with a side in `reached` remembers, and makes
/// the next run of a sync that had run show its plan. `by_id`: a side whose
/// folder is known by a stable ID (SPEC §6.19) keeps its memory, because the
/// next run compares the ID.
fn forget(c: &Sqlite, reached: &Reached, by_id: bool, now: UnixMillis) -> Result<()> {
    for location in &reached.locations {
        // With or without an ID: no job compares one before it deletes.
        crate::transfers::end_led_elsewhere(c, *location, now)?;
        // Read back as `Location::place_number`.
        c.execute(
            "INSERT INTO meta (key, value) VALUES ('place.' || ?1, '1') \
             ON CONFLICT (key) DO UPDATE SET value = CAST(value AS INTEGER) + 1",
            [location],
        )?;
        // A kept listing and the place in a change feed are of the old one.
        for table in ["scan_entry", "scan_state"] {
            c.execute(
                &format!("DELETE FROM {table} WHERE location_id = ?1"),
                [location],
            )?;
        }
    }
    for sync in &reached.syncs {
        let hub: LocationId = c
            .prepare_cached("SELECT hub_location_id FROM sync WHERE id = ?1")?
            .query_row([sync], |row| row.get(0))?;
        type Row = (PairId, LocationId, bool, Option<String>, Option<String>);
        let pairs: Vec<Row> = c
            .prepare_cached(
                "SELECT id, target_location_id, snapshot_since IS NOT NULL, hub_marker, target_marker \
                 FROM sync_pair WHERE sync_id = ?1",
            )?
            .query_map([sync], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        if reached.locations.contains(&hub) && !by_id {
            // An ID of the old place may be another item's at the new one.
            c.execute(
                "UPDATE exclusion SET store_id = NULL WHERE sync_id = ?1",
                [sync],
            )?;
        }
        for (pair, target, has_run, hub_id, target_id) in pairs {
            let moved = |side: LocationId, id: Option<String>| {
                reached.locations.contains(&side) && !(by_id && id.is_some())
            };
            if moved(hub, hub_id) || moved(target, target_id) {
                discard_snapshot(c, pair)?;
                // A file the system still carries was for the old place, and
                // a conflict was between files that were there. Ended here,
                // neither can be recorded or settled any more.
                c.execute(
                    "UPDATE system_transfer SET state = 'withdrawn', error_code = 'moved', finished_at = ?2 \
                     WHERE pair_id = ?1 AND state IN ('prepared', 'handed')",
                    params![pair, now],
                )?;
                c.execute(
                    "UPDATE conflict SET state = 'resolved', resolution = 'gone', updated_at = ?2, \
                     resolved_at = ?2 WHERE pair_id = ?1 AND state = 'open'",
                    params![pair, now],
                )?;
                touch_sync(c, *sync, has_run, now)?;
            }
        }
    }
    Ok(())
}

impl Db {
    /// What is reached through an account, a connection or a location.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn reached(&self, through: Through) -> Result<Reached> {
        self.read(|c| reached(c, through))
    }

    /// Replaces a connection's definition with one that may lead to another
    /// place, and forgets what was learned from the old one, in one
    /// transaction. [`Db::update_connection`] is for every other change.
    ///
    /// # Errors
    ///
    /// As [`Db::update_connection`].
    pub fn redirect_connection(
        &self,
        id: ConnectionId,
        spec: &ConnectionSpec,
        now: UnixMillis,
    ) -> Result<Connection> {
        self.write(|tx| {
            forget(tx, &reached(tx, Through::Connection(id))?, false, now)?;
            crate::accounts::put_connection(tx, id, spec, now)
        })
    }

    /// Replaces an account's definition with what may be another person's,
    /// and forgets what was learned through the old one, in one transaction.
    ///
    /// # Errors
    ///
    /// As [`Db::update_account`].
    pub fn redirect_account(
        &self,
        id: AccountId,
        spec: &AccountSpec,
        now: UnixMillis,
    ) -> Result<Account> {
        self.write(|tx| {
            forget(tx, &reached(tx, Through::Account(id))?, false, now)?;
            crate::accounts::put_account(tx, id, spec, now)
        })
    }

    /// Gives a folder of this device another path, and the folders inside it
    /// that are sides of syncs theirs, in one transaction with the
    /// forgetting. A side whose folder has a stable ID keeps its memory: the
    /// next run compares the ID, and a folder that was only moved has the
    /// one it had.
    ///
    /// # Errors
    ///
    /// As [`Db::update_location`].
    pub fn redirect_location(
        &self,
        id: LocationId,
        spec: &LocationSpec,
        folders: &[(LocationId, String)],
        now: UnixMillis,
    ) -> Result<Location> {
        self.write(|tx| {
            forget(tx, &reached(tx, Through::Location(id))?, true, now)?;
            for (folder, root) in folders {
                tx.execute(
                    "UPDATE location SET root_path = ?2, waits_for = NULL, updated_at = ?3 WHERE id = ?1",
                    params![folder, root, now],
                )?;
            }
            // A folder from a backup that waited for this (SPEC §13).
            tx.execute("UPDATE location SET waits_for = NULL WHERE id = ?1", [id])?;
            crate::locations::put_location(tx, id, spec, now)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SnapshotChange;
    use crate::accounts::{ConnectionKind, ConnectionSpec};
    use crate::locations::VaultSpec;
    use crate::syncs::tests::entry;
    use crate::{SyncMode, SyncSpec};

    struct Rig {
        db: Db,
        connection: ConnectionId,
        device: LocationId,
        /// On the connection, a folder in it, a vault's inside there, and a
        /// folder in the vault.
        on_it: [LocationId; 4],
        vault: VaultId,
    }

    fn rig() -> Rig {
        let db = Db::open_in_memory().unwrap();
        let connection = db
            .create_connection(&ConnectionSpec::new(ConnectionKind::WebDav, "Server"), 1)
            .unwrap()
            .id;
        let place = |spec: LocationSpec| db.create_location(&spec, 1).unwrap().id;
        let device = place(LocationSpec::device("Here", "/here"));
        let top = place(LocationSpec::remote("There", connection, ""));
        let below = db
            .create_sub_location(
                top,
                "Notes",
                &LocationSpec::remote("Notes", connection, "Notes"),
                1,
            )
            .unwrap()
            .id;
        let vault = db
            .create_vault(&VaultSpec::new(top, "Vault"), 1)
            .unwrap()
            .id;
        let inside = place(LocationSpec::vault("Vault", vault));
        let deep = db
            .create_sub_location(inside, "Deep", &LocationSpec::vault("Deep", vault), 1)
            .unwrap()
            .id;
        Rig {
            db,
            connection,
            device,
            on_it: [top, below, inside, deep],
            vault,
        }
    }

    fn ran(db: &Db, hub: LocationId, targets: &[LocationId], hub_id: Option<&str>) -> SyncId {
        let (sync, pairs) = db
            .create_sync(&SyncSpec::new("Sync", hub, SyncMode::TwoWay), targets, 1)
            .unwrap();
        for pair in pairs {
            db.apply_snapshot_changes(pair.id, &[SnapshotChange::Put(entry("a", 1))])
                .unwrap();
            db.establish_snapshot(pair.id, hub_id, None, 2).unwrap();
        }
        sync.id
    }

    fn remembers(db: &Db, sync: SyncId) -> Vec<bool> {
        db.pairs(sync)
            .unwrap()
            .iter()
            .map(|pair| {
                let rows = db.snapshot_count(pair.id).unwrap() > 0;
                assert_eq!(rows, pair.snapshot_since.is_some());
                rows
            })
            .collect()
    }

    #[test]
    fn everything_on_a_connection_is_reached_vaults_and_folders_in_it_included() {
        let rig = rig();
        let found = rig.db.reached(Through::Connection(rig.connection)).unwrap();
        assert_eq!(found.locations, rig.on_it);
        assert_eq!(found.vaults, [rig.vault]);
        let found = rig.db.reached(Through::Location(rig.device)).unwrap();
        assert_eq!(found.locations, [rig.device]);
        assert!(found.vaults.is_empty());
    }

    #[test]
    fn a_connection_led_elsewhere_is_changed_and_forgotten_together() {
        let rig = rig();
        let db = &rig.db;
        let beside = db
            .create_location(&LocationSpec::device("Beside", "/beside"), 1)
            .unwrap()
            .id;
        let syncs: Vec<SyncId> = rig
            .on_it
            .iter()
            .map(|side| ran(db, rig.device, &[*side, beside], None))
            .collect();
        let as_first = ran(db, rig.on_it[0], &[beside], None);
        let (new, _) = db
            .create_sync(
                &SyncSpec::new("New", beside, SyncMode::TwoWay),
                &[rig.on_it[0]],
                1,
            )
            .unwrap();

        let mut spec = ConnectionSpec::new(ConnectionKind::WebDav, "Server");
        spec.settings = serde_json::json!({"url": "https://other.example"});
        // Nothing of it happens when the change cannot be made.
        assert!(
            db.redirect_connection(ConnectionId(99), &spec, 5)
                .unwrap_err()
                .is_not_found()
        );
        assert_eq!(remembers(db, as_first), [true]);

        db.redirect_connection(rig.connection, &spec, 5).unwrap();
        for sync in syncs {
            assert_eq!(remembers(db, sync), [false, true]);
            assert!(db.sync(sync).unwrap().needs_preview);
        }
        assert_eq!(remembers(db, as_first), [false]);
        assert!(db.sync(as_first).unwrap().needs_preview);
        // One that never ran asks only what a new sync asks.
        assert!(!db.sync(new.id).unwrap().needs_preview);
    }

    #[test]
    fn a_folder_given_another_path_is_forgotten_only_without_an_id() {
        let rig = rig();
        let db = &rig.db;
        let with = ran(db, rig.device, &[rig.on_it[0]], Some("folder-1"));
        let without = ran(db, rig.device, &[rig.on_it[1]], None);
        let spec = LocationSpec::device("Here", "/elsewhere");
        let moved = db.redirect_location(rig.device, &spec, &[], 5).unwrap();
        assert_eq!(moved.root_path, "/elsewhere");
        assert_eq!(remembers(db, with), [true]);
        assert!(!db.sync(with).unwrap().needs_preview);
        assert_eq!(remembers(db, without), [false]);
        assert!(db.sync(without).unwrap().needs_preview);
    }
}
