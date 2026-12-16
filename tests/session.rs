use shell_modoro::{
    session::{self, Clock, HistoryFilter},
    storage,
};
use std::{
    sync::{Arc, Barrier},
    thread,
};
fn clock(wall: i64, boot: i64, mono: i64, id: &str) -> Clock {
    Clock {
        wall_ms: wall,
        boot_ms: boot,
        monotonic_ms: mono,
        boot_id: id.into(),
    }
}

#[test]
fn estimate_report_counts_all_focus_for_tasks_completed_in_the_period() {
    use chrono::{Local, TimeZone};
    use shell_modoro::catalog::{self, TaskInput};

    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    let noon = Local
        .with_ymd_and_hms(2026, 6, 15, 12, 0, 0)
        .single()
        .unwrap();
    let start = clock(noon.timestamp_millis(), 1000, 1000, "a");
    let end = clock(start.wall_ms + 61_000, 62_000, 62_000, "a");
    let task = catalog::add_task(
        profile,
        TaskInput {
            title: "Plan".into(),
            new_project: Some("Project".into()),
            new_tags: vec!["First".into(), "Second".into()],
            estimate: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    session::set_preference(profile, "focus_minutes", Some("1")).unwrap();
    session::command(profile, "start", Some(task.id), &start).unwrap();
    assert_eq!(
        session::status(profile, &start).unwrap()["task_estimate"],
        2
    );
    session::tick(profile, &end).unwrap();
    let day = noon.date_naive().succ_opt().unwrap();
    let completed = catalog::set_task_status(profile, task.id, "completed").unwrap();
    assert!(completed.completed_at_ms.is_some());
    storage::open_writable(profile)
        .unwrap()
        .execute(
            "UPDATE tasks SET completed_at_ms=?1 WHERE id=?2",
            (end.wall_ms + 86_400_000, task.id),
        )
        .unwrap();
    let report = session::estimate_metrics(profile, "day", day, None, None).unwrap();
    assert_eq!(
        (
            report.total.tasks,
            report.total.actual,
            report.total.estimated
        ),
        (1, 1, 2)
    );
    assert_eq!((report.total.delta(), report.total.percent()), (-1, -50.0));
    assert_eq!(report.by_project[0].name.as_deref(), Some("Project"));
    assert_eq!(report.by_tag.len(), 2);
    assert!(report.by_tag.iter().all(|tag| tag.totals.actual == 1));
    assert_eq!(report.by_task[0].id, task.id);
    assert_eq!(
        session::estimate_metrics(profile, "day", noon.date_naive(), None, None)
            .unwrap()
            .total
            .tasks,
        0
    );
    catalog::set_task_status(profile, task.id, "pending").unwrap();
    assert_eq!(
        session::estimate_metrics(profile, "day", day, None, None)
            .unwrap()
            .total
            .tasks,
        0
    );
}
#[test]
fn reads_do_not_initialize_or_complete() {
    let dir = tempfile::tempdir().unwrap();
    let t = clock(1_000_000, 1000, 1000, "a");
    assert_eq!(session::status(dir.path(), &t).unwrap()["status"], "idle");
    assert!(!storage::database_path(dir.path()).exists());
    session::set_preference(dir.path(), "focus_minutes", Some("1")).unwrap();
    session::command(dir.path(), "start", None, &t).unwrap();
    let later = clock(1_070_000, 71_000, 71_000, "a");
    assert_eq!(
        session::status(dir.path(), &later).unwrap()["remaining_seconds"],
        0
    );
    assert!(
        session::history(dir.path(), &HistoryFilter::default(), None)
            .unwrap()
            .is_empty()
    );
    let events = session::tick(dir.path(), &later).unwrap();
    assert_eq!(events.len(), 2);
    let h = session::history(dir.path(), &HistoryFilter::default(), None).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0]["ended_at_ms"], 1_060_000);
    assert_eq!(
        session::status(dir.path(), &later).unwrap()["status"],
        "waiting"
    );
}
#[test]
fn snapshots_and_recovery_complete_once_under_race() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().to_owned();
    let start = clock(1_000_000, 1_000, 1_000, "a");
    session::set_preference(&p, "focus_minutes", Some("1")).unwrap();
    session::set_preference(&p, "auto_advance", Some("true")).unwrap();
    session::command(&p, "start", None, &start).unwrap();
    session::set_preference(&p, "focus_minutes", Some("2")).unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let mut threads = vec![];
    for _ in 0..2 {
        let p = p.clone();
        let b = barrier.clone();
        threads.push(thread::spawn(move || {
            b.wait();
            session::tick(&p, &clock(1_600_000, 601_000, 601_000, "a")).unwrap()
        }));
    }
    barrier.wait();
    for t in threads {
        t.join().unwrap();
    }
    let h = session::history(&p, &HistoryFilter::default(), None).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!(h[0]["duration_seconds"], 60);
    let s = session::status(&p, &clock(1_600_000, 601_000, 601_000, "a")).unwrap();
    assert_eq!(s["phase"], "short_break");
    assert_eq!(s["remaining_seconds"], 300);
}
#[test]
fn interruption_policy_handles_suspend_restart_and_reboot() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let start = clock(1_000_000, 1000, 1000, "a");
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::set_preference(p, "interruption", Some("pause")).unwrap();
    session::command(p, "start", None, &start).unwrap();
    let suspend = clock(1_040_000, 41_000, 11_000, "a");
    assert_eq!(
        session::status(p, &suspend).unwrap()["remaining_seconds"],
        50
    );
    let checkpoint = clock(1_045_000, 46_000, 16_000, "a");
    session::tick(p, &checkpoint).unwrap();
    let reboot = clock(1_100_000, 500, 500, "b");
    assert_eq!(session::status(p, &reboot).unwrap()["status"], "paused");
    session::tick(p, &reboot).unwrap();
    assert_eq!(
        session::status(p, &clock(1_105_000, 5500, 5500, "b")).unwrap()["status"],
        "paused"
    );
    assert_eq!(
        session::status(p, &reboot).unwrap()["remaining_seconds"],
        45
    );
    session::command(p, "resume", None, &clock(1_200_000, 100500, 100500, "b")).unwrap();
    assert_eq!(
        session::status(p, &clock(1_200_001, 100501, 100501, "b")).unwrap()["remaining_seconds"],
        45
    );
}
#[test]
fn eligibility_history_deletion_and_notification_settlement() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute("INSERT INTO projects(name) VALUES('work')", [])
        .unwrap();
    db.execute("INSERT INTO tasks(title,project_id,status) VALUES('one',1,'pending'),('done',1,'completed')",[]).unwrap();
    drop(db);
    let t = clock(1_000_000, 1000, 1000, "a");
    assert!(session::command(p, "start", Some(2), &t).is_err());
    assert!(session::command(p, "start", Some(999), &t).is_err());
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", Some(1), &t).unwrap();
    let now = clock(1_060_000, 61000, 61000, "a");
    let events = session::tick(p, &now).unwrap();
    session::settle_notification(p, events[0].id, true, None).unwrap();
    session::settle_notification(p, events[1].id, false, Some("failure")).unwrap();
    let pending = session::tick(p, &now).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].attempts, 1);
    let db = storage::open_writable(p).unwrap();
    db.execute("DELETE FROM tasks", []).unwrap();
    db.execute("DELETE FROM projects", []).unwrap();
    drop(db);
    let h = session::history(p, &HistoryFilter::default(), None).unwrap();
    assert!(h[0]["task_id"].is_null());
    assert_eq!(h[0]["task_name"], "one");
    assert_eq!(h[0]["project_name"], "work");
}
#[test]
fn metrics_split_local_midnight_and_filter_outcomes() {
    use chrono::{Local, TimeZone};
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let midnight = Local
        .with_ymd_and_hms(2026, 2, 4, 0, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let start = clock(midnight - 30_000, 1_000, 1_000, "a");
    let end = clock(midnight + 30_000, 61_000, 61_000, "a");
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", None, &start).unwrap();
    session::tick(p, &end).unwrap();
    let prev = chrono::NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
    let next = chrono::NaiveDate::from_ymd_opt(2026, 2, 4).unwrap();
    let a = session::metrics(p, "day", prev, &HistoryFilter::default()).unwrap();
    let b = session::metrics(p, "day", next, &HistoryFilter::default()).unwrap();
    assert_eq!(a["focus_seconds"], 30);
    assert_eq!(a["completed_focus"], 0);
    assert_eq!(b["focus_seconds"], 30);
    assert_eq!(b["completed_focus"], 1);
    let week = session::metrics(p, "week", next, &HistoryFilter::default()).unwrap();
    assert_eq!(week["start_date"], "2026-02-02");
    assert_eq!(week["focus_seconds"], 60);
    let month = session::metrics(p, "month", next, &HistoryFilter::default()).unwrap();
    assert_eq!(month["focus_seconds"], 60);
    let excluded = HistoryFilter {
        outcome: Some("skipped".into()),
        ..Default::default()
    };
    assert_eq!(
        session::metrics(p, "month", next, &excluded).unwrap()["focus_seconds"],
        0
    );
}
#[test]
fn overdue_command_commits_recovery_and_new_boot_reanchors() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let a = clock(1_000_000, 10_000, 10_000, "a");
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", None, &a).unwrap();
    let b = clock(990_000, 1_000, 1_000, "b");
    session::tick(p, &b).unwrap();
    assert_eq!(
        session::status(p, &clock(991_000, 2_000, 2_000, "b")).unwrap()["remaining_seconds"],
        59
    );
    let later = clock(1_060_000, 71_000, 71_000, "b");
    assert!(
        session::command(p, "pause", None, &later)
            .unwrap_err()
            .to_string()
            .contains("timer_conflict")
    );
    assert_eq!(session::status(p, &later).unwrap()["status"], "waiting");
    assert_eq!(
        session::history(p, &HistoryFilter::default(), None)
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn migration_preserves_existing_projects_and_rejects_future_versions() {
    let dir = tempfile::tempdir().unwrap();
    let path = storage::database_path(dir.path());
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE projects(id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),name TEXT NOT NULL UNIQUE COLLATE BINARY); INSERT INTO projects(name) VALUES('existing'); PRAGMA user_version=1;").unwrap();
    drop(db);
    let db = storage::open_writable(dir.path()).unwrap();
    let name: String = db
        .query_row("SELECT name FROM projects WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "existing");
    let v: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, storage::SCHEMA_VERSION);
    db.pragma_update(None, "user_version", storage::SCHEMA_VERSION + 1)
        .unwrap();
    drop(db);
    assert!(matches!(
        storage::open_writable(dir.path()),
        Err(storage::StorageError::UnsupportedSchema(v)) if v == storage::SCHEMA_VERSION + 1
    ));
    let db = rusqlite::Connection::open(path).unwrap();
    let v: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, storage::SCHEMA_VERSION + 1);
}
#[test]
fn concurrent_starts_allow_exactly_one_active_interval() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().to_owned();
    storage::open_writable(&p).unwrap();
    let barrier = Arc::new(Barrier::new(3));
    let mut workers = Vec::new();
    for _ in 0..2 {
        let p = p.clone();
        let barrier = barrier.clone();
        workers.push(thread::spawn(move || {
            barrier.wait();
            session::command(&p, "start", None, &clock(1_000_000, 1000, 1000, "a")).is_ok()
        }));
    }
    barrier.wait();
    let succeeded = workers
        .into_iter()
        .map(|t| t.join().unwrap())
        .filter(|ok| *ok)
        .count();
    assert_eq!(succeeded, 1);
    assert_eq!(
        session::status(&p, &clock(1_000_000, 1000, 1000, "a")).unwrap()["status"],
        "running"
    );
}

#[test]
fn backwards_wall_clock_never_ends_session_before_start() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let start = clock(1_000_000, 1000, 1000, "a");
    session::command(p, "start", None, &start).unwrap();
    session::command(p, "cancel", None, &clock(900_000, 2000, 2000, "a")).unwrap();
    let h = session::history(p, &HistoryFilter::default(), None).unwrap();
    assert!(h[0]["ended_at_ms"].as_i64().unwrap() >= h[0]["started_at_ms"].as_i64().unwrap());
}

#[test]
fn breakdowns_preserve_start_snapshots_after_catalog_deletion() {
    use chrono::{Local, TimeZone};
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute_batch("INSERT INTO projects(name) VALUES('Project'); INSERT INTO tasks(title,project_id) VALUES('Task',1); INSERT INTO tags(name) VALUES('First'),('Second'); INSERT INTO task_tags(task_id,tag_id) VALUES(1,1),(1,2);").unwrap();
    drop(db);
    let midnight = Local
        .with_ymd_and_hms(2026, 2, 4, 0, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis();
    let start = clock(midnight - 30_000, 1000, 1000, "a");
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", Some(1), &start).unwrap();
    let db = storage::open_writable(p).unwrap();
    db.execute_batch("UPDATE tasks SET title='Changed'; UPDATE tags SET name='Changed' WHERE id=1; DELETE FROM tasks; DELETE FROM projects; DELETE FROM tags;").unwrap();
    drop(db);
    assert_eq!(session::status(p, &start).unwrap()["task_name"], "Task");
    session::tick(p, &clock(midnight + 30_000, 61_000, 61_000, "a")).unwrap();
    let date = chrono::NaiveDate::from_ymd_opt(2026, 2, 3).unwrap();
    let a = session::metrics(p, "day", date, &HistoryFilter::default()).unwrap();
    assert_eq!(
        a["by_project"][0],
        serde_json::json!({"id":1,"name":"Project","completed_focus":0,"focus_seconds":30})
    );
    assert_eq!(
        a["by_tag"],
        serde_json::json!([{"id":1,"name":"First","completed_focus":0,"focus_seconds":30},{"id":2,"name":"Second","completed_focus":0,"focus_seconds":30}])
    );
    let filter = HistoryFilter {
        project_id: Some(1),
        ..Default::default()
    };
    let b = session::metrics(p, "day", date.succ_opt().unwrap(), &filter).unwrap();
    assert_eq!(b["focus_seconds"], 30);
    assert_eq!(b["by_tag"][0]["completed_focus"], 1);
}

#[test]
fn waiting_timer_clears_snapshot_ids() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute_batch("INSERT INTO projects(name) VALUES('project'); INSERT INTO tasks(title,project_id) VALUES('task',1);").unwrap();
    drop(db);
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", Some(1), &clock(1_000_000, 1000, 1000, "a")).unwrap();
    session::tick(p, &clock(1_060_000, 61_000, 61_000, "a")).unwrap();
    let db = storage::open_read_only(p).unwrap();
    let state: (String, Option<i64>, Option<i64>) = db
        .query_row(
            "SELECT status,snapshot_task_id,snapshot_project_id FROM timer_state",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, ("waiting".to_string(), None, None));
}

#[test]
fn assignment_replaces_snapshots_without_changing_elapsed_or_history() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute_batch("INSERT INTO projects(name) VALUES('First'),('Second'); INSERT INTO tasks(title,project_id) VALUES('One',1),('Two',2); INSERT INTO tags(name) VALUES('Alpha'),('Beta'); INSERT INTO task_tags(task_id,tag_id) VALUES(1,1),(2,2);").unwrap();
    drop(db);
    let at = |seconds: i64| {
        clock(
            1_000_000 + seconds * 1000,
            1000 + seconds * 1000,
            1000 + seconds * 1000,
            "a",
        )
    };
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    session::command(p, "start", Some(1), &at(0)).unwrap();
    session::command(p, "cancel", None, &at(5)).unwrap();
    let previous = session::history(p, &HistoryFilter::default(), None).unwrap();
    session::command(p, "start", None, &at(10)).unwrap();
    assert_eq!(
        session::assign_task(p, Some(1), &at(20)).unwrap()["remaining_seconds"],
        50
    );
    session::command(p, "pause", None, &at(25)).unwrap();
    assert_eq!(
        session::assign_task(p, Some(2), &at(30)).unwrap()["remaining_seconds"],
        45
    );
    session::assign_task(p, None, &at(31)).unwrap();
    session::assign_task(p, Some(2), &at(32)).unwrap();
    session::command(p, "resume", None, &at(35)).unwrap();
    session::command(p, "cancel", None, &at(40)).unwrap();
    let history = session::history(p, &HistoryFilter::default(), None).unwrap();
    let current = history.iter().find(|h| h["task_id"] == 2).unwrap();
    assert_eq!(current["elapsed_seconds"], 20);
    assert_eq!(current["project_name"], "Second");
    assert!(history.contains(&previous[0]));
    let db = storage::open_read_only(p).unwrap();
    let tags: Vec<String> = db
        .prepare("SELECT name FROM session_tags WHERE session_id=?1")
        .unwrap()
        .query_map([current["id"].as_i64().unwrap()], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(tags, vec!["Beta"]);
}

#[test]
fn assignment_rejects_invalid_targets_and_reconciles_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute_batch(
        "INSERT INTO tasks(title,status) VALUES('Open','pending'),('Done','completed');",
    )
    .unwrap();
    drop(db);
    let at = |seconds: i64| {
        clock(
            1_000_000 + seconds * 1000,
            1000 + seconds * 1000,
            1000 + seconds * 1000,
            "a",
        )
    };
    session::set_preference(p, "focus_minutes", Some("1")).unwrap();
    assert!(session::assign_task(p, Some(1), &at(0)).is_err());
    session::command(p, "start", Some(1), &at(0)).unwrap();
    assert!(session::assign_task(p, Some(999), &at(1)).is_err());
    assert!(
        session::assign_task(p, Some(2), &at(1))
            .unwrap_err()
            .to_string()
            .contains("reopen")
    );
    let db = storage::open_writable(p).unwrap();
    db.execute("UPDATE tasks SET status='completed' WHERE id=1", [])
        .unwrap();
    drop(db);
    assert!(
        session::assign_task(p, Some(1), &at(2))
            .unwrap_err()
            .to_string()
            .contains("reopen")
    );
    assert!(
        session::assign_task(p, None, &at(60))
            .unwrap_err()
            .to_string()
            .contains("timer_conflict")
    );
    let history = session::history(p, &HistoryFilter::default(), None).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["task_id"], 1);
    assert_eq!(history[0]["elapsed_seconds"], 60);
    session::command(p, "start", None, &at(61)).unwrap();
    assert!(session::assign_task(p, None, &at(62)).is_err());
}

#[test]
fn assignment_reconciles_reboot_before_replacing_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let db = storage::open_writable(p).unwrap();
    db.execute("INSERT INTO tasks(title) VALUES('Task')", [])
        .unwrap();
    drop(db);
    session::set_preference(p, "interruption", Some("pause")).unwrap();
    session::command(p, "start", None, &clock(1_000_000, 1000, 1000, "a")).unwrap();
    let state = session::assign_task(p, Some(1), &clock(1_010_000, 1000, 1000, "b")).unwrap();
    assert_eq!(state["status"], "paused");
    assert_eq!(state["task_id"], 1);
    assert_eq!(state["remaining_seconds"], 1500);
}
