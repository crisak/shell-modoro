use std::path::Path;
use std::process::Command;

use serde_json::Value;
use shell_modoro::{backup, catalog, session};

#[test]
fn replacement_round_trip_and_failed_import_preserve_data() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    let snapshot = root.path().join("backup.json");
    let bad = root.path().join("bad.json");
    let input = |title: &str| catalog::TaskInput {
        title: title.to_owned(),
        ..Default::default()
    };
    catalog::add_task(&source, input("Copied")).unwrap();
    catalog::add_task(&destination, input("Original")).unwrap();
    session::set_preference(&source, "sound", Some("false")).unwrap();
    backup::export(&source, &snapshot, false).unwrap();
    assert!(backup::export(&source, &snapshot, false).is_err());
    let mut json: Value = serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
    json["tasks"][0]["project_id"] = serde_json::json!(917);
    std::fs::write(&bad, json.to_string()).unwrap();
    assert!(backup::import(&destination, &bad).is_err());
    assert_eq!(tasks(&destination), ["Original"]);
    let recovery = backup::import(&destination, &snapshot).unwrap();
    assert_eq!(tasks(&destination), ["Copied"]);
    assert_eq!(
        session::preferences(&destination).unwrap()["sound"],
        "false"
    );
    backup::import(&destination, &recovery).unwrap();
    assert_eq!(tasks(&destination), ["Original"]);
}

fn tasks(profile: &Path) -> Vec<String> {
    catalog::list_tasks(profile, &Default::default())
        .unwrap()
        .into_iter()
        .map(|task| task.title)
        .collect()
}

#[test]
fn running_backup_imports_paused_and_replacement_rejects_live_timer() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("live");
    let destination = root.path().join("restored");
    let snapshot = root.path().join("backup.json");
    let now = session::Clock::system().unwrap();
    session::command(&source, "start", None, &now).unwrap();
    backup::export(&source, &snapshot, false).unwrap();
    assert!(backup::import(&source, &snapshot).is_err());
    backup::import(&destination, &snapshot).unwrap();
    assert_eq!(
        session::status(&destination, &now).unwrap()["status"],
        "paused"
    );
}

#[test]
fn detached_worker_remains_available_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    struct Stop<'a>(&'a Path);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            let _ = run(self.0, &["daemon", "stop"]);
        }
    }
    let _stop = Stop(profile);
    assert_eq!(run(profile, &["daemon", "status"])["running"], false);
    assert_eq!(run(profile, &["timer", "start"])["status"], "running");
    assert_eq!(run(profile, &["daemon", "status"])["running"], true);
    assert_eq!(run(profile, &["daemon", "start"])["running"], true);
    assert_eq!(run(profile, &["daemon", "stop"])["running"], false);
    assert_eq!(run(profile, &["timer", "status"])["status"], "running");
}

fn run(profile: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
        .arg("--data-dir")
        .arg(profile)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"].clone()
}

#[test]
fn paused_tag_snapshots_survive_backup_and_legacy_import() {
    use shell_modoro::storage;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let restored = root.path().join("restored");
    let file = root.path().join("backup.json");
    let legacy = root.path().join("legacy.json");
    let db = storage::open_writable(&source).unwrap();
    db.execute_batch("INSERT INTO tasks(title) VALUES('Task'); INSERT INTO tags(name) VALUES('Tag'); INSERT INTO task_tags VALUES(1,1);").unwrap();
    drop(db);
    let start = session::Clock::system().unwrap();
    session::command(&source, "start", Some(1), &start).unwrap();
    session::command(&source, "pause", None, &start).unwrap();
    backup::export(&source, &file, false).unwrap();
    backup::import(&restored, &file).unwrap();
    let db = storage::open_read_only(&restored).unwrap();
    assert_eq!(
        db.query_row("SELECT name FROM timer_tags WHERE id=1", [], |r| r
            .get::<_, String>(0))
            .unwrap(),
        "Tag"
    );
    drop(db);
    assert_eq!(
        session::status(&restored, &start).unwrap()["task_name"],
        "Task"
    );
    let mut data: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let object = data.as_object_mut().unwrap();
    object.remove("session_tags");
    object.remove("timer_tags");
    for table in ["sessions", "timer_state"] {
        for row in object[table].as_array_mut().unwrap() {
            row.as_object_mut().unwrap().remove("snapshot_task_id");
            row.as_object_mut().unwrap().remove("snapshot_project_id");
        }
    }
    std::fs::write(&legacy, data.to_string()).unwrap();
    backup::import(&root.path().join("legacy"), &legacy).unwrap();
}

#[test]
fn version_three_read_only_metrics_and_export_do_not_migrate() {
    use shell_modoro::storage;
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("v3");
    std::fs::create_dir(&profile).unwrap();
    let db = rusqlite::Connection::open(storage::database_path(&profile)).unwrap();
    db.execute_batch("CREATE TABLE projects (id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),name TEXT NOT NULL UNIQUE COLLATE BINARY);").unwrap();
    db.execute_batch(include_str!("../src/migrations/002-catalog.sql"))
        .unwrap();
    db.execute_batch(include_str!("../src/migrations/003-timer.sql"))
        .unwrap();
    db.execute_batch("INSERT INTO sessions(phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES('focus','completed',60000,60000,1000,61000); INSERT INTO session_segments(session_id,started_at_ms,ended_at_ms) VALUES(1,1000,61000); PRAGMA user_version=3;").unwrap();
    drop(db);
    let date = chrono::DateTime::from_timestamp_millis(61000)
        .unwrap()
        .with_timezone(&chrono::Local)
        .date_naive();
    let metrics = session::metrics(&profile, "day", date, &Default::default()).unwrap();
    assert_eq!(metrics["by_tag"][0]["id"], Value::Null);
    assert_eq!(metrics["by_tag"][0]["focus_seconds"], 60);
    backup::export(&profile, &root.path().join("v3.json"), false).unwrap();
    assert_eq!(storage::schema_version(&profile).unwrap(), 3);
    backup::import(&root.path().join("imported"), &root.path().join("v3.json")).unwrap();
    assert_eq!(storage::schema_version(&profile).unwrap(), 3);
    storage::open_writable(&profile).unwrap();
    assert_eq!(storage::schema_version(&profile).unwrap(), 6);
}

#[test]
fn stats_breakdown_option_preserves_json_and_default_text() {
    let root = tempfile::tempdir().unwrap();
    let json = run(root.path(), &["stats", "week", "--by", "tag"]);
    assert_eq!(json["by_tag"], serde_json::json!([]));
    assert_eq!(json["by_project"], serde_json::json!([]));
    let invoke = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .arg("--data-dir")
            .arg(root.path())
            .args(args)
            .output()
            .unwrap()
    };
    let default = invoke(&["stats", "week"]);
    assert!(default.status.success());
    assert!(!String::from_utf8_lossy(&default.stdout).contains("by_tag"));
    let tag = invoke(&["stats", "week", "--by", "tag"]);
    assert!(tag.status.success());
    assert!(String::from_utf8_lossy(&tag.stdout).contains("No results."));
    assert!(
        !invoke(&["stats", "week", "--by", "unknown"])
            .status
            .success()
    );
}

#[test]
fn import_preserves_deleted_snapshot_id_floors_and_clears_inactive_snapshots() {
    use shell_modoro::storage;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("dest");
    let backup_file = root.path().join("snapshot.json");
    let db = storage::open_writable(&source).unwrap();
    db.execute_batch("INSERT INTO projects(id,name) VALUES(100,'old project'); INSERT INTO tasks(id,title,project_id) VALUES(200,'old task',100); INSERT INTO tags(id,name) VALUES(300,'old tag'); INSERT INTO task_tags VALUES(200,300);").unwrap();
    drop(db);
    let now = session::Clock::system().unwrap();
    session::command(&source, "start", Some(200), &now).unwrap();
    session::command(&source, "cancel", None, &now).unwrap();
    let db = storage::open_read_only(&source).unwrap();
    let snapshots: (Option<i64>, Option<i64>) = db
        .query_row(
            "SELECT snapshot_task_id,snapshot_project_id FROM timer_state",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(snapshots, (None, None));
    drop(db);
    let db = storage::open_writable(&source).unwrap();
    db.execute_batch("DELETE FROM tasks; DELETE FROM projects; DELETE FROM tags;")
        .unwrap();
    drop(db);
    backup::export(&source, &backup_file, false).unwrap();
    backup::import(&dest, &backup_file).unwrap();
    let db = storage::open_writable(&dest).unwrap();
    db.execute_batch("INSERT INTO projects(name) VALUES('new project'); INSERT INTO tasks(title) VALUES('new task'); INSERT INTO tags(name) VALUES('new tag');").unwrap();
    for (table, floor) in [("projects", 100), ("tasks", 200), ("tags", 300)] {
        let id: i64 = db
            .query_row(&format!("SELECT id FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert!(id > floor, "{table} reused snapshot id {id}");
    }
}

#[test]
fn import_reserves_paused_snapshots_and_keeps_higher_destination_sequences() {
    use shell_modoro::storage;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("dest");
    let file = root.path().join("snapshot.json");
    let db = storage::open_writable(&source).unwrap();
    db.execute_batch("INSERT INTO projects(id,name) VALUES(100,'project'); INSERT INTO tasks(id,title,project_id) VALUES(200,'task',100); INSERT INTO tags(id,name) VALUES(300,'tag'); INSERT INTO task_tags VALUES(200,300);").unwrap();
    drop(db);
    let now = session::Clock::system().unwrap();
    session::command(&source, "start", Some(200), &now).unwrap();
    session::command(&source, "pause", None, &now).unwrap();
    let db = storage::open_writable(&source).unwrap();
    db.execute_batch("DELETE FROM tasks; DELETE FROM projects; DELETE FROM tags;")
        .unwrap();
    drop(db);
    backup::export(&source, &file, false).unwrap();
    let db = storage::open_writable(&dest).unwrap();
    db.execute_batch("INSERT INTO tasks(id,title) VALUES(900,'deleted'); DELETE FROM tasks;")
        .unwrap();
    drop(db);
    backup::import(&dest, &file).unwrap();
    let db = storage::open_writable(&dest).unwrap();
    db.execute_batch("INSERT INTO projects(name) VALUES('new project'); INSERT INTO tasks(title) VALUES('new task'); INSERT INTO tags(name) VALUES('new tag');").unwrap();
    for (table, floor) in [("projects", 100), ("tasks", 900), ("tags", 300)] {
        let id: i64 = db
            .query_row(&format!("SELECT id FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert!(id > floor, "{table} reused id {id}");
    }
}

#[test]
fn backup_preserves_estimate_and_completion_timestamp() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("dest");
    let file = root.path().join("backup.json");
    let task = catalog::add_task(
        &source,
        catalog::TaskInput {
            title: "Task".into(),
            estimate: Some(17),
            ..Default::default()
        },
    )
    .unwrap();
    let task = catalog::set_task_status(&source, task.id, "completed").unwrap();
    backup::export(&source, &file, false).unwrap();
    backup::import(&dest, &file).unwrap();
    let restored = catalog::show_task(&dest, task.id).unwrap();
    assert_eq!(restored.estimate, Some(17));
    assert_eq!(restored.completed_at_ms, task.completed_at_ms);
}

#[test]
fn backup_round_trips_finished_early_sessions_and_rejects_unknown_outcomes() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let dest = root.path().join("dest");
    let file = root.path().join("backup.json");
    let clock = |minutes: i64| session::Clock {
        wall_ms: 1_781_524_800_000 + minutes * 60_000,
        boot_ms: 1_000 + minutes * 60_000,
        monotonic_ms: 1_000 + minutes * 60_000,
        boot_id: "boot".into(),
    };
    let add = |title: &str| {
        catalog::add_task(
            &source,
            catalog::TaskInput {
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    };
    let (first, second) = (add("first"), add("second"));
    session::command(&source, "start", Some(first), &clock(0)).unwrap();
    session::switch(&source, second, &clock(8)).unwrap();
    session::command(&source, "finish", None, &clock(10)).unwrap();

    let history = |profile: &Path| session::history(profile, &Default::default(), None).unwrap();
    let before = history(&source);
    assert_eq!(before.len(), 2);
    assert!(before.iter().all(|row| row["outcome"] == "finished_early"));
    backup::export(&source, &file, false).unwrap();
    backup::import(&dest, &file).unwrap();
    assert_eq!(history(&dest), before);
    assert_eq!(
        catalog::show_task(&dest, second)
            .unwrap()
            .completed_focus_count,
        0
    );

    let mut data: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    data["sessions"][0]["outcome"] = "bogus".into();
    let invalid = root.path().join("invalid.json");
    std::fs::write(&invalid, data.to_string()).unwrap();
    assert!(backup::import(&root.path().join("rejected"), &invalid).is_err());
}
