use shell_modoro::{
    catalog::{self, Kind, TaskFilter, TaskInput, TaskUpdate},
    storage,
};
use tempfile::tempdir;

#[test]
fn migration_and_catalog_lifecycle() {
    let dir = tempdir().unwrap();
    let db = rusqlite::Connection::open(storage::database_path(dir.path())).unwrap();
    db.execute_batch("CREATE TABLE projects(id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),name TEXT NOT NULL UNIQUE COLLATE BINARY); INSERT INTO projects(name) VALUES('Kept'); PRAGMA user_version=1;").unwrap();
    drop(db);
    let db = storage::open_writable(dir.path()).unwrap();
    assert_eq!(
        db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        storage::SCHEMA_VERSION
    );
    drop(db);
    let project = catalog::list_named(dir.path(), Kind::Project)
        .unwrap()
        .remove(0);
    assert_eq!(project.name, "Kept");
    let tag = catalog::add_named(dir.path(), Kind::Tag, " Work ").unwrap();
    let task = catalog::add_task(
        dir.path(),
        TaskInput {
            title: "  Report ".into(),
            project_id: Some(project.id),
            tag_ids: vec![tag.id],
            due_date: Some("2024-02-29".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(task.title, "Report");
    assert_eq!(task.priority, "normal");
    assert_eq!(
        catalog::list_tasks(
            dir.path(),
            &TaskFilter {
                tag_id: Some(tag.id),
                text: Some("port".into()),
                ..Default::default()
            }
        )
        .unwrap(),
        vec![task.clone()]
    );
    assert!(
        catalog::update_task(
            dir.path(),
            task.id,
            TaskUpdate {
                tag_ids: Some(vec![999]),
                title: Some("Changed".into()),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(catalog::show_task(dir.path(), task.id).unwrap(), task);
    catalog::delete_named(dir.path(), Kind::Project, project.id, true).unwrap();
    catalog::delete_named(dir.path(), Kind::Tag, tag.id, true).unwrap();
    let task = catalog::show_task(dir.path(), task.id).unwrap();
    assert_eq!(task.project_id, None);
    assert!(task.tags.is_empty());
    assert!(catalog::delete_task(dir.path(), task.id, false).is_err());
    catalog::delete_task(dir.path(), task.id, true).unwrap();
    let next = catalog::add_task(
        dir.path(),
        TaskInput {
            title: "Next".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(next.id > task.id);
}
#[test]
fn empty_reads_validation_and_active_timer() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("missing");
    assert!(
        catalog::list_tasks(&path, &TaskFilter::default())
            .unwrap()
            .is_empty()
    );
    assert!(!path.exists());
    assert!(
        catalog::add_task(
            &path,
            TaskInput {
                title: " ".into(),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(!path.exists());
    assert!(
        catalog::add_task(
            &path,
            TaskInput {
                title: "x".into(),
                due_date: Some("2023-02-29".into()),
                ..Default::default()
            }
        )
        .is_err()
    );
    let task = catalog::add_task(
        &path,
        TaskInput {
            title: "x".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let db = storage::open_writable(&path).unwrap();
    db.execute(
        "UPDATE timer_state SET task_id=?1, status='paused' WHERE singleton=1",
        [task.id],
    )
    .unwrap();
    db.execute("INSERT INTO sessions(task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES(?1,'focus','completed',60000,60000,0,60000)", [task.id]).unwrap();
    drop(db);
    assert!(matches!(
        catalog::delete_task(&path, task.id, true),
        Err(catalog::Error::ActiveFocus)
    ));
    let db = storage::open_writable(&path).unwrap();
    db.execute(
        "UPDATE timer_state SET task_id=NULL,status='idle' WHERE singleton=1",
        [],
    )
    .unwrap();
    drop(db);
    catalog::delete_task(&path, task.id, true).unwrap();
    let db = storage::open_read_only(&path).unwrap();
    assert_eq!(
        db.query_row("SELECT task_id FROM sessions", [], |r| r
            .get::<_, Option<i64>>(0))
            .unwrap(),
        None
    );
}
