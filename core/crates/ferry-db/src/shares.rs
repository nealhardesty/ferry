//! Web shares and the request log: `share`, `server_log`.
//!
//! A share is one folder or one file published by the built-in server
//! under a short name (SPEC §12). Shares are managed in the app and nowhere
//! else (D-17): nothing reachable from the network writes to these tables
//! except the request log. Used from phase 6; the tables exist from
//! schema 1.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::accounts::changed_one;
use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{Cols, LocationId, Page, PageRequest, ShareId, UnixMillis, text_enum};

/// The most rows the request log keeps (SPEC §12.3).
pub const SERVER_LOG_CAP: u32 = 1000;

text_enum!(
    /// How a share is shown (SPEC §12.1).
    ShareKind {
        /// A browsable index Ferry generates.
        Listing => "listing",
        /// The folder's own `index.html`, served as a website.
        Site => "site",
    }
);

text_enum!(
    /// Who may open a share (SPEC §12.4).
    ShareAccess {
        /// Anyone who can reach the phone.
        Open => "open",
        /// Anyone with the password.
        Password => "password",
        /// Anyone with the secret link.
        SecretLink => "secret_link",
    }
);

/// The part of a share that is chosen when it is made or edited. The
/// defaults of [`ShareSpec::new`] are those of SPEC §12.1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareSpec {
    /// The location shared from.
    pub location_id: LocationId,
    /// The folder or file in it.
    pub path: String,
    /// True when one file is shared, not a folder.
    pub is_file: bool,
    /// The name in the address, `/<name>/...`. Unique, letter case aside.
    pub name: String,
    /// How it is shown.
    pub kind: ShareKind,
    /// Who may open it.
    pub access: ShareAccess,
    /// The name of the Keychain or Keystore item holding the password or
    /// the link's token. Share passwords are the one secret the app can
    /// show again (ARCHITECTURE §9.1); they are still not stored here.
    pub secret_ref: Option<String>,
    /// Uploads allowed.
    pub allow_upload: bool,
    /// Also mountable over WebDAV.
    pub webdav: bool,
    /// Hidden files included.
    pub hidden_files: bool,
    /// Served at the root, for a site (SPEC §12.2). At most one share is.
    pub is_home: bool,
    /// Switched on.
    pub enabled: bool,
    /// When it stops being served. `None`: never.
    pub expires_at: Option<UnixMillis>,
}

impl ShareSpec {
    /// A folder share with the defaults: a listing, behind a password,
    /// read-only, browser only, hidden files left out.
    #[must_use]
    pub fn new(location: LocationId, path: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            location_id: location,
            path: path.into(),
            is_file: false,
            name: name.into(),
            kind: ShareKind::Listing,
            access: ShareAccess::Password,
            secret_ref: None,
            allow_upload: false,
            webdav: false,
            hidden_files: false,
            is_home: false,
            enabled: true,
            expires_at: None,
        }
    }
}

/// A web share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    /// The row.
    pub id: ShareId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: ShareSpec,
    /// When it was made.
    pub created_at: UnixMillis,
    /// When it last changed.
    pub updated_at: UnixMillis,
}

impl std::ops::Deref for Share {
    type Target = ShareSpec;
    fn deref(&self) -> &ShareSpec {
        &self.spec
    }
}

const COLS: &str = "id, location_id, path, is_file, name, kind, access, secret_ref, allow_upload, webdav, \
     hidden_files, is_home, enabled, expires_at, created_at, updated_at";

fn share_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Share> {
    let mut c = Cols::new(row);
    Ok(Share {
        id: c.get()?,
        spec: ShareSpec {
            location_id: c.get()?,
            path: c.get()?,
            is_file: c.get()?,
            name: c.get()?,
            kind: c.get()?,
            access: c.get()?,
            secret_ref: c.get()?,
            allow_upload: c.get()?,
            webdav: c.get()?,
            hidden_files: c.get()?,
            is_home: c.get()?,
            enabled: c.get()?,
            expires_at: c.get()?,
        },
        created_at: c.get()?,
        updated_at: c.get()?,
    })
}

fn get_share(c: &Sqlite, id: ShareId) -> Result<Share> {
    c.prepare_cached(&format!("SELECT {COLS} FROM share WHERE id = ?1"))?
        .query_row([id], share_row)
        .optional()?
        .ok_or_else(|| Error::not_found("share", id))
}

/// Only one share is served at the root.
fn keep_one_home(c: &Sqlite, home: ShareId) -> Result<()> {
    c.execute(
        "UPDATE share SET is_home = 0 WHERE is_home = 1 AND id != ?1",
        [home],
    )?;
    Ok(())
}

/// Adds a share, with the number it is to have or the next one.
pub(crate) fn insert_share(
    tx: &Sqlite,
    id: Option<ShareId>,
    spec: &ShareSpec,
    now: UnixMillis,
) -> Result<ShareId> {
    tx.execute(
        "INSERT INTO share (id, location_id, path, is_file, name, kind, access, secret_ref, allow_upload, webdav, \
         hidden_files, is_home, enabled, expires_at, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15)",
        params![
            id,
            spec.location_id,
            spec.path,
            spec.is_file,
            spec.name,
            spec.kind,
            spec.access,
            spec.secret_ref,
            spec.allow_upload,
            spec.webdav,
            spec.hidden_files,
            spec.is_home,
            spec.enabled,
            spec.expires_at,
            now
        ],
    )
    .map_err(|e| Error::from(e).on("share"))?;
    let id = ShareId(tx.last_insert_rowid());
    if spec.is_home {
        keep_one_home(tx, id)?;
    }
    Ok(id)
}

/// A request the server served.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewServerLogEntry {
    /// When.
    pub at: UnixMillis,
    /// Who asked: the remote address.
    pub remote_addr: String,
    /// The share it was for, if any.
    pub share_id: Option<ShareId>,
    /// The share's name, kept so that the line outlives the share.
    pub share_name: Option<String>,
    /// The method.
    pub method: String,
    /// The path asked for. **Never the query string**: a secret link's
    /// token is in the path of `/s/<token>/...`, so the server logs that
    /// path with the token replaced.
    pub path: String,
    /// The status returned.
    pub status: u16,
    /// The bytes sent.
    pub bytes: u64,
}

/// A line of the request log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerLogEntry {
    /// The row; also the list's paging key.
    pub id: i64,
    /// What was logged.
    #[serde(flatten)]
    pub entry: NewServerLogEntry,
}

/// Shares.
impl Db {
    /// Makes a share. Making one the home share takes that from any other.
    ///
    /// # Errors
    ///
    /// [`Error::Duplicate`] if the name is taken (letter case aside);
    /// [`Error::InUse`] if the location does not exist.
    pub fn create_share(&self, spec: &ShareSpec, now: UnixMillis) -> Result<Share> {
        self.write(|tx| {
            let id = insert_share(tx, None, spec, now)?;
            get_share(tx, id)
        })
    }

    /// One share.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn share(&self, id: ShareId) -> Result<Share> {
        self.read(|c| get_share(c, id))
    }

    /// The share with this name in the address, letter case aside.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn share_named(&self, name: &str) -> Result<Option<Share>> {
        self.read(|c| {
            Ok(
                c.prepare_cached(&format!("SELECT {COLS} FROM share WHERE name = ?1"))?
                    .query_row([name], share_row)
                    .optional()?,
            )
        })
    }

    /// Every share, by name: the Sharing screen, and the configuration
    /// export (SPEC §13).
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn shares(&self) -> Result<Vec<Share>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!("SELECT {COLS} FROM share ORDER BY name, id"))?
                .query_map([], share_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// The shares the server should serve at `now`: switched on and not
    /// expired. By name.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn active_shares(&self, now: UnixMillis) -> Result<Vec<Share>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {COLS} FROM share WHERE enabled = 1 AND (expires_at IS NULL OR expires_at > ?1) ORDER BY name, id"
                ))?
                .query_map([now], share_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces a share's definition. Making it the home share takes that
    /// from any other.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID;
    /// [`Error::Duplicate`] if the new name is taken.
    pub fn update_share(&self, id: ShareId, spec: &ShareSpec, now: UnixMillis) -> Result<Share> {
        self.write(|tx| {
            let n = tx
                .execute(
                    "UPDATE share SET location_id = ?2, path = ?3, is_file = ?4, name = ?5, kind = ?6, access = ?7, \
                     secret_ref = ?8, allow_upload = ?9, webdav = ?10, hidden_files = ?11, is_home = ?12, enabled = ?13, \
                     expires_at = ?14, updated_at = ?15 WHERE id = ?1",
                    params![
                        id,
                        spec.location_id,
                        spec.path,
                        spec.is_file,
                        spec.name,
                        spec.kind,
                        spec.access,
                        spec.secret_ref,
                        spec.allow_upload,
                        spec.webdav,
                        spec.hidden_files,
                        spec.is_home,
                        spec.enabled,
                        spec.expires_at,
                        now
                    ],
                )
                .map_err(|e| Error::from(e).on("share"))?;
            changed_one(n, "share", id)?;
            if spec.is_home {
                keep_one_home(tx, id)?;
            }
            get_share(tx, id)
        })
    }

    /// Switches one share on or off.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_share_enabled(&self, id: ShareId, enabled: bool, now: UnixMillis) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE share SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, enabled, now],
            )?;
            changed_one(n, "share", id)
        })
    }

    /// Removes a share. Its lines in the request log stay, with its name.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn delete_share(&self, id: ShareId) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute("DELETE FROM share WHERE id = ?1", [id])?;
            changed_one(n, "share", id)
        })
    }
}

/// The request log.
impl Db {
    /// Logs a request, and drops the oldest lines beyond
    /// [`SERVER_LOG_CAP`] in the same transaction, so the table never
    /// holds more (SPEC §12.3). A share ID that no longer exists is logged
    /// by name only.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn log_request(&self, entry: &NewServerLogEntry) -> Result<()> {
        self.write(|tx| {
            tx.prepare_cached(
                "INSERT INTO server_log (at, remote_addr, share_id, share_name, method, path, status, bytes) \
                 VALUES (?1, ?2, (SELECT id FROM share WHERE id = ?3), ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                entry.at,
                entry.remote_addr,
                entry.share_id,
                entry.share_name,
                entry.method,
                entry.path,
                entry.status,
                entry.bytes
            ])?;
            trim_server_log(tx, SERVER_LOG_CAP)?;
            Ok(())
        })
    }

    /// A page of the request log, newest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn server_log(&self, page: PageRequest) -> Result<Page<ServerLogEntry>> {
        let limit = page.clamped();
        self.read(|c| {
            let rows: Vec<ServerLogEntry> = c
                .prepare_cached(
                    "SELECT id, at, remote_addr, share_id, share_name, method, path, status, bytes FROM server_log \
                     WHERE (?1 IS NULL OR id < ?1) ORDER BY id DESC LIMIT ?2",
                )?
                .query_map(params![page.after, limit + 1], |row| {
                    let mut c = Cols::new(row);
                    Ok(ServerLogEntry {
                        id: c.get()?,
                        entry: NewServerLogEntry {
                            at: c.get()?,
                            remote_addr: c.get()?,
                            share_id: c.get()?,
                            share_name: c.get()?,
                            method: c.get()?,
                            path: c.get()?,
                            status: c.get()?,
                            bytes: c.get()?,
                        },
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Page::cut(rows, limit, |e| e.id))
        })
    }

    /// Empties the request log.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn clear_server_log(&self) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM server_log", [])?;
            Ok(())
        })
    }
}

/// Keeps the newest `cap` lines. One index probe when there is nothing to
/// drop.
pub(crate) fn trim_server_log(c: &Sqlite, cap: u32) -> Result<u64> {
    let n = c
        .prepare_cached("DELETE FROM server_log WHERE id <= (SELECT id FROM server_log ORDER BY id DESC LIMIT 1 OFFSET ?1)")?
        .execute([cap])?;
    Ok(n as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::LocationSpec;

    fn setup() -> (Db, LocationId) {
        let db = Db::open_in_memory().unwrap();
        let loc = db
            .create_location(&LocationSpec::device("a", "/a"), 1)
            .unwrap()
            .id;
        (db, loc)
    }

    fn request(at: UnixMillis, share: Option<&Share>) -> NewServerLogEntry {
        NewServerLogEntry {
            at,
            remote_addr: "192.0.2.7".into(),
            share_id: share.map(|s| s.id),
            share_name: share.map(|s| s.name.clone()),
            method: "GET".into(),
            path: "/photos/a.jpg".into(),
            status: 200,
            bytes: 4096,
        }
    }

    #[test]
    fn a_new_share_has_the_safe_defaults() {
        let (db, loc) = setup();
        let share = db
            .create_share(&ShareSpec::new(loc, "photos", "photos"), 5)
            .unwrap();
        assert_eq!(
            (share.kind, share.access),
            (ShareKind::Listing, ShareAccess::Password)
        );
        assert!(
            !share.allow_upload
                && !share.webdav
                && !share.hidden_files
                && !share.is_home
                && share.enabled
        );
        assert_eq!(db.share(share.id).unwrap(), share);
        assert_eq!(
            db.share_named("PHOTOS").unwrap().unwrap().id,
            share.id,
            "names ignore letter case"
        );
        assert_eq!(db.share_named("other").unwrap(), None);
        assert!(matches!(
            db.create_share(&ShareSpec::new(loc, "x", "Photos"), 6),
            Err(Error::Duplicate("share"))
        ));
        assert!(matches!(
            db.create_share(&ShareSpec::new(LocationId(404), "", "ghost"), 6),
            Err(Error::InUse("share"))
        ));
    }

    #[test]
    fn every_field_of_a_share_round_trips_and_only_one_is_home() {
        let (db, loc) = setup();
        let first = db
            .create_share(
                &ShareSpec {
                    is_home: true,
                    ..ShareSpec::new(loc, "site", "site")
                },
                1,
            )
            .unwrap();
        let spec = ShareSpec {
            location_id: loc,
            path: "docs/cv.pdf".into(),
            is_file: true,
            name: "cv".into(),
            kind: ShareKind::Site,
            access: ShareAccess::SecretLink,
            secret_ref: Some("ferry.share.2".into()),
            allow_upload: true,
            webdav: true,
            hidden_files: true,
            is_home: true,
            enabled: false,
            expires_at: Some(900),
        };
        let second = db
            .create_share(&ShareSpec::new(loc, "tmp", "cv"), 2)
            .unwrap();
        let second = db.update_share(second.id, &spec, 3).unwrap();
        assert_eq!(
            (second.spec.clone(), second.created_at, second.updated_at),
            (spec.clone(), 2, 3)
        );
        assert!(!db.share(first.id).unwrap().is_home, "the home flag moved");

        let mut clash = spec.clone();
        clash.name = "SITE".into();
        assert!(matches!(
            db.update_share(second.id, &clash, 4),
            Err(Error::Duplicate("share"))
        ));
        assert!(
            db.update_share(ShareId(404), &spec, 4)
                .unwrap_err()
                .is_not_found()
        );
        assert_eq!(
            db.shares()
                .unwrap()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["cv", "site"]
        );
    }

    #[test]
    fn only_enabled_unexpired_shares_are_served() {
        let (db, loc) = setup();
        let on = db.create_share(&ShareSpec::new(loc, "a", "on"), 1).unwrap();
        let off = db
            .create_share(&ShareSpec::new(loc, "b", "off"), 1)
            .unwrap();
        let brief = db
            .create_share(
                &ShareSpec {
                    expires_at: Some(100),
                    ..ShareSpec::new(loc, "c", "brief")
                },
                1,
            )
            .unwrap();
        db.set_share_enabled(off.id, false, 2).unwrap();
        let active = |now| {
            db.active_shares(now)
                .unwrap()
                .into_iter()
                .map(|s| s.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(active(50), [brief.id, on.id]);
        assert_eq!(active(100), [on.id], "expiry is exclusive");
        db.delete_share(on.id).unwrap();
        assert!(db.delete_share(on.id).unwrap_err().is_not_found());
        assert!(
            db.set_share_enabled(on.id, true, 3)
                .unwrap_err()
                .is_not_found()
        );
        db.delete_location(loc).unwrap();
        assert!(
            db.shares().unwrap().is_empty(),
            "shares go with their location"
        );
    }

    #[test]
    fn the_request_log_never_holds_more_than_its_cap() {
        let (db, loc) = setup();
        let share = db
            .create_share(&ShareSpec::new(loc, "photos", "photos"), 1)
            .unwrap();
        for i in 0..(i64::from(SERVER_LOG_CAP) + 25) {
            db.log_request(&request(i, Some(&share))).unwrap();
        }
        assert_eq!(
            db.stats().unwrap().rows("server_log"),
            u64::from(SERVER_LOG_CAP)
        );
        let newest = db.server_log(PageRequest::first(2)).unwrap();
        assert_eq!(
            newest.items.iter().map(|e| e.entry.at).collect::<Vec<_>>(),
            [1024, 1023]
        );
        assert_eq!(newest.items[0].entry, request(1024, Some(&share)));

        // Walk to the end: the oldest line kept is the 26th written.
        let mut page = newest;
        let mut oldest = 0;
        let mut count = 2;
        while let Some(next) = page.next {
            page = db.server_log(PageRequest::after(next, 1000)).unwrap();
            count += page.items.len();
            oldest = page.items.last().map_or(oldest, |e| e.entry.at);
        }
        assert_eq!((count, oldest), (1000, 25));

        // The line outlives its share, by name.
        db.delete_share(share.id).unwrap();
        let line = &db.server_log(PageRequest::first(1)).unwrap().items[0].entry;
        assert_eq!(
            (line.share_id, line.share_name.as_deref()),
            (None, Some("photos"))
        );
        // A request for a share that has just gone is still logged.
        db.log_request(&request(5000, Some(&share))).unwrap();
        assert_eq!(
            db.server_log(PageRequest::first(1)).unwrap().items[0]
                .entry
                .share_id,
            None
        );

        db.clear_server_log().unwrap();
        assert!(
            db.server_log(PageRequest::default())
                .unwrap()
                .items
                .is_empty()
        );
    }
}
