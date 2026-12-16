use std::fmt;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

pub const SCHEMA_VERSION: i64 = 6;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

pub fn database_path(data_dir: &Path) -> PathBuf {
    data_dir.join("shell-modoro.sqlite3")
}

pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}

#[derive(Debug)]
pub enum StorageError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    UnsupportedSchema(i64),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "profile filesystem error: {error}"),
            Self::Sqlite(error) => write!(f, "SQLite error: {error}"),
            Self::UnsupportedSchema(version) => write!(f, "unsupported schema version: {version}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::UnsupportedSchema(_) => None,
        }
    }
}

impl From<std::io::Error> for StorageError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Open a profile for writing, creating it and applying supported migrations.
pub fn open_writable(data_dir: &Path) -> Result<Connection, StorageError> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(data_dir)?;

    let path = database_path(data_dir);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(&path) {
        Ok(file) => drop(file),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }

    let mut connection = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    configure(&connection)?;
    {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => {
                transaction.execute_batch(
                    "CREATE TABLE projects (\
                        id INTEGER PRIMARY KEY AUTOINCREMENT CHECK (id > 0),\
                        name TEXT NOT NULL UNIQUE COLLATE BINARY\
                    );\
                    PRAGMA user_version = 1;",
                )?;
            }
            1..=SCHEMA_VERSION => {}
            _ => return Err(StorageError::UnsupportedSchema(version)),
        }
        if version < 2 {
            transaction.execute_batch(include_str!("migrations/002-catalog.sql"))?;
        }
        if version < 3 {
            transaction.execute_batch(include_str!("migrations/003-timer.sql"))?;
            transaction.pragma_update(None, "user_version", 3)?;
        }
        if version < 4 {
            transaction.execute_batch(include_str!("migrations/004-breakdowns.sql"))?;
            transaction.pragma_update(None, "user_version", 4)?;
        }
        if version < 5 {
            transaction.execute_batch(include_str!("migrations/005-task-estimates.sql"))?;
            transaction.pragma_update(None, "user_version", 5)?;
        }
        if version < 6 {
            transaction.execute_batch(include_str!("migrations/006-finished-early.sql"))?;
            transaction.pragma_update(None, "user_version", 6)?;
        }
        transaction.commit()?;
    }
    connection.pragma_update(None, "journal_mode", "WAL")?;
    Ok(connection)
}

/// Open an existing, current profile without creating or migrating it.
pub fn open_read_only(data_dir: &Path) -> Result<Connection, StorageError> {
    let connection =
        Connection::open_with_flags(database_path(data_dir), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    configure(&connection)?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(3..=SCHEMA_VERSION).contains(&version) {
        return Err(StorageError::UnsupportedSchema(version));
    }
    Ok(connection)
}

pub fn schema_version(data_dir: &Path) -> Result<i64, StorageError> {
    let db =
        Connection::open_with_flags(database_path(data_dir), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    configure(&db)?;
    Ok(db.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn configure(connection: &Connection) -> Result<(), StorageError> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    Ok(())
}
