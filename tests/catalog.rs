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
    assert_eq!(task.completed_focus_count, 0);
    let db = storage::open_writable(&path).unwrap();
    db.execute(
        "UPDATE timer_state SET task_id=?1, status='paused' WHERE singleton=1",
        [task.id],
    )
    .unwrap();
    for (id, phase, outcome) in [
        (Some(task.id), "focus", "completed"),
        (Some(task.id), "focus", "canceled"),
        (Some(task.id), "short_break", "completed"),
        (None, "focus", "completed"),
    ] {
        db.execute(
            "INSERT INTO sessions(task_id,snapshot_task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES(?1,?1,?2,?3,60000,60000,0,60000)",
            rusqlite::params![id, phase, outcome],
        ).unwrap();
    }
    drop(db);
    assert_eq!(
        catalog::show_task(&path, task.id)
            .unwrap()
            .completed_focus_count,
        1
    );
    assert_eq!(
        catalog::list_tasks(&path, &TaskFilter::default()).unwrap()[0].completed_focus_count,
        1
    );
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

#[test]
fn validation_and_optimistic_update() {
    let dir = tempdir().unwrap();
    for bad in ["", "  ", "bad\nname", "bad\u{1b}name"] {
        assert!(catalog::add_named(dir.path(), Kind::Project, bad).is_err());
        assert!(
            catalog::add_task(
                dir.path(),
                TaskInput {
                    title: bad.into(),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    for bad in [
        "2023-02-29",
        "1900-02-29",
        "0000-01-01",
        "2024-13-01",
        "2024-04-31",
        "2024-1-01",
        "2024-01-00",
    ] {
        assert!(
            catalog::add_task(
                dir.path(),
                TaskInput {
                    title: "valid".into(),
                    due_date: Some(bad.into()),
                    ..Default::default()
                }
            )
            .is_err(),
            "{bad}"
        );
    }
    let task = catalog::add_task(
        dir.path(),
        TaskInput {
            title: "original".into(),
            due_date: Some("2000-02-29".into()),
            ..Default::default()
        },
    )
    .unwrap();
    catalog::update_task(
        dir.path(),
        task.id,
        TaskUpdate {
            description: Some("new".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(matches!(
        catalog::update_task_if_unchanged(
            dir.path(),
            &task,
            TaskUpdate {
                title: Some("lost".into()),
                ..Default::default()
            }
        ),
        Err(catalog::Error::StaleTask)
    ));
    let current = catalog::show_task(dir.path(), task.id).unwrap();
    assert_eq!(current.title, "original");
    let updated = catalog::update_task_if_unchanged(
        dir.path(),
        &current,
        TaskUpdate {
            title: Some("saved".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(updated.title, "saved");
}

#[test]
fn estimates_inline_names_and_completion_are_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let task = catalog::add_task(
        path,
        TaskInput {
            title: "A".into(),
            new_project: Some("Work".into()),
            new_tags: vec!["one".into()],
            estimate: Some(3),
            ..Default::default()
        },
    )
    .unwrap();
    let changed = catalog::update_task(
        path,
        task.id,
        TaskUpdate {
            new_project: Some("Other".into()),
            new_tags: vec!["one".into(), "two".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(changed.tags.len(), 2);
    assert_ne!(changed.project_id, task.project_id);
    assert!(
        catalog::update_task(
            path,
            task.id,
            TaskUpdate {
                new_project: Some("Rolled back".into()),
                new_tags: vec!["Rolled back".into()],
                estimate: Some(Some(0)),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        !catalog::list_named(path, Kind::Project)
            .unwrap()
            .iter()
            .any(|p| p.name == "Rolled back")
    );
    assert!(
        !catalog::list_named(path, Kind::Tag)
            .unwrap()
            .iter()
            .any(|p| p.name == "Rolled back")
    );
    assert!(
        catalog::update_task_if_unchanged(
            path,
            &task,
            TaskUpdate {
                new_tags: vec!["stale".into()],
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        !catalog::list_named(path, Kind::Tag)
            .unwrap()
            .iter()
            .any(|p| p.name == "stale")
    );
    let completed = catalog::set_task_status(path, task.id, "completed").unwrap();
    assert!(completed.completed_at_ms.is_some());
    assert_eq!(
        catalog::set_task_status(path, task.id, "completed")
            .unwrap()
            .completed_at_ms,
        completed.completed_at_ms
    );
    assert_eq!(
        catalog::set_task_status(path, task.id, "pending")
            .unwrap()
            .completed_at_ms,
        None
    );
}

#[test]
fn due_resolution_is_strict_and_calendar_aware() {
    let today = chrono::NaiveDate::from_ymd_opt(2024, 1, 31).unwrap();
    assert_eq!(
        catalog::resolve_due("+1m", today).unwrap().as_deref(),
        Some("2024-02-29")
    );
    assert_eq!(
        catalog::resolve_due("+1w", today).unwrap().as_deref(),
        Some("2024-02-07")
    );
    assert_eq!(catalog::resolve_due("none", today).unwrap(), None);
    assert!(catalog::resolve_due("2024-2-1", today).is_err());
}

fn log(db: &rusqlite::Connection, task: i64, outcome: &str, phase: &str, minutes: i64) {
    db.execute(
        "INSERT INTO sessions(task_id,snapshot_task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES (?1,?1,?2,?3,1500000,?4,0,0)",
        rusqlite::params![task, phase, outcome, minutes * 60_000],
    )
    .unwrap();
}

#[test]
fn tasks_expose_logged_focus_time() {
    let dir = tempdir().unwrap();
    let add = |title: &str| {
        catalog::add_task(
            dir.path(),
            TaskInput {
                title: title.into(),
                estimate: Some(4),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let worked = add("worked");
    let abandoned = add("abandoned");
    let idle = add("idle");
    let db = storage::open_writable(dir.path()).unwrap();
    for _ in 0..2 {
        log(&db, worked.id, "completed", "focus", 25);
    }
    log(&db, worked.id, "finished_early", "focus", 8);
    log(&db, worked.id, "completed", "short_break", 5);
    log(&db, abandoned.id, "canceled", "focus", 10);
    log(&db, abandoned.id, "skipped", "focus", 3);
    drop(db);

    let shown = catalog::show_task(dir.path(), worked.id).unwrap();
    assert_eq!(
        (shown.focus_seconds, shown.completed_focus_count),
        (3480, 2)
    );
    let listed = catalog::list_tasks(dir.path(), &TaskFilter::default()).unwrap();
    let seconds: Vec<_> = listed.iter().map(|t| t.focus_seconds).collect();
    assert_eq!(seconds, [3480, 0, 0]);
    assert_eq!(listed[1].completed_focus_count, 0);
    assert_eq!(
        catalog::show_task(dir.path(), idle.id)
            .unwrap()
            .focus_seconds,
        0
    );

    let done = catalog::set_task_status(dir.path(), worked.id, "completed").unwrap();
    let reopened = catalog::set_task_status(dir.path(), worked.id, "pending").unwrap();
    assert_eq!(done.focus_seconds, 3480);
    assert_eq!(reopened.focus_seconds, 3480);

    // Deleting the task detaches its history instead of reattributing it.
    catalog::delete_task(dir.path(), worked.id, true).unwrap();
    let rest = catalog::list_tasks(dir.path(), &TaskFilter::default()).unwrap();
    assert!(rest.iter().all(|t| t.focus_seconds == 0));
}

#[test]
fn profiles_before_schema_four_attribute_by_task_id() {
    let dir = tempdir().unwrap();
    let db = rusqlite::Connection::open(storage::database_path(dir.path())).unwrap();
    db.execute_batch(
        "CREATE TABLE tasks(id INTEGER PRIMARY KEY,title TEXT NOT NULL,description TEXT NOT NULL DEFAULT '',project_id INTEGER,due_date TEXT,status TEXT NOT NULL DEFAULT 'pending',priority TEXT NOT NULL DEFAULT 'normal');
         CREATE TABLE tags(id INTEGER PRIMARY KEY,name TEXT NOT NULL);
         CREATE TABLE task_tags(task_id INTEGER NOT NULL,tag_id INTEGER NOT NULL);
         CREATE TABLE sessions(id INTEGER PRIMARY KEY,task_id INTEGER,phase TEXT NOT NULL,outcome TEXT NOT NULL,duration_ms INTEGER NOT NULL,elapsed_ms INTEGER NOT NULL,started_at_ms INTEGER NOT NULL,ended_at_ms INTEGER NOT NULL);
         INSERT INTO tasks(title) VALUES('old');
         INSERT INTO sessions(task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES (1,'focus','completed',1500000,1500000,0,0),(1,'focus','finished_early',1500000,480000,0,0),(1,'focus','canceled',1500000,600000,0,0);
         PRAGMA user_version=3;",
    )
    .unwrap();
    drop(db);
    let task = catalog::show_task(dir.path(), 1).unwrap();
    assert_eq!((task.focus_seconds, task.completed_focus_count), (1980, 1));
}
