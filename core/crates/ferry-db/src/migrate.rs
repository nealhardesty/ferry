//! Numbered, forward-only migrations (ARCHITECTURE §8).
//!
//! The schema number is SQLite's `user_version`, an integer in the file
//! header. It is its own number and is not the app version (SPEC §24.3).
//! It lives in the header, not in a table, so it can be read before
//! anything is known about the tables, and it is written in the same
//! transaction as the migration it records.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

/// One step of the schema's history. Once released, a migration is never
/// edited: a mistake is corrected by the next one.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Migration {
    /// The schema number the database has once this has run. Consecutive
    /// from 1.
    pub(crate) version: u32,
    /// A short name for logs and errors.
    pub(crate) name: &'static str,
    /// The statements. They run in one transaction.
    pub(crate) sql: &'static str,
    /// Set for a migration that rebuilds a table: SQLite's procedure for
    /// that needs foreign keys off while it runs. They are checked before
    /// the transaction commits.
    pub(crate) rebuilds_tables: bool,
}

/// Every migration, oldest first.
pub(crate) const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial",
        sql: include_str!("migrations/0001_initial.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 2,
        name: "sub_locations_and_run_pairs",
        sql: include_str!("migrations/0002_sub_locations_and_run_pairs.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 3,
        name: "notices",
        sql: include_str!("migrations/0003_notices.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 4,
        name: "scan_cache",
        sql: include_str!("migrations/0004_scan_cache.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 5,
        name: "system_transfers",
        sql: include_str!("migrations/0005_system_transfers.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 6,
        name: "first_run_review",
        sql: include_str!("migrations/0006_first_run_review.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 7,
        name: "identity_by_id",
        sql: include_str!("migrations/0007_identity_by_id.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 8,
        name: "skipped_folders",
        sql: include_str!("migrations/0008_skipped_folders.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 9,
        name: "git",
        sql: include_str!("migrations/0009_git.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 10,
        name: "reading",
        sql: include_str!("migrations/0010_reading.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 11,
        name: "reading_on",
        sql: include_str!("migrations/0011_reading_on.sql"),
        rebuilds_tables: false,
    },
    Migration {
        version: 12,
        name: "restored_folders",
        sql: include_str!("migrations/0012_restored_folders.sql"),
        rebuilds_tables: false,
    },
];

/// The schema number this build creates and understands.
pub const SCHEMA_VERSION: u32 = MIGRATIONS[MIGRATIONS.len() - 1].version;

/// What opening the database had to do. Diagnostics shows it, and a caller
/// can tell a brand-new database from an existing one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenReport {
    /// True when the file did not exist, or held no schema, before this
    /// open.
    pub created: bool,
    /// The schema number found in the file: 0 for a new one.
    pub schema_before: u32,
    /// The schema number now.
    pub schema_now: u32,
    /// The copies taken before migrations in this open, oldest first.
    pub backups: Vec<PathBuf>,
}

pub(crate) fn schema_version(conn: &Connection) -> Result<u32> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    u32::try_from(v).map_err(|_| Error::Unreadable {
        column: "user_version".into(),
        detail: format!("{v} is not a schema number"),
    })
}

/// Where the copy taken before migration `version` goes: beside the
/// database, named for the schema the copy holds.
pub(crate) fn backup_path(db: &Path, version: u32) -> PathBuf {
    let mut name = db.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".before-v{version}"));
    db.with_file_name(name)
}

/// Brings `conn` up to the last of `migrations`.
///
/// `db_path` is `None` for an in-memory database, which is never copied.
/// A new, empty file is not copied either: there is nothing to save.
pub(crate) fn run(
    conn: &mut Connection,
    db_path: Option<&Path>,
    migrations: &[Migration],
    backups_kept: usize,
) -> Result<OpenReport> {
    let before = schema_version(conn)?;
    let newest = migrations.last().map_or(0, |m| m.version);
    if before > newest {
        return Err(Error::SchemaTooNew {
            found: before,
            supported: newest,
        });
    }

    let mut report = OpenReport {
        created: before == 0,
        schema_before: before,
        schema_now: before,
        backups: Vec::new(),
    };

    for m in migrations.iter().filter(|m| m.version > before) {
        // A file that held no schema has nothing to save, however many
        // migrations it takes to bring it up to date.
        if before > 0
            && m.version > 1
            && let Some(path) = db_path
        {
            let copy = backup_path(path, m.version);
            copy_aside(conn, &copy)?;
            report.backups.push(copy);
        }
        apply(conn, m).map_err(|source| Error::Migration {
            version: m.version,
            name: m.name,
            source: Box::new(source),
        })?;
        report.schema_now = m.version;
    }

    if let Some(path) = db_path
        && !report.backups.is_empty()
    {
        drop_old_backups(path, newest, backups_kept, before);
    }
    Ok(report)
}

fn apply(conn: &mut Connection, m: &Migration) -> Result<()> {
    if m.rebuilds_tables {
        // Cannot be changed inside a transaction, so it is set around it.
        conn.pragma_update(None, "foreign_keys", false)?;
    }
    let outcome = (|| -> Result<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(m.sql)?;
        if m.rebuilds_tables {
            let broken: Option<String> = tx
                .prepare("PRAGMA foreign_key_check")?
                .query_map([], |r| r.get::<_, String>(0))?
                .next()
                .transpose()?;
            if let Some(table) = broken {
                return Err(Error::Unreadable {
                    column: table,
                    detail: "a row refers to a row that the migration removed".into(),
                });
            }
        }
        tx.pragma_update(None, "user_version", m.version)?;
        tx.commit()?;
        Ok(())
    })();
    if m.rebuilds_tables {
        conn.pragma_update(None, "foreign_keys", true)?;
    }
    outcome
}

/// Copies the database to `to` as one consistent file, write-ahead log
/// included, without stopping readers.
fn copy_aside(conn: &Connection, to: &Path) -> Result<()> {
    match std::fs::remove_file(to) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Error::io("replacing the old copy at", to, e)),
    }
    let target = to.to_str().ok_or_else(|| {
        Error::io(
            "naming the copy at",
            to,
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "path is not UTF-8"),
        )
    })?;
    conn.execute("VACUUM INTO ?1", [target])?;
    Ok(())
}

/// Keeps the newest `keep` copies, and every copy this open took: when a
/// file is brought up by several migrations at once, the copy from before
/// the first of them is the file as its last build left it, and is the
/// one worth most. Failing to remove an old one is not an error: it costs
/// disk space, not correctness.
fn drop_old_backups(db: &Path, newest: u32, keep: usize, before: u32) {
    let keep = u32::try_from(keep).unwrap_or(u32::MAX);
    for version in 2..=newest.saturating_sub(keep).min(before) {
        let _ = std::fs::remove_file(backup_path(db, version));
    }
}
