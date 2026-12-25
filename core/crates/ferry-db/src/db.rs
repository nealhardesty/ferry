//! The database handle: opening, pragmas, the connections, health.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::migrate::{self, Migration, OpenReport};

/// `FRRY` in ASCII: written to the file header so that Ferry never runs its
/// migrations over some other program's SQLite file.
pub const APPLICATION_ID: i64 = 0x4652_5259;

/// How the database is opened. The defaults are the ones the apps use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenOptions {
    /// How many idle read connections are kept for reuse. More may exist
    /// for a moment under load; the extra ones are closed when returned.
    pub idle_readers: usize,
    /// How many copies taken before migrations are kept beside the file.
    pub backups_kept: usize,
    /// How long a statement waits for a lock before failing as busy. Only
    /// one process opens the file, so this is only ever a reader waiting
    /// for a checkpoint.
    pub busy_timeout: Duration,
    /// SQLite's page cache for each connection, in KiB.
    pub cache_kib: u32,
}

impl Default for OpenOptions {
    fn default() -> Self {
        Self {
            idle_readers: 4,
            backups_kept: 2,
            busy_timeout: Duration::from_secs(5),
            cache_kib: 4096,
        }
    }
}

/// The open database.
///
/// Cheap to clone: every clone is the same database. See the
/// [crate documentation](crate) for how it is shared between threads and
/// used from asynchronous code.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

struct Inner {
    /// `None` for an in-memory database.
    path: Option<PathBuf>,
    options: OpenOptions,
    report: OpenReport,
    /// The one connection that writes. SQLite allows one writer at a time
    /// in any case; taking the lock here instead of inside SQLite means a
    /// writer waits in an orderly queue and never sees `SQLITE_BUSY`.
    writer: Mutex<Connection>,
    /// Idle read-only connections. In write-ahead mode readers do not wait
    /// for the writer or for each other.
    readers: Mutex<Vec<Connection>>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db")
            .field("path", &self.inner.path)
            .finish_non_exhaustive()
    }
}

/// A poisoned lock means another thread panicked while holding the
/// connection. Its transaction was rolled back as it unwound, so the
/// connection itself is sound and is used again.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Db {
    /// Opens the database at `path`, creating it and its folder if they do
    /// not exist, and brings its schema up to date.
    ///
    /// # Errors
    ///
    /// [`Error::NotFerry`] for another program's SQLite file,
    /// [`Error::SchemaTooNew`] for a file written by a newer build, and
    /// [`Error::Migration`] when a migration fails; in each case the file
    /// is left as it was.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with(path, OpenOptions::default())
    }

    /// [`Db::open`] with options.
    ///
    /// # Errors
    ///
    /// As [`Db::open`].
    pub fn open_with(path: impl AsRef<Path>, options: OpenOptions) -> Result<Self> {
        Self::open_migrating(path.as_ref(), options, migrate::MIGRATIONS)
    }

    /// An empty database in memory, for tests. It has one connection, so
    /// reads wait for writes.
    ///
    /// # Errors
    ///
    /// Only if SQLite cannot start.
    pub fn open_in_memory() -> Result<Self> {
        let options = OpenOptions::default();
        let mut conn = Connection::open_in_memory()?;
        configure(&conn, &options, false)?;
        conn.pragma_update(None, "application_id", APPLICATION_ID)?;
        let report = migrate::run(&mut conn, None, migrate::MIGRATIONS, 0)?;
        Ok(Self {
            inner: Arc::new(Inner {
                path: None,
                options,
                report,
                writer: Mutex::new(conn),
                readers: Mutex::new(Vec::new()),
            }),
        })
    }

    pub(crate) fn open_migrating(
        path: &Path,
        options: OpenOptions,
        migrations: &[Migration],
    ) -> Result<Self> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir).map_err(|e| Error::io("creating", dir, e))?;
        }
        let mut conn = Connection::open_with_flags(path, writer_flags())?;

        // Look before touching: a file that is not Ferry's is left alone.
        let app_id: i64 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version = migrate::schema_version(&conn)?;
        let objects: i64 =
            conn.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
        let blank = app_id == 0 && version == 0 && objects == 0;
        if !blank && app_id != APPLICATION_ID {
            return Err(Error::NotFerry {
                path: path.to_owned(),
                found: app_id,
            });
        }

        configure(&conn, &options, true)?;
        if blank {
            conn.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        let report = migrate::run(&mut conn, Some(path), migrations, options.backups_kept)?;

        Ok(Self {
            inner: Arc::new(Inner {
                path: Some(path.to_owned()),
                options,
                report,
                writer: Mutex::new(conn),
                readers: Mutex::new(Vec::new()),
            }),
        })
    }

    /// The file, or `None` for an in-memory database.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.inner.path.as_deref()
    }

    /// What opening had to do: whether the file was new, and which
    /// migrations ran.
    #[must_use]
    pub fn open_report(&self) -> &OpenReport {
        &self.inner.report
    }

    /// Runs `f` in a write transaction on the one writing connection.
    /// Commits when `f` returns `Ok`; rolls back on `Err` or a panic.
    pub(crate) fn write<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut conn = lock(&self.inner.writer);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    /// Runs `f` on a read-only connection, inside one read transaction, so
    /// everything `f` reads is from the same moment.
    pub(crate) fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let Some(path) = &self.inner.path else {
            // In memory there is one connection.
            let conn = lock(&self.inner.writer);
            let tx = conn.unchecked_transaction()?;
            let out = f(&tx)?;
            drop(tx);
            return Ok(out);
        };
        let idle = lock(&self.inner.readers).pop();
        let conn = match idle {
            Some(conn) => conn,
            None => {
                let conn = Connection::open_with_flags(path, reader_flags())?;
                configure(&conn, &self.inner.options, false)?;
                conn
            }
        };
        let out = (|| {
            let tx = conn.unchecked_transaction()?;
            let out = f(&tx)?;
            drop(tx);
            Ok(out)
        })();
        let mut readers = lock(&self.inner.readers);
        if readers.len() < self.inner.options.idle_readers {
            readers.push(conn);
        }
        out
    }

    /// Runs SQLite's full integrity check and the foreign-key check.
    /// Reads every page: seconds on a large database. Diagnostics offers
    /// it; nothing runs it unasked.
    ///
    /// # Errors
    ///
    /// Only when the check itself cannot run. Damage is reported in the
    /// result, not as an error.
    pub fn integrity_check(&self) -> Result<IntegrityReport> {
        self.check("PRAGMA integrity_check")
    }

    /// The quick form of [`Db::integrity_check`]: page structure only,
    /// without checking that indexes match their tables.
    ///
    /// # Errors
    ///
    /// As [`Db::integrity_check`].
    pub fn quick_check(&self) -> Result<IntegrityReport> {
        self.check("PRAGMA quick_check")
    }

    fn check(&self, pragma: &str) -> Result<IntegrityReport> {
        self.read(|c| {
            let mut problems = Vec::new();
            let mut stmt = c.prepare(pragma)?;
            for line in stmt.query_map([], |r| r.get::<_, String>(0))? {
                let line = line?;
                if line != "ok" {
                    problems.push(line);
                }
            }
            let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
            let rows = stmt.query_map([], |r| {
                Ok(format!(
                    "{} row {} refers to a missing row of {}",
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or_default(),
                    r.get::<_, String>(2)?
                ))
            })?;
            for line in rows {
                problems.push(line?);
            }
            Ok(IntegrityReport { problems })
        })
    }

    /// Sizes and row counts for the Diagnostics screen.
    ///
    /// # Errors
    ///
    /// If the database cannot be read.
    pub fn stats(&self) -> Result<DbStats> {
        let mut stats = self.read(|c| {
            let pragma = |name: &str| -> Result<i64> { Ok(c.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))?) };
            let mut tables = Vec::new();
            let names: Vec<String> = c
                .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for name in names {
                // Table names come from the schema, not from a caller.
                let rows: i64 = c.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| r.get(0))?;
                tables.push(TableStats { name, rows: u64::try_from(rows).unwrap_or(0) });
            }
            let page_size = u64::try_from(pragma("page_size")?).unwrap_or(0);
            let page_count = u64::try_from(pragma("page_count")?).unwrap_or(0);
            let free_pages = u64::try_from(pragma("freelist_count")?).unwrap_or(0);
            Ok(DbStats {
                schema_version: migrate::schema_version(c)?,
                sqlite_version: rusqlite::version().to_owned(),
                journal_mode: c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?,
                page_size,
                page_count,
                free_pages,
                data_bytes: page_size * page_count,
                file_bytes: 0,
                wal_bytes: 0,
                tables,
            })
        })?;
        if let Some(path) = &self.inner.path {
            stats.file_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            let mut wal = path.clone().into_os_string();
            wal.push("-wal");
            stats.wal_bytes = std::fs::metadata(wal).map(|m| m.len()).unwrap_or(0);
        }
        Ok(stats)
    }

    /// Moves the write-ahead log into the main file and empties it. Called
    /// when the app goes to the background, so a suspended app leaves one
    /// tidy file behind.
    ///
    /// # Errors
    ///
    /// If SQLite cannot write the file.
    pub fn checkpoint(&self) -> Result<()> {
        let conn = lock(&self.inner.writer);
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Lets SQLite refresh the statistics its query planner uses, where it
    /// judges them stale. Cheap; run it after a sync run and at shutdown.
    ///
    /// # Errors
    ///
    /// If SQLite cannot write the file.
    pub fn optimize(&self) -> Result<()> {
        let conn = lock(&self.inner.writer);
        conn.execute_batch("PRAGMA optimize")?;
        Ok(())
    }

    /// Rewrites the file to give free pages back to the system. Needs free
    /// space equal to the database and blocks writers while it runs:
    /// offered in Diagnostics, never run unasked.
    ///
    /// # Errors
    ///
    /// If there is no room, or the file cannot be written.
    pub fn vacuum(&self) -> Result<()> {
        let conn = lock(&self.inner.writer);
        conn.execute_batch("VACUUM")?;
        Ok(())
    }

    /// Writes a consistent copy of the whole database to `to`, replacing
    /// any file there. Used for the Diagnostics export; the copy holds
    /// paths and names, and no secrets (SPEC §14.2).
    ///
    /// # Errors
    ///
    /// If `to` cannot be written.
    pub fn copy_to(&self, to: impl AsRef<Path>) -> Result<()> {
        let to = to.as_ref();
        match std::fs::remove_file(to) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io("replacing", to, e)),
        }
        let target = to
            .to_str()
            .ok_or(Error::Invalid("the copy's path is not UTF-8"))?;
        let conn = lock(&self.inner.writer);
        conn.execute("VACUUM INTO ?1", [target])?;
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // Best effort on the way out; nothing depends on it.
        let conn = lock(&self.writer);
        let _ = conn.execute_batch("PRAGMA optimize");
    }
}

fn writer_flags() -> OpenFlags {
    // NO_MUTEX: each connection is used by one thread at a time, which the
    // locks above guarantee, so SQLite's own per-connection mutex is waste.
    OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

fn reader_flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

/// The pragmas every connection gets.
fn configure(conn: &Connection, options: &OpenOptions, writer_on_file: bool) -> Result<()> {
    conn.busy_timeout(options.busy_timeout)?;
    if writer_on_file {
        // Write-ahead mode is a property of the file and persists.
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::Unreadable {
                column: "journal_mode".into(),
                detail: format!("the file system gave {mode}, not write-ahead mode"),
            });
        }
        // NORMAL in write-ahead mode: a committed transaction survives the
        // app being killed, and the file is never corrupted. Only losing
        // power can drop the last commits, and it drops them whole: a run
        // item and its snapshot row go together (SPEC §6.6), and the next
        // run plans those files again.
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        // Keep an idle log from holding more than this on disk.
        conn.pragma_update(None, "journal_size_limit", 32 * 1024 * 1024)?;
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -i64::from(options.cache_kib))?;
    conn.set_prepared_statement_cache_capacity(128);
    Ok(())
}

/// What an integrity check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityReport {
    /// SQLite's own descriptions of each problem. Empty when the database
    /// is sound.
    pub problems: Vec<String>,
}

impl IntegrityReport {
    /// True when nothing is wrong.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Rows in one table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableStats {
    /// The table.
    pub name: String,
    /// How many rows it holds.
    pub rows: u64,
}

/// The database's size and shape, for the Diagnostics screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbStats {
    /// The schema number (not the app version).
    pub schema_version: u32,
    /// The SQLite compiled into this build.
    pub sqlite_version: String,
    /// `wal` on a file; `memory` in memory.
    pub journal_mode: String,
    /// Bytes per page.
    pub page_size: u64,
    /// Pages in the database.
    pub page_count: u64,
    /// Pages that hold nothing and would be returned by a vacuum.
    pub free_pages: u64,
    /// `page_size * page_count`.
    pub data_bytes: u64,
    /// The main file on disk. 0 in memory.
    pub file_bytes: u64,
    /// The write-ahead log on disk.
    pub wal_bytes: u64,
    /// Every table, by name.
    pub tables: Vec<TableStats>,
}

impl DbStats {
    /// The row count of one table, or 0 if there is no such table.
    #[must_use]
    pub fn rows(&self, table: &str) -> u64 {
        self.tables
            .iter()
            .find(|t| t.name == table)
            .map_or(0, |t| t.rows)
    }
}
