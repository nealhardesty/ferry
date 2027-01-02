//! Accounts and connections: `account`, `connection`.
//!
//! An account is a sign-in (Google, GitHub). A connection is a server,
//! bucket or drive (ARCHITECTURE §6). Neither row ever holds a secret:
//! `secret_ref` names the Keychain or Keystore item (SPEC §14.2), and a
//! connection's `settings` hold hosts, shares, regions and the like.

use rusqlite::{Connection as Sqlite, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{Error, Result};
use crate::types::{AccountId, AsJson, Cols, ConnectionId, UnixMillis, text_enum};

text_enum!(
    /// Who an account is with.
    AccountKind {
        /// Google, for Drive (SPEC §8.5).
        Google => "google",
        /// GitHub (SPEC §11.4).
        GitHub => "github",
    }
);

text_enum!(
    /// Whether an account's sign-in still works.
    AccountState {
        /// Signed in.
        Ok => "ok",
        /// The service refused the saved sign-in; the user must sign in again.
        NeedsSignIn => "needs_sign_in",
    }
);

/// The part of an account that is chosen when it is added or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSpec {
    /// Who the account is with.
    pub kind: AccountKind,
    /// The name shown in the interface.
    pub display_name: String,
    /// The account's own name for itself: an address or a user name.
    pub login: Option<String>,
    /// The name of the Keychain or Keystore item that holds its tokens.
    pub secret_ref: Option<String>,
    /// The scopes that were granted.
    pub scopes: Vec<String>,
}

/// A signed-in account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The row.
    pub id: AccountId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: AccountSpec,
    /// Whether the sign-in still works.
    pub state: AccountState,
    /// When it was added.
    pub created_at: UnixMillis,
    /// When it last changed.
    pub updated_at: UnixMillis,
    /// The address the service gives for commits, which keeps the real
    /// one private (SPEC §11.1).
    pub commit_email: Option<String>,
}

impl std::ops::Deref for Account {
    type Target = AccountSpec;
    fn deref(&self) -> &AccountSpec {
        &self.spec
    }
}

const ACCOUNT_COLS: &str = "id, kind, display_name, login, secret_ref, scopes, state, created_at, updated_at, commit_email";

fn account_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    let mut c = Cols::new(row);
    Ok(Account {
        id: c.get()?,
        spec: AccountSpec {
            kind: c.get()?,
            display_name: c.get()?,
            login: c.get()?,
            secret_ref: c.get()?,
            scopes: c.json()?,
        },
        state: c.get()?,
        created_at: c.get()?,
        updated_at: c.get()?,
        commit_email: c.get()?,
    })
}

pub(crate) fn get_account(c: &Sqlite, id: AccountId) -> Result<Account> {
    c.prepare_cached(&format!("SELECT {ACCOUNT_COLS} FROM account WHERE id = ?1"))?
        .query_row([id], account_row)
        .optional()?
        .ok_or_else(|| Error::not_found("account", id))
}

text_enum!(
    /// The protocol of a connection.
    ConnectionKind {
        /// An SMB server (SPEC §8.3).
        Smb => "smb",
        /// An S3 bucket or a compatible one (SPEC §8.4).
        S3 => "s3",
        /// A Google Drive, signed in through an account (SPEC §8.5).
        GoogleDrive => "google_drive",
        /// A WebDAV server (SPEC §8.6).
        WebDav => "webdav",
        /// A computer over SSH (SPEC §8.12).
        Ssh => "ssh",
    }
);

text_enum!(
    /// What is known about reaching a connection. The split between
    /// unreachable and needing sign-in is what lets the interface tell
    /// waiting from failed (SPEC §16.3).
    ConnectionState {
        /// Never reached, by a test or by use (SPEC §8.10).
        Unknown => "unknown",
        /// The last request was answered.
        Ok => "ok",
        /// The last request could not reach it. Waiting, not failed.
        Unreachable => "unreachable",
        /// Its credentials were refused.
        NeedsSignIn => "needs_sign_in",
    }
);

/// The part of a connection that is chosen when it is added or edited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionSpec {
    /// The protocol.
    pub kind: ConnectionKind,
    /// The name shown in the interface, and used in conflict copies
    /// (SPEC §6.7).
    pub name: String,
    /// Everything the backend needs that is not a secret: host, share,
    /// bucket, region, user name, pinned certificate fingerprint. The
    /// backend owns the shape; this crate stores it whole.
    pub settings: serde_json::Value,
    /// The name of the Keychain or Keystore item that holds its password
    /// or keys.
    pub secret_ref: Option<String>,
    /// The account it signs in with, for Drive.
    pub account_id: Option<AccountId>,
    /// The address used at home (SPEC §8.8).
    pub home_address: Option<String>,
    /// The address used away from home, such as a Tailscale name.
    pub away_address: Option<String>,
}

impl ConnectionSpec {
    /// A connection with no settings yet.
    #[must_use]
    pub fn new(kind: ConnectionKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            settings: serde_json::Value::Object(serde_json::Map::new()),
            secret_ref: None,
            account_id: None,
            home_address: None,
            away_address: None,
        }
    }
}

/// A server, bucket or drive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// The row.
    pub id: ConnectionId,
    /// What was chosen.
    #[serde(flatten)]
    pub spec: ConnectionSpec,
    /// When it last answered.
    pub last_success_at: Option<UnixMillis>,
    /// What is known about reaching it.
    pub state: ConnectionState,
    /// The error code behind the state, if any. Never library text.
    pub state_detail: Option<String>,
    /// When it was added.
    pub created_at: UnixMillis,
    /// When its definition last changed.
    pub updated_at: UnixMillis,
}

impl std::ops::Deref for Connection {
    type Target = ConnectionSpec;
    fn deref(&self) -> &ConnectionSpec {
        &self.spec
    }
}

const CONNECTION_COLS: &str = "id, kind, name, settings, secret_ref, account_id, home_address, away_address, \
     last_success_at, state, state_detail, created_at, updated_at";

fn connection_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Connection> {
    let mut c = Cols::new(row);
    Ok(Connection {
        id: c.get()?,
        spec: ConnectionSpec {
            kind: c.get()?,
            name: c.get()?,
            settings: c.json()?,
            secret_ref: c.get()?,
            account_id: c.get()?,
            home_address: c.get()?,
            away_address: c.get()?,
        },
        last_success_at: c.get()?,
        state: c.get()?,
        state_detail: c.get()?,
        created_at: c.get()?,
        updated_at: c.get()?,
    })
}

pub(crate) fn get_connection(c: &Sqlite, id: ConnectionId) -> Result<Connection> {
    c.prepare_cached(&format!(
        "SELECT {CONNECTION_COLS} FROM connection WHERE id = ?1"
    ))?
    .query_row([id], connection_row)
    .optional()?
    .ok_or_else(|| Error::not_found("connection", id))
}

/// Turns "no row changed" into [`Error::NotFound`].
pub(crate) fn changed_one(changed: usize, table: &'static str, key: impl ToString) -> Result<()> {
    if changed == 0 {
        Err(Error::not_found(table, key))
    } else {
        Ok(())
    }
}

/// What [`Db::update_account`] writes, inside a transaction.
pub(crate) fn put_account(
    tx: &Sqlite,
    id: AccountId,
    spec: &AccountSpec,
    now: UnixMillis,
) -> Result<Account> {
    let n = tx.execute(
        "UPDATE account SET kind = ?2, display_name = ?3, login = ?4, secret_ref = ?5, scopes = ?6, \
         updated_at = ?7 WHERE id = ?1",
        params![id, spec.kind, spec.display_name, spec.login, spec.secret_ref, AsJson(&spec.scopes), now],
    )?;
    changed_one(n, "account", id)?;
    get_account(tx, id)
}

/// What [`Db::update_connection`] writes, inside a transaction.
pub(crate) fn put_connection(
    tx: &Sqlite,
    id: ConnectionId,
    spec: &ConnectionSpec,
    now: UnixMillis,
) -> Result<Connection> {
    let n = tx
        .execute(
            "UPDATE connection SET kind = ?2, name = ?3, settings = ?4, secret_ref = ?5, account_id = ?6, \
             home_address = ?7, away_address = ?8, updated_at = ?9 WHERE id = ?1",
            params![
                id,
                spec.kind,
                spec.name,
                AsJson(&spec.settings),
                spec.secret_ref,
                spec.account_id,
                spec.home_address,
                spec.away_address,
                now
            ],
        )
        .map_err(|e| Error::from(e).on("connection"))?;
    changed_one(n, "connection", id)?;
    get_connection(tx, id)
}

/// Adds an account, with the number it is to have or the next one.
pub(crate) fn insert_account(
    tx: &Sqlite,
    id: Option<AccountId>,
    spec: &AccountSpec,
    now: UnixMillis,
) -> Result<AccountId> {
    tx.execute(
        "INSERT INTO account (id, kind, display_name, login, secret_ref, scopes, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            id,
            spec.kind,
            spec.display_name,
            spec.login,
            spec.secret_ref,
            AsJson(&spec.scopes),
            now
        ],
    )?;
    Ok(AccountId(tx.last_insert_rowid()))
}

/// Adds a connection, with the number it is to have or the next one.
pub(crate) fn insert_connection(
    tx: &Sqlite,
    id: Option<ConnectionId>,
    spec: &ConnectionSpec,
    now: UnixMillis,
) -> Result<ConnectionId> {
    tx.execute(
        "INSERT INTO connection (id, kind, name, settings, secret_ref, account_id, home_address, away_address, \
         created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![
            id,
            spec.kind,
            spec.name,
            AsJson(&spec.settings),
            spec.secret_ref,
            spec.account_id,
            spec.home_address,
            spec.away_address,
            now
        ],
    )
    .map_err(|e| Error::from(e).on("connection"))?;
    Ok(ConnectionId(tx.last_insert_rowid()))
}

/// Accounts.
impl Db {
    /// Adds an account.
    ///
    /// # Errors
    ///
    /// If the database cannot be written.
    pub fn create_account(&self, spec: &AccountSpec, now: UnixMillis) -> Result<Account> {
        self.write(|tx| {
            let id = insert_account(tx, None, spec, now)?;
            get_account(tx, id)
        })
    }

    /// One account.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn account(&self, id: AccountId) -> Result<Account> {
        self.read(|c| get_account(c, id))
    }

    /// Every account, oldest first.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn accounts(&self) -> Result<Vec<Account>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!("SELECT {ACCOUNT_COLS} FROM account ORDER BY id"))?
                .query_map([], account_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces an account's definition. Only for the same person's
    /// account: see [`Db::redirect_account`].
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn update_account(
        &self,
        id: AccountId,
        spec: &AccountSpec,
        now: UnixMillis,
    ) -> Result<Account> {
        self.write(|tx| put_account(tx, id, spec, now))
    }

    /// Records whether an account's sign-in still works.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_account_state(
        &self,
        id: AccountId,
        state: AccountState,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE account SET state = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, state, now],
            )?;
            changed_one(n, "account", id)
        })
    }

    /// Records the address an account's service gives for commits.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_account_commit_email(
        &self,
        id: AccountId,
        email: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE account SET commit_email = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, email, now],
            )?;
            changed_one(n, "account", id)
        })
    }

    /// Removes an account. Repositories that used it keep working until
    /// they next need to sign in.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] while a connection still signs in with it.
    pub fn delete_account(&self, id: AccountId) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute("DELETE FROM account WHERE id = ?1", [id])
                .map_err(|e| Error::from(e).on("account"))?;
            changed_one(n, "account", id)
        })
    }
}

/// Connections.
impl Db {
    /// Adds a connection.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] if it names an account that does not exist.
    pub fn create_connection(&self, spec: &ConnectionSpec, now: UnixMillis) -> Result<Connection> {
        self.write(|tx| {
            let id = insert_connection(tx, None, spec, now)?;
            get_connection(tx, id)
        })
    }

    /// One connection.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn connection(&self, id: ConnectionId) -> Result<Connection> {
        self.read(|c| get_connection(c, id))
    }

    /// Every connection, by name.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn connections(&self) -> Result<Vec<Connection>> {
        self.read(|c| {
            let rows = c
                .prepare_cached(&format!(
                    "SELECT {CONNECTION_COLS} FROM connection ORDER BY name COLLATE NOCASE, id"
                ))?
                .query_map([], connection_row)?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
    }

    /// Replaces a connection's definition. Its state is kept. Only for a
    /// change that cannot lead to another place: see
    /// [`Db::redirect_connection`].
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn update_connection(
        &self,
        id: ConnectionId,
        spec: &ConnectionSpec,
        now: UnixMillis,
    ) -> Result<Connection> {
        self.write(|tx| put_connection(tx, id, spec, now))
    }

    /// Changes a connection by what it is at that moment, in one
    /// transaction: what Ferry keeps in it by itself and what a person saves
    /// must not undo each other. `change` returns `None` to leave it. As
    /// [`Db::update_connection`], never for a change that may lead to
    /// another place.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn change_connection(
        &self,
        id: ConnectionId,
        now: UnixMillis,
        change: impl FnOnce(&Connection) -> Option<ConnectionSpec>,
    ) -> Result<Connection> {
        self.write(|tx| {
            let before = get_connection(tx, id)?;
            match change(&before) {
                Some(spec) => put_connection(tx, id, &spec, now),
                None => Ok(before),
            }
        })
    }

    /// Records the outcome of talking to a connection. [`ConnectionState::Ok`]
    /// also sets the time of last success.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] if there is none with this ID.
    pub fn set_connection_state(
        &self,
        id: ConnectionId,
        state: ConnectionState,
        detail: Option<&str>,
        now: UnixMillis,
    ) -> Result<()> {
        self.write(|tx| {
            let n = tx.execute(
                "UPDATE connection SET state = ?2, state_detail = ?3, \
                 last_success_at = CASE WHEN ?2 = 'ok' THEN ?4 ELSE last_success_at END WHERE id = ?1",
                params![id, state, detail, now],
            )?;
            changed_one(n, "connection", id)
        })
    }

    /// Removes a connection.
    ///
    /// # Errors
    ///
    /// [`Error::InUse`] while a location still uses it.
    pub fn delete_connection(&self, id: ConnectionId) -> Result<()> {
        self.write(|tx| {
            let n = tx
                .execute("DELETE FROM connection WHERE id = ?1", [id])
                .map_err(|e| Error::from(e).on("connection"))?;
            changed_one(n, "connection", id)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn google() -> AccountSpec {
        AccountSpec {
            kind: AccountKind::Google,
            display_name: "Ada".into(),
            login: Some("ada@example.org".into()),
            secret_ref: Some("ferry.account.1".into()),
            scopes: vec!["drive".into()],
        }
    }

    #[test]
    fn accounts_round_trip() {
        let db = Db::open_in_memory().unwrap();
        let a = db.create_account(&google(), 10).unwrap();
        assert_eq!(a.spec, google());
        assert_eq!(a.display_name, "Ada", "fields read through the record");
        assert_eq!(
            (a.state, a.created_at, a.updated_at),
            (AccountState::Ok, 10, 10)
        );

        let mut spec = google();
        spec.display_name = "Ada L".into();
        spec.scopes.push("drive.readonly".into());
        let b = db.update_account(a.id, &spec, 20).unwrap();
        assert_eq!((b.spec.clone(), b.created_at, b.updated_at), (spec, 10, 20));

        db.set_account_state(a.id, AccountState::NeedsSignIn, 30)
            .unwrap();
        assert_eq!(db.account(a.id).unwrap().state, AccountState::NeedsSignIn);
        assert_eq!(db.accounts().unwrap().len(), 1);

        db.delete_account(a.id).unwrap();
        assert!(db.account(a.id).unwrap_err().is_not_found());
        assert!(db.delete_account(a.id).unwrap_err().is_not_found());
        assert!(
            db.update_account(a.id, &google(), 1)
                .unwrap_err()
                .is_not_found()
        );
        assert!(
            db.set_account_state(a.id, AccountState::Ok, 1)
                .unwrap_err()
                .is_not_found()
        );
    }

    #[test]
    fn connections_round_trip_and_keep_state_apart_from_definition() {
        let db = Db::open_in_memory().unwrap();
        let mut spec = ConnectionSpec::new(ConnectionKind::Smb, "Home Server");
        spec.settings = serde_json::json!({ "host": "nas.local", "share": "files", "user": "ada" });
        spec.secret_ref = Some("ferry.connection.1".into());
        spec.home_address = Some("nas.local".into());
        spec.away_address = Some("nas.tailnet.example".into());
        let c = db.create_connection(&spec, 5).unwrap();
        assert_eq!(c.spec, spec);
        assert_eq!(
            (c.state, c.last_success_at),
            (ConnectionState::Unknown, None)
        );

        db.set_connection_state(c.id, ConnectionState::Ok, None, 50)
            .unwrap();
        db.set_connection_state(c.id, ConnectionState::Unreachable, Some("timeout"), 60)
            .unwrap();
        let c = db.connection(c.id).unwrap();
        assert_eq!(c.state, ConnectionState::Unreachable);
        assert_eq!(c.state_detail.as_deref(), Some("timeout"));
        assert_eq!(
            c.last_success_at,
            Some(50),
            "a failure keeps the time of the last success"
        );

        spec.name = "NAS".into();
        let c = db.update_connection(c.id, &spec, 70).unwrap();
        assert_eq!(
            (c.name.as_str(), c.state, c.updated_at),
            ("NAS", ConnectionState::Unreachable, 70)
        );

        // What is there at that moment is what the change is given.
        let same = db
            .change_connection(c.id, 80, |now| {
                assert_eq!(now.name, "NAS");
                None
            })
            .unwrap();
        assert_eq!(same, c, "nothing was written");
        let changed = db
            .change_connection(c.id, 90, |now| {
                let mut spec = now.spec.clone();
                spec.settings["files"] = "sftp".into();
                Some(spec)
            })
            .unwrap();
        assert_eq!(changed.settings["files"], "sftp");
        assert_eq!((changed.name.as_str(), changed.updated_at), ("NAS", 90));
        assert_eq!(db.connection(c.id).unwrap(), changed);

        db.create_connection(&ConnectionSpec::new(ConnectionKind::S3, "archive"), 6)
            .unwrap();
        let names: Vec<_> = db
            .connections()
            .unwrap()
            .into_iter()
            .map(|c| c.spec.name)
            .collect();
        assert_eq!(names, ["archive", "NAS"], "ordered by name, case-blind");

        db.delete_connection(c.id).unwrap();
        assert!(db.connection(c.id).unwrap_err().is_not_found());
    }

    #[test]
    fn an_account_with_a_connection_cannot_be_deleted() {
        let db = Db::open_in_memory().unwrap();
        let a = db.create_account(&google(), 1).unwrap();
        let mut spec = ConnectionSpec::new(ConnectionKind::GoogleDrive, "Drive");
        spec.account_id = Some(a.id);
        let c = db.create_connection(&spec, 1).unwrap();
        assert!(matches!(
            db.delete_account(a.id),
            Err(Error::InUse("account"))
        ));
        db.delete_connection(c.id).unwrap();
        db.delete_account(a.id).unwrap();

        spec.account_id = Some(AccountId(999));
        assert!(matches!(
            db.create_connection(&spec, 1),
            Err(Error::InUse("connection"))
        ));
    }
}
