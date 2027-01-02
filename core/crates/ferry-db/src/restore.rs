//! Bringing a configuration back from a backup (SPEC §13): everything that
//! was chosen from it, in one transaction.
//!
//! Secrets are named for the rows they belong to, and are stored before the
//! rows exist, so that no connection is ever there without the password it
//! names. That needs the rows' numbers beforehand: [`Db::reserve_ids`].

use std::collections::BTreeMap;

use rusqlite::{Connection as Sqlite, OptionalExtension, params};

use crate::accounts::{AccountSpec, AccountState, ConnectionSpec};
use crate::db::Db;
use crate::error::{Error, Result};
use crate::locations::{LocationSpec, VaultSpec};
use crate::shares::ShareSpec;
use crate::syncs::SyncSpec;
use crate::types::{AccountId, ConnectionId, EntryKind, LocationId, ShareId, UnixMillis, VaultId};

/// How many numbers to set aside.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdsWanted {
    /// For accounts.
    pub accounts: u32,
    /// For connections.
    pub connections: u32,
    /// For locations.
    pub locations: u32,
    /// For vaults.
    pub vaults: u32,
    /// For web shares.
    pub shares: u32,
}

/// The first of the numbers that were set aside, for each. The others
/// follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstIds {
    /// For accounts.
    pub accounts: AccountId,
    /// For connections.
    pub connections: ConnectionId,
    /// For locations.
    pub locations: LocationId,
    /// For vaults.
    pub vaults: VaultId,
    /// For web shares.
    pub shares: ShareId,
}

/// An account from a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredAccount {
    /// Its reserved number.
    pub id: AccountId,
    /// What it is.
    pub spec: AccountSpec,
    /// Whether its sign-in came with it.
    pub state: AccountState,
    /// Its address for commits.
    pub commit_email: Option<String>,
}

/// A location from a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredLocation {
    /// Its reserved number.
    pub id: LocationId,
    /// What it is. For a device folder the root is
    /// [`unpicked_root`](crate::unpicked_root), and a folder in that.
    pub spec: LocationSpec,
    /// For a folder that is only a side of a sync: the location it is in,
    /// and its path there.
    pub inside: Option<(LocationId, String)>,
    /// For a device folder: where it was. It waits until it is picked.
    pub waits_for: Option<String>,
    /// For a device folder: what it is recognized by.
    pub origin: Option<String>,
}

/// Something left out of a sync from a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredExclusion {
    /// The one target it is left out of. `None`: every one.
    pub target: Option<LocationId>,
    /// Its path in the hub.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
}

/// A sync from a backup. It is made switched off, whatever its spec says,
/// and has no snapshot: its first run is a first run and deletes nothing
/// (SPEC §7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredSync {
    /// What it is.
    pub spec: SyncSpec,
    /// Its targets, in order, and whether runs include them.
    pub targets: Vec<(LocationId, bool)>,
    /// What is left out of it.
    pub exclusions: Vec<RestoredExclusion>,
}

/// A favourite from a backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredFavourite {
    /// The location it is in.
    pub location_id: LocationId,
    /// Its path there.
    pub path: String,
    /// File or folder.
    pub kind: EntryKind,
    /// The name shown.
    pub name: String,
}

/// What was chosen from a backup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoredSetup {
    /// Accounts.
    pub accounts: Vec<RestoredAccount>,
    /// Connections, with their reserved numbers.
    pub connections: Vec<(ConnectionId, ConnectionSpec)>,
    /// Locations.
    pub locations: Vec<RestoredLocation>,
    /// Vaults, with their reserved numbers.
    pub vaults: Vec<(VaultId, VaultSpec)>,
    /// Syncs.
    pub syncs: Vec<RestoredSync>,
    /// Favourites.
    pub favourites: Vec<RestoredFavourite>,
    /// Web shares, with their reserved numbers. They are made switched
    /// off, whatever their specs say.
    pub shares: Vec<(ShareId, ShareSpec)>,
    /// Settings.
    pub settings: BTreeMap<String, serde_json::Value>,
    /// Values of the `meta` table to change with the rest.
    pub meta: BTreeMap<String, String>,
}

/// Sets `count` numbers of a table aside and returns the first.
fn reserve(tx: &Sqlite, table: &str, count: u32) -> Result<i64> {
    let last: Option<i64> = tx
        .query_row(
            "SELECT seq FROM sqlite_sequence WHERE name = ?1",
            [table],
            |row| row.get(0),
        )
        .optional()?;
    if last.is_none() {
        tx.execute(
            "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, 0)",
            [table],
        )?;
    }
    tx.execute(
        "UPDATE sqlite_sequence SET seq = seq + ?2 WHERE name = ?1",
        params![table, count],
    )?;
    Ok(last.unwrap_or(0) + 1)
}

impl Db {
    /// Sets numbers aside that no other row will ever get, whether they
    /// are used or not.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn reserve_ids(&self, wanted: IdsWanted) -> Result<FirstIds> {
        self.write(|tx| {
            Ok(FirstIds {
                accounts: AccountId(reserve(tx, "account", wanted.accounts)?),
                connections: ConnectionId(reserve(tx, "connection", wanted.connections)?),
                locations: LocationId(reserve(tx, "location", wanted.locations)?),
                vaults: VaultId(reserve(tx, "vault", wanted.vaults)?),
                shares: ShareId(reserve(tx, "share", wanted.shares)?),
            })
        })
    }

    /// Adds everything chosen from a backup, or nothing. What is here
    /// already is not touched: only settings that are named get another
    /// value.
    ///
    /// # Errors
    ///
    /// [`Error::Duplicate`] and [`Error::InUse`] as for each kind of row.
    /// Nothing was added then.
    pub fn restore_setup(&self, setup: &RestoredSetup, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            // A vault names the location it is in, and the location of its
            // inside names the vault: whichever is first names a row that
            // is not there yet. Looked at when everything is.
            tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
            for account in &setup.accounts {
                crate::accounts::insert_account(tx, Some(account.id), &account.spec, now)?;
                tx.execute(
                    "UPDATE account SET state = ?2, commit_email = ?3 WHERE id = ?1",
                    params![account.id, account.state, account.commit_email],
                )?;
            }
            for (id, spec) in &setup.connections {
                crate::accounts::insert_connection(tx, Some(*id), spec, now)?;
            }
            for location in &setup.locations {
                let inside = location
                    .inside
                    .as_ref()
                    .map(|(parent, path)| (*parent, path.as_str()));
                crate::locations::insert_location(
                    tx,
                    Some(location.id),
                    &location.spec,
                    inside,
                    now,
                )?;
                tx.execute(
                    "UPDATE location SET waits_for = ?2, origin = ?3 WHERE id = ?1",
                    params![location.id, location.waits_for, location.origin],
                )?;
            }
            for (id, spec) in &setup.vaults {
                crate::locations::insert_vault(tx, Some(*id), spec, now)?;
            }
            for sync in &setup.syncs {
                add_sync(tx, sync, now)?;
            }
            for favourite in &setup.favourites {
                crate::browse::put_favourite(
                    tx,
                    favourite.location_id,
                    &favourite.path,
                    favourite.kind,
                    &favourite.name,
                    now,
                )?;
            }
            for (id, spec) in &setup.shares {
                let spec = ShareSpec {
                    enabled: false,
                    ..spec.clone()
                };
                crate::shares::insert_share(tx, Some(*id), &spec, now)?;
            }
            for (key, value) in &setup.settings {
                crate::settings::put(tx, key, value, now)?;
            }
            for (key, value) in &setup.meta {
                crate::settings::put_meta(tx, key, value)?;
            }
            Ok(())
        })
    }
}

fn add_sync(tx: &Sqlite, sync: &RestoredSync, now: UnixMillis) -> Result<()> {
    if sync.targets.is_empty() {
        return Err(Error::Invalid("a sync needs at least one target"));
    }
    let spec = SyncSpec {
        enabled: false,
        ..sync.spec.clone()
    };
    let id = crate::syncs::insert_sync(tx, &spec, now)?;
    let mut pairs = BTreeMap::new();
    for (target, enabled) in &sync.targets {
        let pair = crate::syncs::insert_pair(tx, id, spec.hub_location_id, *target, now)?;
        tx.execute(
            "UPDATE sync_pair SET enabled = ?2 WHERE id = ?1",
            params![pair, enabled],
        )?;
        pairs.insert(target.0, pair);
    }
    for exclusion in &sync.exclusions {
        let pair = match exclusion.target {
            None => None,
            Some(target) => Some(*pairs.get(&target.0).ok_or(Error::Invalid(
                "an exclusion names a target the sync does not have",
            ))?),
        };
        tx.execute(
            "INSERT OR IGNORE INTO exclusion (sync_id, pair_id, path, kind, kept_copies, created_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![id, pair, exclusion.path, exclusion.kind, now],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::ConnectionKind;
    use crate::syncs::SyncMode;

    fn one_of_each(db: &Db) -> RestoredSetup {
        let first = db
            .reserve_ids(IdsWanted {
                accounts: 1,
                connections: 1,
                locations: 3,
                vaults: 1,
                shares: 1,
            })
            .unwrap();
        let place = |n: i64| LocationId(first.locations.0 + n);
        let location = |id, spec| RestoredLocation {
            id,
            spec,
            inside: None,
            waits_for: None,
            origin: None,
        };
        RestoredSetup {
            connections: vec![(
                first.connections,
                ConnectionSpec::new(ConnectionKind::Smb, "NAS"),
            )],
            locations: vec![
                RestoredLocation {
                    waits_for: Some("Photos".to_owned()),
                    origin: Some("abc-1".to_owned()),
                    ..location(place(0), LocationSpec::device("Phone", ""))
                },
                // Names a vault that is added after it.
                location(place(1), LocationSpec::vault("Papers", first.vaults)),
                location(
                    place(2),
                    LocationSpec::remote("Files", first.connections, "files"),
                ),
            ],
            vaults: vec![(first.vaults, VaultSpec::new(place(2), "Papers"))],
            syncs: vec![RestoredSync {
                spec: SyncSpec::new("Photos", place(0), SyncMode::TwoWay),
                targets: vec![(place(2), true), (place(1), false)],
                exclusions: vec![RestoredExclusion {
                    target: Some(place(1)),
                    path: "raw".to_owned(),
                    kind: EntryKind::Folder,
                }],
            }],
            favourites: vec![RestoredFavourite {
                location_id: place(2),
                path: "a".to_owned(),
                kind: EntryKind::Folder,
                name: "a".to_owned(),
            }],
            shares: vec![(first.shares, ShareSpec::new(place(2), "web", "web"))],
            settings: BTreeMap::from([("sync.trash_days".to_owned(), 3.into())]),
            meta: BTreeMap::from([("note".to_owned(), "x".to_owned())]),
            ..RestoredSetup::default()
        }
    }

    #[test]
    fn a_setup_comes_in_whole_with_everything_switched_off() {
        let db = Db::open_in_memory().unwrap();
        db.create_location(&LocationSpec::device("Old", "/old"), 1)
            .unwrap();
        let setup = one_of_each(&db);
        db.restore_setup(&setup, 5).unwrap();
        assert!(db.integrity_check().unwrap().is_ok());
        let sync = db.syncs().unwrap().remove(0);
        assert!(!sync.enabled && !sync.needs_preview);
        let pairs = db.pairs(sync.id).unwrap();
        assert!(pairs.iter().all(crate::SyncPair::is_first_run));
        assert_eq!(
            pairs.iter().map(|pair| pair.enabled).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(
            db.exclusions(sync.id).unwrap()[0].pair_id,
            Some(pairs[1].id)
        );
        assert!(!db.shares().unwrap()[0].enabled);
        let waiting = db.location(setup.locations[0].id).unwrap();
        assert_eq!(waiting.waits_for.as_deref(), Some("Photos"));
        assert_eq!(waiting.origin.as_deref(), Some("abc-1"));
        // The numbers are used up: the next row gets another.
        let next = db
            .create_location(&LocationSpec::device("Next", "/next"), 6)
            .unwrap();
        assert!(next.id.0 > setup.locations[2].id.0);

        // Picked: it waits for nothing any more, and is still known.
        let spec = LocationSpec::device("Phone", "/photos");
        let picked = db.redirect_location(waiting.id, &spec, &[], 7).unwrap();
        assert_eq!(picked.waits_for, None);
        assert_eq!(picked.root_path, "/photos");
        assert_eq!(picked.origin.as_deref(), Some("abc-1"));
    }

    #[test]
    fn what_cannot_come_in_whole_does_not_come_in() {
        let db = Db::open_in_memory().unwrap();
        let before = db.stats().unwrap().tables;
        let mut setup = one_of_each(&db);
        // The name of a share is taken by the other.
        setup.shares.push((
            ShareId(setup.shares[0].0.0 + 1),
            ShareSpec::new(setup.locations[2].id, "b", "WEB"),
        ));
        assert!(matches!(
            db.restore_setup(&setup, 5),
            Err(Error::Duplicate(_))
        ));
        setup.shares.pop();
        // A location on a connection that is nowhere: found at the end.
        setup.connections.clear();
        assert!(db.restore_setup(&setup, 5).is_err());
        assert_eq!(db.stats().unwrap().tables, before);
        assert!(db.changed_settings().unwrap().is_empty());
        // And the next write is not affected by what failed.
        db.create_location(&LocationSpec::device("Ok", "/ok"), 6)
            .unwrap();
    }
}
