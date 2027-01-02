//! Locations and vaults: `location`, `vault`.
//!
//! A location is anywhere files live: a connection plus a root path, a
//! device folder with no connection, or the inside of a vault
//! (ARCHITECTURE §6). A vault is an encrypted folder tree inside another
//! location (SPEC §10).

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{AsJson, Cols, ConnectionId, LocationId, UnixMillis, VaultId, text_enum};

text_enum!(
    /// What sort of place a location is.
    LocationKind {
        /// A folder on the device: the app's own storage or a picked folder.
        Device => "device",
        /// A folder in iCloud Drive (SPEC §8.2).
        ICloud => "icloud",
        /// A folder on a connection.
        Remote => "remote",
        /// The decrypted inside of a vault.
        Vault => "vault",
    }
);

text_enum!(
    /// How a location's root is recognised again (SPEC §6.19).
    MarkerKind {
        /// The value is the stable ID the store gives the top folder.
        StoreId => "store_id",
    }
);

/// A location's identity (SPEC §6.19): what Ferry last read of the
/// location's top folder so that it can tell the folder from another of
/// the same name. Nothing is written to the folder for it.
///
/// Each pair separately records the identities its snapshot was taken
/// against ([`crate::SyncPair`]), so two syncs sharing a folder each judge
/// their own snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationMarker {
    /// Where the value comes from.
    pub kind: MarkerKind,
    /// The random ID in the file, or the root's stable ID.
    pub value: String,
}

/// The part of a location that is chosen when it is added or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationSpec {
    /// What sort of place it is.
    pub kind: LocationKind,
    /// The name shown in the interface.
    pub name: String,
    /// The connection it is on. `None` for device, iCloud and vault
    /// locations.
    pub connection_id: Option<ConnectionId>,
    /// The root, in the store's own terms: a path on the device or the
    /// server, a key prefix, a Drive folder ID. Opaque here.
    pub root_path: String,
    /// The platform's handle to a picked folder: a security-scoped bookmark
    /// on iOS, a tree URI on Android. The app resolves it
    /// (ARCHITECTURE §7.1).
    pub bookmark: Option<Vec<u8>>,
    /// The vault this location is the inside of, for [`LocationKind::Vault`].
    pub vault_id: Option<VaultId>,
}

impl LocationSpec {
    /// A device folder.
    #[must_use]
    pub fn device(name: impl Into<String>, root_path: impl Into<String>) -> Self {
        Self {
            kind: LocationKind::Device,
            name: name.into(),
            connection_id: None,
            root_path: root_path.into(),
            bookmark: None,
            vault_id: None,
        }
    }

    /// A folder on a connection.
    #[must_use]
    pub fn remote(
        name: impl Into<String>,
        connection: ConnectionId,
        root_path: impl Into<String>,
    ) -> Self {
        Self {
            kind: LocationKind::Remote,
            name: name.into(),
            connection_id: Some(connection),
            root_path: root_path.into(),
            bookmark: None,
            vault_id: None,
        }
    }

    /// The inside of a vault.
    #[must_use]
    pub fn vault(name: impl Into<String>, vault: VaultId) -> Self {
        Self {
            kind: LocationKind::Vault,
            name: name.into(),
            connection_id: None,
            root_path: String::new(),
            bookmark: None,
            vault_id: Some(vault),
        }
    }
}

/// A root folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// The row.
    pub id: LocationId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: LocationSpec,
    /// What `probe()` found the location can do (ARCHITECTURE §6.3), in the
    /// storage layer's own form. `None` until it has been probed.
    pub abilities: Option<serde_json::Value>,
    /// When it was probed.
    pub probed_at: Option<UnixMillis>,
    /// Its identity marker, if its root carries one.
    pub marker: Option<LocationMarker>,
    /// When it was added.
    pub created_at: UnixMillis,
    /// When it last changed.
    pub updated_at: UnixMillis,
    /// Made by Ferry for a sync, not added by the user: a folder inside
    /// another location that is one side of a sync (SPEC §6.21). The apps
    /// leave it out of their lists of places.
    #[serde(default)]
    pub hidden: bool,
    /// The location this one is a folder of, when it is.
    #[serde(default)]
    pub parent_location_id: Option<LocationId>,
    /// Its path inside that location.
    #[serde(default)]
    pub parent_path: Option<String>,
    /// Set for a device folder that came from a backup and was not picked
    /// on this device yet (SPEC §13): where it was. Its root is then
    /// [`unpicked_root`].
    #[serde(default)]
    pub waits_for: Option<String>,
    /// What a device folder from a backup is recognized by when a backup
    /// is used again.
    #[serde(default)]
    pub origin: Option<String>,
    /// How often it came to lead elsewhere ([`Db::redirect_connection`]).
    /// What was read there under another number was read at another place,
    /// however much alike two files look.
    pub place_number: i64,
}

impl std::ops::Deref for Location {
    type Target = LocationSpec;
    fn deref(&self) -> &LocationSpec {
        &self.spec
    }
}

/// The root of a device folder that waits to be picked. Under `/dev/null`,
/// which is not a folder, nothing can exist or be made, so code that uses a
/// root without asking first finds nothing, and never the top of the disk or
/// the folder the program happens to run in. Each waiting folder has one of
/// its own: no two are taken for the same place.
#[must_use]
pub fn unpicked_root(id: LocationId) -> String {
    format!("/dev/null/not-picked/{id}")
}

const LOCATION_COLS: &str = "id, kind, name, connection_id, root_path, bookmark, vault_id, abilities, probed_at, \
     marker_kind, marker, created_at, updated_at, hidden, parent_location_id, parent_path, waits_for, origin, \
     ifnull((SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'place.' || location.id), 0)";

fn location_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Location> {
    let mut c = Cols::new(row);
    Ok(Location {
        id: c.get()?,
        spec: LocationSpec {
            kind: c.get()?,
            name: c.get()?,
            connection_id: c.get()?,
            root_path: c.get()?,
            bookmark: c.get()?,
            vault_id: c.get()?,
        },
        abilities: c.opt_json()?,
        probed_at: c.get()?,
        marker: {
            let kind: Option<MarkerKind> = c.get()?;
            let value: Option<String> = c.get()?;
            kind.zip(value)
                .map(|(kind, value)| LocationMarker { kind, value })
        },
        created_at: c.get()?,
        updated_at: c.get()?,
        hidden: c.get()?,
        parent_location_id: c.get()?,
        parent_path: c.get()?,
        waits_for: c.get()?,
        origin: c.get()?,
        place_number: c.get()?,
    })
}

pub(crate) fn get_location(c: &Sqlite, id: LocationId) -> Result<Location> {
    c.prepare_cached(&format!(
        "SELECT {LOCATION_COLS} FROM location WHERE id = ?1"
    ))?
    .query_row([id], location_row)
    .optional()?
    .ok_or_else(|| Error::not_found("location", id))
}

/// What still depends on a location. Shown before deleting it, and the
/// reason [`Db::delete_location`] refuses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationUse {
    /// Syncs whose hub it is.
    pub syncs_as_hub: u64,
    /// Sync targets on it.
    pub sync_targets: u64,
    /// Vaults whose encrypted files it holds.
    pub vaults: u64,
    /// Web shares of it. Deleted with it.
    pub shares: u64,
    /// Git working copies in it. Forgotten with it; the files stay.
    pub repos: u64,
    /// Favourites in it. Deleted with it.
    pub favourites: u64,
}

impl LocationUse {
    /// True when the location can be deleted: nothing that would be broken
    /// depends on it.
    #[must_use]
    pub fn deletable(&self) -> bool {
        self.syncs_as_hub == 0 && self.sync_targets == 0 && self.vaults == 0
    }
}

/// The part of a vault that is chosen when it is added or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultSpec {
    /// The location whose root is the vault's folder of encrypted files.
    pub location_id: LocationId,
    /// The name shown in the interface.
    pub name: String,
    /// Lock after this long without use. `None`: the global setting
    /// (SPEC §18, 10 minutes).
    pub lock_after_secs: Option<u32>,
    /// The password is kept in the Keychain or Keystore behind biometrics
    /// (SPEC §10.5). Off by default.
    pub keep_password: bool,
    /// The kept password is available to background runs without
    /// biometrics (SPEC §10.5). Off by default.
    pub unattended: bool,
    /// The name of the Keychain or Keystore item, while the password is
    /// kept.
    pub secret_ref: Option<String>,
}

impl VaultSpec {
    /// A vault with the defaults of SPEC §10.5: nothing kept.
    #[must_use]
    pub fn new(location: LocationId, name: impl Into<String>) -> Self {
        Self {
            location_id: location,
            name: name.into(),
            lock_after_secs: None,
            keep_password: false,
            unattended: false,
            secret_ref: None,
        }
    }
}

/// A vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vault {
    /// The row.
    pub id: VaultId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: VaultSpec,
    /// When it was added.
    pub created_at: UnixMillis,
    /// When it last changed.
    pub updated_at: UnixMillis,
}

impl std::ops::Deref for Vault {
    type Target = VaultSpec;
    fn deref(&self) -> &VaultSpec {
        &self.spec
    }
}

const VAULT_COLS: &str = "id, location_id, name, lock_after_secs, keep_password, unattended, secret_ref, created_at, updated_at";

fn vault_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Vault> {
    let mut c = Cols::new(row);
    Ok(Vault {
        id: c.get()?,
        spec: VaultSpec {
            location_id: c.get()?,
            name: c.get()?,
            lock_after_secs: c.get()?,
            keep_password: c.get()?,
            unattended: c.get()?,
            secret_ref: c.get()?,
        },
        created_at: c.get()?,
        updated_at: c.get()?,
    })
}

fn get_vault(c: &Sqlite, id: VaultId) -> Result<Vault> {
    c.prepare_cached(&format!("SELECT {VAULT_COLS} FROM vault WHERE id = ?1"))?
        .query_row([id], vault_row)
        .optional()?
        .ok_or_else(|| Error::not_found("vault", id))
}

/// What [`Db::update_location`] writes, inside a transaction.
pub(crate) fn put_location(
    tx: &Sqlite,
    id: LocationId,
    spec: &LocationSpec,
    now: UnixMillis,
) -> Result<Location> {
    let n = tx
        .execute(
            "UPDATE location SET kind = ?2, name = ?3, connection_id = ?4, root_path = ?5, bookmark = ?6, \
             vault_id = ?7, updated_at = ?8 WHERE id = ?1",
            params![
                id,
                spec.kind,
                spec.name,
                spec.connection_id,
                spec.root_path,
                spec.bookmark,
                spec.vault_id,
                now
            ],
        )
        .map_err(|e| Error::from(e).on("location"))?;
    changed_one(n, "location", id)?;
    get_location(tx, id)
}

/// Adds a location, with the number it is to have or the next one. With
/// `inside`, a hidden folder of another location (SPEC §6.21).
pub(crate) fn insert_location(
    tx: &Sqlite,
    id: Option<LocationId>,
    spec: &LocationSpec,
    inside: Option<(LocationId, &str)>,
    now: UnixMillis,
) -> Result<LocationId> {
    tx.execute(
        "INSERT INTO location (id, kind, name, connection_id, root_path, bookmark, vault_id, created_at, \
         updated_at, hidden, parent_location_id, parent_path) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10, ?11)",
        params![
            id,
            spec.kind,
            spec.name,
            spec.connection_id,
            spec.root_path,
            spec.bookmark,
            spec.vault_id,
            now,
            inside.is_some(),
            inside.map(|(parent, _)| parent),
            inside.map(|(_, path)| path)
        ],
    )
    .map_err(|e| Error::from(e).on("location"))?;
    Ok(LocationId(tx.last_insert_rowid()))
}

/// Adds a vault, as [`insert_location`] does a location.
pub(crate) fn insert_vault(
    tx: &Sqlite,
    id: Option<VaultId>,
    spec: &VaultSpec,
    now: UnixMillis,
) -> Result<VaultId> {
    tx.execute(
        "INSERT INTO vault (id, location_id, name, lock_after_secs, keep_password, unattended, secret_ref, \
         created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        params![
            id,
            spec.location_id,
            spec.name,
            spec.lock_after_secs,
            spec.keep_password,
            spec.unattended,
            spec.secret_ref,
            now
        ],
    )
    .map_err(|e| Error::from(e).on("vault"))?;
    Ok(VaultId(tx.last_insert_rowid()))
}

/// Locations.
impl Db {
    /// Adds a location.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if it names a connection or vault that does not
    /// exist.
    pub fn create_location(&self, spec: &LocationSpec, now: UnixMillis) -> Result<Location> {
        self.write(|tx| {
            let id = insert_location(tx, None, spec, None, now)?;
            get_location(tx, id)
        })
    }

    /// Adds a folder inside a location as a location of its own, hidden
    /// from the lists of places: one side of a sync (SPEC §6.21). `spec`
    /// is the whole location, its root already the folder's; `path` is the
    /// folder's path inside `parent`, kept so that the two can be told to
    /// be the same place.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the parent, connection or vault does not exist.
    pub fn create_sub_location(
        &self,
        parent: LocationId,
        path: &str,
        spec: &LocationSpec,
        now: UnixMillis,
    ) -> Result<Location> {
        self.write(|tx| {
            let id = insert_location(tx, None, spec, Some((parent, path)), now)?;
            get_location(tx, id)
        })
    }

    /// The folders inside a location that are locations of their own, by
    /// path.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn sub_locations(&self, parent: LocationId) -> Result<Vec<Location>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {LOCATION_COLS} FROM location WHERE parent_location_id = ?1 ORDER BY parent_path, id"
                ))?
                .query_map([parent], location_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Shows or hides a location in the lists of places. Nothing else
    /// about it changes.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_location_hidden(&self, id: LocationId, hidden: bool, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE location SET hidden = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, hidden, now],
            )?;
            changed_one(n, "location", id)
        })
    }

    /// Moves the root of a location: the folder it names is somewhere
    /// else now (the app's container moved, a picked folder was moved).
    /// Its hidden folders are for the caller to move too.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_location_root(
        &self,
        id: LocationId,
        root_path: &str,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE location SET root_path = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, root_path, now],
            )?;
            changed_one(n, "location", id)
        })
    }

    /// One location.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn location(&self, id: LocationId) -> Result<Location> {
        self.read(|c| get_location(c, id))
    }

    /// Every location, by name.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn locations(&self) -> Result<Vec<Location>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {LOCATION_COLS} FROM location ORDER BY name COLLATE NOCASE, id"
                ))?
                .query_map([], location_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The locations on one connection, by name.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn locations_of_connection(&self, connection: ConnectionId) -> Result<Vec<Location>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {LOCATION_COLS} FROM location WHERE connection_id = ?1 ORDER BY name COLLATE NOCASE, id"
                ))?
                .query_map([connection], location_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces a location's definition. Its abilities and marker are kept.
    ///
    /// Changing where a location points does not by itself discard the
    /// snapshots taken of it: the identity marker catches that at the next
    /// run (SPEC §6.19). To move one side of a sync, change the sync
    /// ([`Db::update_sync`], [`Db::set_pair_target`]), which discards the
    /// snapshot at once (SPEC §6.18).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn update_location(
        &self,
        id: LocationId,
        spec: &LocationSpec,
        now: UnixMillis,
    ) -> Result<Location> {
        self.write(|tx| put_location(tx, id, spec, now))
    }

    /// Replaces the platform's handle to a picked folder. Bookmarks go
    /// stale and the app refreshes them.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_location_bookmark(
        &self,
        id: LocationId,
        bookmark: Option<&[u8]>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE location SET bookmark = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, bookmark, now],
            )?;
            changed_one(n, "location", id)
        })
    }

    /// Records what a probe found the location can do.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_location_abilities(
        &self,
        id: LocationId,
        abilities: &serde_json::Value,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE location SET abilities = ?2, probed_at = ?3 WHERE id = ?1",
                params![id, AsJson(abilities), now],
            )?;
            changed_one(n, "location", id)
        })
    }

    /// Records the identity marker at a location's root, or that it has
    /// none (SPEC §6.19).
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_location_marker(
        &self,
        id: LocationId,
        marker: Option<&LocationMarker>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE location SET marker_kind = ?2, marker = ?3, updated_at = ?4 WHERE id = ?1",
                params![
                    id,
                    marker.map(|m| m.kind),
                    marker.map(|m| m.value.as_str()),
                    now
                ],
            )?;
            changed_one(n, "location", id)
        })
    }

    /// What still depends on a location.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn location_use(&self, id: LocationId) -> Result<LocationUse> {
        self.read(|c| {
            let count = |sql: &str| -> Result<u64> { Ok(c.query_row(sql, [id], |r| r.get(0))?) };
            Ok(LocationUse {
                syncs_as_hub: count("SELECT count(*) FROM sync WHERE hub_location_id = ?1")?,
                sync_targets: count(
                    "SELECT count(*) FROM sync_pair WHERE target_location_id = ?1",
                )?,
                vaults: count("SELECT count(*) FROM vault WHERE location_id = ?1")?,
                shares: count("SELECT count(*) FROM share WHERE location_id = ?1")?,
                repos: count("SELECT count(*) FROM repo WHERE location_id = ?1")?,
                favourites: count("SELECT count(*) FROM favourite WHERE location_id = ?1")?,
            })
        })
    }

    /// Removes a location, and with it its favourites, recents, view
    /// settings, cached listings, thumbnail records, change cursor, shares,
    /// queued transfers and repository record. **No file anywhere is
    /// touched.**
    ///
    /// Thumbnail files are not this crate's to delete: call
    /// [`Db::forget_thumbs_of_location`] first and remove the files it
    /// names.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] while a sync or a vault still uses it
    /// ([`Db::location_use`] says which).
    pub fn delete_location(&self, id: LocationId) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute("DELETE FROM location WHERE id = ?1", [id])
                .map_err(|e| Error::from(e).on("location"))?;
            changed_one(n, "location", id)
        })
    }
}

/// Vaults.
impl Db {
    /// Adds a vault. Its decrypted inside is a separate location of kind
    /// [`LocationKind::Vault`], added afterwards with
    /// [`LocationSpec::vault`].
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if the location does not exist.
    pub fn create_vault(&self, spec: &VaultSpec, now: UnixMillis) -> Result<Vault> {
        self.write(|tx| {
            let id = insert_vault(tx, None, spec, now)?;
            get_vault(tx, id)
        })
    }

    /// One vault.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn vault(&self, id: VaultId) -> Result<Vault> {
        self.read(|c| get_vault(c, id))
    }

    /// Every vault, by name.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn vaults(&self) -> Result<Vec<Vault>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {VAULT_COLS} FROM vault ORDER BY name COLLATE NOCASE, id"
                ))?
                .query_map([], vault_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces a vault's definition.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn update_vault(&self, id: VaultId, spec: &VaultSpec, now: UnixMillis) -> Result<Vault> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE vault SET location_id = ?2, name = ?3, lock_after_secs = ?4, keep_password = ?5, \
                     unattended = ?6, secret_ref = ?7, updated_at = ?8 WHERE id = ?1",
                    params![
                        id,
                        spec.location_id,
                        spec.name,
                        spec.lock_after_secs,
                        spec.keep_password,
                        spec.unattended,
                        spec.secret_ref,
                        now
                    ],
                )
                .map_err(|e| Error::from(e).on("vault"))?;
            changed_one(n, "vault", id)?;
            get_vault(tx, id)
        })
    }

    /// Forgets a vault and the locations that are its inside. **The
    /// encrypted files are not touched.**
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] while a sync still uses a location inside it.
    pub fn delete_vault(&self, id: VaultId) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute("DELETE FROM vault WHERE id = ?1", [id])
                .map_err(|e| Error::from(e).on("vault"))?;
            changed_one(n, "vault", id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{ConnectionKind, ConnectionSpec};

    #[test]
    fn a_folder_inside_a_location_is_a_hidden_location_of_its_own() {
        let db = Db::open_in_memory().unwrap();
        let parent = db
            .create_location(&LocationSpec::device("On My iPhone", "/Documents"), 1)
            .unwrap();
        assert!(!parent.hidden);
        assert_eq!(
            (parent.parent_location_id, parent.parent_path.clone()),
            (None, None)
        );

        let notes = db
            .create_sub_location(
                parent.id,
                "Work/Notes",
                &LocationSpec::device("Notes", "/Documents/Work/Notes"),
                2,
            )
            .unwrap();
        assert!(notes.hidden);
        assert_eq!(notes.parent_location_id, Some(parent.id));
        assert_eq!(notes.parent_path.as_deref(), Some("Work/Notes"));
        assert_eq!(notes.root_path, "/Documents/Work/Notes");
        let album = db
            .create_sub_location(
                parent.id,
                "Album",
                &LocationSpec::device("Album", "/Documents/Album"),
                3,
            )
            .unwrap();
        let found: Vec<LocationId> = db
            .sub_locations(parent.id)
            .unwrap()
            .iter()
            .map(|l| l.id)
            .collect();
        assert_eq!(found, [album.id, notes.id], "by path");
        // Both are still locations like any other.
        assert_eq!(db.locations().unwrap().len(), 3);

        db.set_location_hidden(album.id, false, 4).unwrap();
        assert!(!db.location(album.id).unwrap().hidden);
        db.set_location_root(notes.id, "/Moved/Work/Notes", 5)
            .unwrap();
        assert_eq!(
            db.location(notes.id).unwrap().root_path,
            "/Moved/Work/Notes"
        );
        assert!(matches!(
            db.set_location_hidden(LocationId(99), true, 6),
            Err(Error::NotFound { .. })
        ));
        // A parent that is not there is refused.
        assert!(matches!(
            db.create_sub_location(LocationId(99), "x", &LocationSpec::device("x", "/x"), 7),
            Err(Error::InUse("location"))
        ));

        // While a sync uses a folder, its parent cannot be removed; after,
        // the folders go with the parent.
        let target = db
            .create_location(&LocationSpec::device("T", "/t"), 8)
            .unwrap();
        let (sync, _) = db
            .create_sync(
                &crate::SyncSpec::new("S", notes.id, crate::SyncMode::Mirror),
                &[target.id],
                9,
            )
            .unwrap();
        assert!(matches!(
            db.delete_location(parent.id),
            Err(Error::InUse("location"))
        ));
        assert_eq!(db.sub_locations(parent.id).unwrap().len(), 2);
        db.delete_sync(sync.id).unwrap();
        db.delete_location(parent.id).unwrap();
        assert!(db.location(notes.id).is_err() && db.location(album.id).is_err());
    }

    #[test]
    fn locations_round_trip() {
        let db = Db::open_in_memory().unwrap();
        let conn = db
            .create_connection(&ConnectionSpec::new(ConnectionKind::Smb, "NAS"), 1)
            .unwrap();
        let mut spec = LocationSpec::remote("Notes", conn.id, "files/notes");
        let loc = db.create_location(&spec, 2).unwrap();
        assert_eq!(loc.spec, spec);
        assert_eq!((loc.abilities.clone(), loc.marker.clone()), (None, None));

        let mut device = LocationSpec::device("On My iPhone", "/Documents");
        device.bookmark = Some(vec![0, 159, 255]);
        let dev = db.create_location(&device, 3).unwrap();
        assert_eq!(dev.bookmark.as_deref(), Some(&[0u8, 159, 255][..]));

        spec.root_path = "files/notes2".into();
        assert_eq!(
            db.update_location(loc.id, &spec, 4).unwrap().root_path,
            "files/notes2"
        );

        db.set_location_bookmark(dev.id, Some(b"fresh"), 5).unwrap();
        db.set_location_abilities(loc.id, &serde_json::json!({ "set_modified": true }), 6)
            .unwrap();
        let marker = LocationMarker {
            kind: MarkerKind::StoreId,
            value: "abc123".into(),
        };
        db.set_location_marker(loc.id, Some(&marker), 7).unwrap();

        let loc = db.location(loc.id).unwrap();
        assert_eq!(
            loc.abilities,
            Some(serde_json::json!({ "set_modified": true }))
        );
        assert_eq!(loc.probed_at, Some(6));
        assert_eq!(loc.marker, Some(marker));
        assert_eq!(
            db.location(dev.id).unwrap().bookmark.as_deref(),
            Some(&b"fresh"[..])
        );

        db.set_location_marker(loc.id, None, 8).unwrap();
        assert_eq!(db.location(loc.id).unwrap().marker, None);

        assert_eq!(db.locations().unwrap().len(), 2);
        assert_eq!(db.locations_of_connection(conn.id).unwrap().len(), 1);

        assert!(matches!(
            db.delete_connection(conn.id),
            Err(Error::InUse("connection"))
        ));
        db.delete_location(loc.id).unwrap();
        db.delete_connection(conn.id).unwrap();
        assert!(db.location(loc.id).unwrap_err().is_not_found());
        assert!(
            db.set_location_marker(loc.id, None, 1)
                .unwrap_err()
                .is_not_found()
        );
    }

    #[test]
    fn a_location_must_name_real_parents() {
        let db = Db::open_in_memory().unwrap();
        let spec = LocationSpec::remote("x", ConnectionId(42), "");
        assert!(matches!(
            db.create_location(&spec, 1),
            Err(Error::InUse("location"))
        ));
    }

    #[test]
    fn vaults_wrap_a_location_and_own_their_inside() {
        let db = Db::open_in_memory().unwrap();
        let outer = db
            .create_location(&LocationSpec::device("Files", "/files/vault"), 1)
            .unwrap();
        let mut spec = VaultSpec::new(outer.id, "Private");
        let vault = db.create_vault(&spec, 2).unwrap();
        assert_eq!(vault.spec, spec);
        assert!(!vault.keep_password && !vault.unattended);

        let inner = db
            .create_location(&LocationSpec::vault("Private", vault.id), 3)
            .unwrap();
        assert_eq!(inner.vault_id, Some(vault.id));

        spec.keep_password = true;
        spec.secret_ref = Some("ferry.vault.1".into());
        spec.lock_after_secs = Some(60);
        assert_eq!(db.update_vault(vault.id, &spec, 4).unwrap().spec, spec);
        assert_eq!(db.vaults().unwrap().len(), 1);

        let usage = db.location_use(outer.id).unwrap();
        assert_eq!(usage.vaults, 1);
        assert!(!usage.deletable());
        assert!(matches!(
            db.delete_location(outer.id),
            Err(Error::InUse("location"))
        ));

        db.delete_vault(vault.id).unwrap();
        assert!(
            db.location(inner.id).unwrap_err().is_not_found(),
            "the inside goes with the vault"
        );
        assert!(db.location_use(outer.id).unwrap().deletable());
        db.delete_location(outer.id).unwrap();
        assert!(db.vault(vault.id).unwrap_err().is_not_found());
    }
}
