use std::fs;

use rusqlite::Connection;
use shell_modoro::storage::{self, StorageError};
use tempfile::tempdir;

#[test]
fn automatically_assigned_ids_are_not_reused_after_deletion() {
    let temp = tempdir().unwrap();
    let db = storage::open_writable(temp.path()).unwrap();
    db.execute(
        "INSERT INTO projects (name) VALUES ('first'), ('second')",
        [],
    )
    .unwrap();
    let deleted_id = db.last_insert_rowid();
    db.execute("DELETE FROM projects WHERE id = ?1", [deleted_id])
        .unwrap();
    db.execute("INSERT INTO projects (name) VALUES ('third')", [])
        .unwrap();
    assert!(db.last_insert_rowid() > deleted_id);
}

#[test]
fn conflicting_version_zero_schema_preserves_existing_data() {
    let temp = tempdir().unwrap();
    let path = storage::database_path(temp.path());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE projects (name TEXT); INSERT INTO projects VALUES ('kept');")
        .unwrap();
    drop(db);

    assert!(matches!(
        storage::open_writable(temp.path()),
        Err(StorageError::Sqlite(_))
    ));
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row("SELECT name FROM projects", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "kept"
    );
}

#[test]
fn fresh_and_repeated_opens_set_up_the_profile() {
    let temp = tempdir().unwrap();
    let profile = temp.path().join("profile");
    let db = storage::open_writable(&profile).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        storage::SCHEMA_VERSION
    );
    assert_eq!(
        db.pragma_query_value(None, "foreign_keys", |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    db.execute(
        "INSERT INTO projects (id, name) VALUES (1, 'Work'), (2, 'work')",
        [],
    )
    .unwrap();
    assert!(
        db.execute("INSERT INTO projects (id, name) VALUES (0, 'zero')", [])
            .is_err()
    );
    assert!(
        db.execute("INSERT INTO projects (id, name) VALUES (3, 'Work')", [])
            .is_err()
    );
    drop(db);
    let db = storage::open_writable(&profile).unwrap();
    assert_eq!(
        db.query_row("SELECT count(*) FROM projects", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    let read = storage::open_read_only(&profile).unwrap();
    assert_eq!(
        read.pragma_query_value(None, "foreign_keys", |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(
        read.execute("INSERT INTO projects (name) VALUES ('new')", [])
            .is_err()
    );
}

#[test]
fn read_only_missing_or_stale_does_not_initialize() {
    let temp = tempdir().unwrap();
    let profile = temp.path().join("missing");
    assert!(storage::open_read_only(&profile).is_err());
    assert!(!profile.exists());
    fs::create_dir(&profile).unwrap();
    let path = storage::database_path(&profile);
    drop(Connection::open(&path).unwrap());
    assert!(matches!(
        storage::open_read_only(&profile),
        Err(StorageError::UnsupportedSchema(0))
    ));
    let db = Connection::open(&path).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(db);
    storage::open_writable(&profile).unwrap();
    storage::open_read_only(&profile).unwrap();
}

#[test]
fn future_versions_are_rejected_without_modification() {
    let temp = tempdir().unwrap();
    let path = storage::database_path(temp.path());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE future (value TEXT); INSERT INTO future VALUES ('kept');")
        .unwrap();
    let future = storage::SCHEMA_VERSION + 1;
    db.pragma_update(None, "user_version", future).unwrap();
    drop(db);
    let before = fs::read(&path).unwrap();
    assert!(matches!(
        storage::open_read_only(temp.path()),
        Err(StorageError::UnsupportedSchema(version)) if version == future
    ));
    assert!(matches!(
        storage::open_writable(temp.path()),
        Err(StorageError::UnsupportedSchema(version)) if version == future
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn private_new_paths_and_existing_modes_are_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempdir().unwrap();
    let profile = temp.path().join("parent/profile");
    drop(storage::open_writable(&profile).unwrap());
    for dir in [temp.path().join("parent"), profile.clone()] {
        assert_eq!(fs::metadata(dir).unwrap().permissions().mode() & 0o077, 0);
    }
    let path = storage::database_path(&profile);
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    fs::set_permissions(&profile, fs::Permissions::from_mode(0o750)).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    drop(storage::open_writable(&profile).unwrap());
    assert_eq!(
        fs::metadata(&profile).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn migration_five_preserves_legacy_completion_without_inventing_time() {
    let temp = tempdir().unwrap();
    let db = Connection::open(storage::database_path(temp.path())).unwrap();
    db.execute_batch("CREATE TABLE projects(id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id > 0), name TEXT NOT NULL UNIQUE COLLATE BINARY);").unwrap();
    for sql in [
        include_str!("../src/migrations/002-catalog.sql"),
        include_str!("../src/migrations/003-timer.sql"),
        include_str!("../src/migrations/004-breakdowns.sql"),
    ] {
        db.execute_batch(sql).unwrap();
    }
    db.execute_batch(
        "INSERT INTO tasks(title,status) VALUES('legacy','completed'); PRAGMA user_version=4;",
    )
    .unwrap();
    drop(db);
    let before = shell_modoro::catalog::show_task(temp.path(), 1).unwrap();
    assert_eq!(before.completed_at_ms, None);
    let db = storage::open_writable(temp.path()).unwrap();
    assert_eq!(
        db.query_row("SELECT completed_at_ms FROM tasks WHERE id=1", [], |r| {
            r.get::<_, Option<i64>>(0)
        })
        .unwrap(),
        None
    );
    assert!(
        db.execute("UPDATE tasks SET estimate=0 WHERE id=1", [])
            .is_err()
    );
    assert!(
        db.execute("UPDATE tasks SET estimate=10000 WHERE id=1", [])
            .is_err()
    );
}
