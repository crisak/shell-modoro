//! Worked time of a task includes the focus that is running or paused now.
use chrono::{Local, TimeZone};
use rusqlite::Connection;
use shell_modoro::{
    catalog::{self, Task, TaskFilter, TaskInput},
    session::{self, Clock},
    storage,
};
use std::path::Path;

struct Profile {
    dir: tempfile::TempDir,
    noon: i64,
}

impl Profile {
    fn new() -> Self {
        let noon = Local
            .with_ymd_and_hms(2026, 6, 15, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        Self {
            dir: tempfile::tempdir().unwrap(),
            noon,
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// The injected clock `seconds` after the start of the scenario.
    fn at(&self, seconds: i64) -> Clock {
        let offset = seconds * 1000;
        Clock {
            wall_ms: self.noon + offset,
            boot_ms: 1_000 + offset,
            monotonic_ms: 1_000 + offset,
            boot_id: "boot".into(),
        }
    }

    fn task(&self, title: &str) -> i64 {
        catalog::add_task(
            self.path(),
            TaskInput {
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    fn command(&self, command: &str, task: Option<i64>, minutes: i64) {
        session::command(self.path(), command, task, &self.at(minutes * 60)).unwrap();
    }

    /// Starts and cancels the break proposed after a focus closed, leaving the timer idle.
    fn skip_break(&self, minutes: i64) {
        self.command("start", None, minutes);
        self.command("cancel", None, minutes);
    }

    fn show(&self, id: i64, seconds: i64) -> Task {
        catalog::show_task_at(self.path(), id, &self.at(seconds)).unwrap()
    }

    /// `(worked seconds, completed focus)` of a task, from `show` and from `list`.
    fn worked(&self, id: i64, seconds: i64) -> (i64, i64) {
        let shown = self.show(id, seconds);
        let listed = catalog::list_tasks_at(self.path(), &TaskFilter::default(), &self.at(seconds))
            .unwrap()
            .into_iter()
            .find(|task| task.id == id)
            .unwrap();
        assert_eq!(shown, listed, "show and list agree");
        (shown.focus_seconds, shown.completed_focus_count)
    }

    /// Every row of the timer and of the history, to prove a read wrote nothing.
    fn dump(&self) -> Vec<String> {
        let db = storage::open_writable(self.path()).unwrap();
        ["timer_state", "sessions", "timer_segments", "notifications"]
            .into_iter()
            .map(|table| {
                let mut q = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
                let width = q.column_count();
                let rows: Vec<String> = q
                    .query_map([], |r| {
                        (0..width)
                            .map(|i| {
                                r.get::<_, rusqlite::types::Value>(i)
                                    .map(|v| format!("{v:?}"))
                            })
                            .collect::<rusqlite::Result<Vec<_>>>()
                            .map(|cells| cells.join("|"))
                    })
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap();
                format!("{table}:{}", rows.join(";"))
            })
            .collect()
    }
}

#[test]
fn running_focus_adds_its_elapsed_time_without_a_pomodoro() {
    let p = Profile::new();
    let (task, other) = (p.task("write"), p.task("other"));
    p.command("start", Some(task), 0);

    assert_eq!(p.worked(task, 0), (0, 0));
    assert_eq!(p.worked(task, 70), (70, 0));
    assert_eq!(p.worked(task, 600), (600, 0));
    assert_eq!(p.worked(other, 600), (0, 0));
}

#[test]
fn paused_focus_has_no_open_segment() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0);
    p.command("pause", None, 2);

    assert_eq!(p.worked(task, 120), (120, 0));
    assert_eq!(p.worked(task, 3600), (120, 0));

    p.command("resume", None, 10);
    assert_eq!(p.worked(task, 10 * 60 + 30), (150, 0));
}

#[test]
fn breaks_waiting_idle_and_taskless_focus_add_nothing() {
    let p = Profile::new();
    let task = p.task("write");
    assert_eq!(p.worked(task, 0), (0, 0));

    // A focus without a task belongs to no task.
    p.command("start", None, 0);
    assert_eq!(p.worked(task, 300), (0, 0));
    p.command("cancel", None, 5);

    // The break proposed after a finished focus is not worked time.
    p.command("start", Some(task), 6);
    p.command("finish", None, 8);
    assert_eq!(p.worked(task, 8 * 60), (120, 0));
    p.command("start", None, 9);
    assert_eq!(p.worked(task, 9 * 60 + 90), (120, 0));
    p.command("cancel", None, 11);
    assert_eq!(p.worked(task, 11 * 60), (120, 0));
}

#[test]
fn reads_never_advance_the_timer_even_when_the_interval_is_due() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0);
    let before = p.dump();

    for minutes in [1, 10, 25, 26, 90] {
        for _ in 0..3 {
            let seconds = minutes * 60;
            let expected = seconds.min(1500);
            assert_eq!(p.worked(task, seconds), (expected, 0), "at {minutes}m");
            session::status(p.path(), &p.at(seconds)).unwrap();
        }
    }
    assert_eq!(p.dump(), before, "timer_state and sessions are untouched");
    assert!(p.dump()[1].ends_with(':'), "no session was created");
}

#[test]
fn a_due_interval_counts_once_after_it_completes() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0);

    assert_eq!(
        p.worked(task, 30 * 60),
        (1500, 0),
        "capped while not closed"
    );
    session::tick(p.path(), &p.at(30 * 60)).unwrap();
    assert_eq!(
        p.worked(task, 30 * 60),
        (1500, 1),
        "counted once from history"
    );
    assert_eq!(p.worked(task, 3 * 3600), (1500, 1));
}

#[test]
fn closing_a_focus_counts_it_once() {
    let p = Profile::new();
    let task = p.task("write");

    // finish
    p.command("start", Some(task), 0);
    assert_eq!(p.worked(task, 600), (600, 0));
    p.command("finish", None, 10);
    assert_eq!(p.worked(task, 600), (600, 0));
    p.skip_break(10);

    // switch
    let other = p.task("other");
    p.command("start", Some(task), 11);
    assert_eq!(p.worked(task, 14 * 60), (600 + 180, 0));
    session::switch(p.path(), other, &p.at(14 * 60)).unwrap();
    assert_eq!(
        p.worked(task, 14 * 60),
        (780, 0),
        "closed row, no live part"
    );
    assert_eq!(p.worked(other, 14 * 60), (0, 0));
    assert_eq!(
        p.worked(other, 15 * 60),
        (60, 0),
        "live part is the new task's"
    );
    assert_eq!(p.worked(task, 15 * 60), (780, 0));

    // The moved remainder (22 minutes) completes on the new task, once.
    session::tick(p.path(), &p.at(40 * 60)).unwrap();
    assert_eq!(p.worked(other, 40 * 60), (22 * 60, 1));
    assert_eq!(p.worked(task, 40 * 60), (780, 0));
}

#[test]
fn canceling_and_skipping_a_focus_drop_its_live_time() {
    let p = Profile::new();
    let task = p.task("write");
    for (command, start) in [("cancel", 0), ("skip", 20)] {
        p.command("start", Some(task), start);
        assert_eq!(p.worked(task, (start + 7) * 60), (420, 0));
        p.command(command, None, start + 7);
        assert_eq!(p.worked(task, (start + 7) * 60), (0, 0));
        p.skip_break(start + 8);
    }
}

#[test]
fn completing_the_task_keeps_the_running_time_visible() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0);
    assert_eq!(
        catalog::set_task_status(p.path(), task, "completed")
            .unwrap()
            .status,
        "completed"
    );
    let done = p.show(task, 5 * 60);
    assert_eq!(
        (done.status.as_str(), done.focus_seconds),
        ("completed", 300)
    );
}

#[test]
fn profiles_with_a_timer_but_before_schema_four_still_work() {
    let dir = tempfile::tempdir().unwrap();
    let db = Connection::open(storage::database_path(dir.path())).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE projects(id INTEGER PRIMARY KEY AUTOINCREMENT CHECK(id>0),name TEXT NOT NULL UNIQUE COLLATE BINARY);
         {} {}
         INSERT INTO tasks(title) VALUES('old');
         INSERT INTO sessions(task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES (1,'focus','finished_early',1500000,480000,0,0);
         UPDATE timer_state SET status='running',phase='focus',duration_ms=1500000,remaining_ms=1500000,cadence=4,task_id=1,started_wall_ms=0,segment_wall_ms=0,segment_clock_ms=1000,boot_id='boot',accumulated_ms=60000;
         PRAGMA user_version=3;",
        include_str!("../src/migrations/002-catalog.sql"),
        include_str!("../src/migrations/003-timer.sql"),
    ))
    .unwrap();
    drop(db);

    let at = |seconds: i64| Clock {
        wall_ms: seconds * 1000,
        boot_ms: 1_000 + seconds * 1000,
        monotonic_ms: 1_000 + seconds * 1000,
        boot_id: "boot".into(),
    };
    let task = catalog::show_task_at(dir.path(), 1, &at(30)).unwrap();
    assert_eq!(
        (task.focus_seconds, task.completed_focus_count),
        (480 + 60 + 30, 0)
    );
    let listed = catalog::list_tasks_at(dir.path(), &TaskFilter::default(), &at(30)).unwrap();
    assert_eq!(listed, vec![task]);
}

#[test]
fn reading_does_not_migrate_an_older_profile() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0);
    let db = storage::open_writable(p.path()).unwrap();
    db.execute_batch("DROP INDEX sessions_worked_focus_task; PRAGMA user_version=5;")
        .unwrap();
    drop(db);

    assert_eq!(p.worked(task, 90), (90, 0));
    let db = Connection::open(storage::database_path(p.path())).unwrap();
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    let index: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='sessions_worked_focus_task')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!((version, index), (5, false));
}
