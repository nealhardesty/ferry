//! The one error type of this crate.

use std::path::PathBuf;

/// What a database call returns.
pub type Result<T> = std::result::Result<T, Error>;

/// Everything that can go wrong in the database.
///
/// These are causes, not words for a person: the layers above map them onto
/// the error kinds of ARCHITECTURE §5.1 (almost always `Internal`, with
/// [`Error::NotFound`] as `NotFound`), and the apps choose the wording
/// (SPEC §22.4).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// SQLite refused or failed.
    #[error("sqlite: {0}")]
    Sqlite(#[source] rusqlite::Error),

    /// A file beside the database could not be read, written or copied.
    #[error("{action} {path}: {source}")]
    Io {
        /// What was being done, as a verb phrase.
        action: &'static str,
        /// The file concerned.
        path: PathBuf,
        /// The system's error.
        #[source]
        source: std::io::Error,
    },

    /// The file exists and is a SQLite database, but not one of Ferry's.
    #[error("{path} is not a Ferry database (application id {found:#x})")]
    NotFerry {
        /// The file that was opened.
        path: PathBuf,
        /// The application ID found in its header.
        found: i64,
    },

    /// The file was written by a newer build than this one. Migrations only
    /// go forward (ARCHITECTURE §8), so it is refused untouched.
    #[error("database schema {found} is newer than this build understands ({supported})")]
    SchemaTooNew {
        /// The schema number in the file.
        found: u32,
        /// The newest schema this build can open.
        supported: u32,
    },

    /// A migration failed. The database is still at the schema before it,
    /// and the copy taken before the migration is still on disk.
    #[error("migration {version} ({name}) failed: {source}")]
    Migration {
        /// The migration's number.
        version: u32,
        /// The migration's name.
        name: &'static str,
        /// Why.
        #[source]
        source: Box<Error>,
    },

    /// A row that was named by ID or key does not exist.
    #[error("no {table} with {key}")]
    NotFound {
        /// The table that was asked.
        table: &'static str,
        /// The ID or key, as text.
        key: String,
    },

    /// The row cannot be deleted or changed because others depend on it:
    /// a connection that still has locations, a location a sync still uses.
    /// Also raised when a row names a parent that does not exist.
    #[error("{0}: the row is still referred to, or refers to a row that does not exist")]
    InUse(&'static str),

    /// A row with the same unique key already exists.
    #[error("{0}: a row with this key already exists")]
    Duplicate(&'static str),

    /// A run item was not open when it was finished, failed or skipped.
    /// An item is closed exactly once (SPEC §6.6).
    #[error("run item {item} is {state}, not open")]
    ItemNotOpen {
        /// The item.
        item: i64,
        /// The state it was found in.
        state: String,
    },

    /// The run has already ended, so nothing more can be journalled in it.
    #[error("run {0} has already ended")]
    RunEnded(i64),

    /// A stored value is not one this build understands: an unknown
    /// enumeration value, or JSON that does not parse.
    #[error("unreadable value in {column}: {detail}")]
    Unreadable {
        /// The column, or the setting key.
        column: String,
        /// What was wrong with it.
        detail: String,
    },

    /// A value could not be turned into JSON, or a number does not fit the
    /// column (SQLite integers are signed 64-bit).
    #[error("value cannot be stored: {0}")]
    Unstorable(String),

    /// The caller's arguments contradict each other. The message says how.
    #[error("invalid argument: {0}")]
    Invalid(&'static str),
}

impl Error {
    /// True when trying again later may work: the file was busy or locked.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Sqlite(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        )
    }

    /// True for [`Error::NotFound`].
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound { .. })
    }

    pub(crate) fn not_found(table: &'static str, key: impl ToString) -> Self {
        Self::NotFound {
            table,
            key: key.to_string(),
        }
    }

    pub(crate) fn io(
        action: &'static str,
        path: impl Into<PathBuf>,
        source: std::io::Error,
    ) -> Self {
        Self::Io {
            action,
            path: path.into(),
            source,
        }
    }

    /// Gives a constraint failure the name of the table it happened on.
    pub(crate) fn on(self, table: &'static str) -> Self {
        match self {
            Self::InUse(_) => Self::InUse(table),
            Self::Duplicate(_) => Self::Duplicate(table),
            other => other,
        }
    }
}

// SQLite's extended result codes for the constraint failures told apart here.
const SQLITE_CONSTRAINT_FOREIGNKEY: i32 = 787;
const SQLITE_CONSTRAINT_PRIMARYKEY: i32 = 1555;
const SQLITE_CONSTRAINT_UNIQUE: i32 = 2067;
const SQLITE_CONSTRAINT_TRIGGER: i32 = 1811;

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        match &e {
            rusqlite::Error::SqliteFailure(f, _) => match f.extended_code.get() {
                // RESTRICT is reported as a trigger failure by some paths.
                SQLITE_CONSTRAINT_FOREIGNKEY | SQLITE_CONSTRAINT_TRIGGER => Self::InUse("row"),
                SQLITE_CONSTRAINT_PRIMARYKEY | SQLITE_CONSTRAINT_UNIQUE => Self::Duplicate("row"),
                _ => Self::Sqlite(e),
            },
            rusqlite::Error::FromSqlConversionFailure(idx, _, source) => Self::Unreadable {
                column: format!("column {idx}"),
                detail: source.to_string(),
            },
            _ => Self::Sqlite(e),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Unstorable(e.to_string())
    }
}
