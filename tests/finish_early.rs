//! Finishing a focus early and moving its remaining time to another task.
use chrono::{Local, TimeZone};
use serde_json::Value;
use shell_modoro::{
    catalog::{self, TaskInput},
    session::{self, Clock, HistoryFilter},
    storage,
};
use std::path::Path;

const MINUTE: i64 = 60_000;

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

    /// The injected clock `minutes` after the start of the scenario.
    fn at(&self, minutes: i64) -> Clock {
        let offset = minutes * MINUTE;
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

    fn command(&self, command: &str, task: Option<i64>, minutes: i64) -> Result<Value, String> {
        session::command(self.path(), command, task, &self.at(minutes)).map_err(|e| e.to_string())
    }

    fn status(&self, minutes: i64) -> Value {
        session::status(self.path(), &self.at(minutes)).unwrap()
    }

    fn history(&self) -> Vec<Value> {
        session::history(self.path(), &HistoryFilter::default(), None).unwrap()
    }

    fn day(&self) -> Value {
        session::metrics(
            self.path(),
            "day",
            Local.timestamp_millis_opt(self.noon).unwrap().date_naive(),
            &HistoryFilter::default(),
        )
        .unwrap()
    }

    fn count(&self, sql: &str) -> i64 {
        storage::open_writable(self.path())
            .unwrap()
            .query_row(sql, [], |r| r.get(0))
            .unwrap()
    }
}

fn task_entry(day: &Value, id: i64) -> Value {
    day["by_task"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == id)
        .cloned()
        .unwrap()
}

#[test]
fn finish_records_elapsed_focus_as_work_without_a_pomodoro() {
    let p = Profile::new();
    let task = p.task("write");
    // A cadence of one would make a completed focus propose a long break.
    session::set_preference(p.path(), "long_break_every", Some("1")).unwrap();
    p.command("start", Some(task), 0).unwrap();

    let status = p.command("finish", None, 15).unwrap();
    assert_eq!(status["status"], "waiting");
    assert_eq!(status["phase"], "short_break");

    let history = p.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], "finished_early");
    assert_eq!(history[0]["phase"], "focus");
    assert_eq!(history[0]["task_id"], task);
    assert_eq!(history[0]["elapsed_seconds"], 900);
    assert_eq!(history[0]["duration_seconds"], 1500);

    let day = p.day();
    assert_eq!(day["focus_seconds"], 900);
    assert_eq!(day["completed_focus"], 0);
    assert_eq!(day["completed_breaks"], 0);
    assert_eq!(day["outcomes"]["finished_early"], 1);
    assert_eq!(day["outcomes"]["completed"], 0);
    let entry = task_entry(&day, task);
    assert_eq!(
        (&entry["focus_seconds"], &entry["completed_focus"]),
        (&900.into(), &0.into())
    );
    assert_eq!(day["by_project"][0]["focus_seconds"], 900);
    assert_eq!(day["by_project"][0]["completed_focus"], 0);
    assert_eq!(day["by_tag"][0]["focus_seconds"], 900);
    assert_eq!(
        catalog::show_task(p.path(), task)
            .unwrap()
            .completed_focus_count,
        0
    );
    // Neither a notification nor a sound is queued for an early finish.
    assert_eq!(p.count("SELECT count(*) FROM notifications"), 0);
    let filter = HistoryFilter {
        outcome: Some("finished_early".into()),
        ..Default::default()
    };
    assert_eq!(session::history(p.path(), &filter, None).unwrap().len(), 1);
}

#[test]
fn finish_of_a_paused_focus_keeps_the_time_worked_before_the_pause() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0).unwrap();
    p.command("pause", None, 6).unwrap();
    p.command("finish", None, 30).unwrap();
    assert_eq!(p.history()[0]["elapsed_seconds"], 360);
    assert_eq!(p.status(30)["phase"], "short_break");
}

#[test]
fn finish_without_elapsed_time_a_focus_is_rejected_and_changes_nothing() {
    let p = Profile::new();
    let task = p.task("write");
    p.command("start", Some(task), 0).unwrap();
    let before = p.status(0);
    let error = p.command("finish", None, 0).unwrap_err();
    assert!(error.contains("timer cancel"), "{error}");
    assert_eq!(p.status(0), before);
    assert!(p.history().is_empty());

    // Only a focus can finish early: not a break, not idle or waiting.
    p.command("skip", None, 1).unwrap();
    p.command("start", None, 1).unwrap();
    let before = p.status(3);
    assert!(p.command("finish", None, 3).is_err());
    assert_eq!(p.status(3), before);
    p.command("cancel", None, 3).unwrap();
    let rows = p.history().len();
    assert!(p.command("finish", None, 4).is_err());
    assert_eq!(p.history().len(), rows);
    assert_eq!(p.status(4)["status"], "idle");
}

#[test]
fn switch_splits_the_focus_and_the_continuation_completes_for_the_new_task() {
    let p = Profile::new();
    let (a, b) = (p.task("a"), p.task("b"));
    p.command("start", Some(a), 0).unwrap();

    let status = session::switch(p.path(), b, &p.at(8)).unwrap();
    assert_eq!(status["status"], "running");
    assert_eq!(status["phase"], "focus");
    assert_eq!(status["task_id"], b);
    assert_eq!(status["remaining_seconds"], 17 * 60);
    assert_eq!(status["duration_seconds"], 17 * 60);
    let history = p.history();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["outcome"], "finished_early");
    assert_eq!(history[0]["task_id"], a);
    assert_eq!(history[0]["elapsed_seconds"], 480);

    // Reads project the clock but never complete or record anything.
    let projected = p.status(20);
    assert_eq!(projected["remaining_seconds"], 5 * 60);
    assert_eq!(p.status(60)["status"], "running");
    assert_eq!(p.history().len(), 1);

    session::tick(p.path(), &p.at(25)).unwrap();
    let history = p.history();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["outcome"], "completed");
    assert_eq!(history[0]["task_id"], b);
    assert_eq!(history[0]["elapsed_seconds"], 17 * 60);
    assert_eq!(p.status(25)["status"], "waiting");

    let day = p.day();
    assert_eq!(day["focus_seconds"], 25 * 60);
    assert_eq!(day["completed_focus"], 1);
    let (first, second) = (task_entry(&day, a), task_entry(&day, b));
    assert_eq!(
        (&first["focus_seconds"], &first["completed_focus"]),
        (&480.into(), &0.into())
    );
    assert_eq!(
        (&second["focus_seconds"], &second["completed_focus"]),
        (&1020.into(), &1.into())
    );
    assert_eq!(
        catalog::show_task(p.path(), a)
            .unwrap()
            .completed_focus_count,
        0
    );
    assert_eq!(
        catalog::show_task(p.path(), b)
            .unwrap()
            .completed_focus_count,
        1
    );
}

#[test]
fn switch_keeps_a_paused_focus_paused_and_the_cadence_snapshot() {
    let p = Profile::new();
    let (a, b) = (p.task("a"), p.task("b"));
    session::set_preference(p.path(), "long_break_every", Some("1")).unwrap();
    p.command("start", Some(a), 0).unwrap();
    // Changing the preference later must not affect the running interval.
    session::set_preference(p.path(), "long_break_every", Some("4")).unwrap();
    p.command("pause", None, 8).unwrap();

    let status = session::switch(p.path(), b, &p.at(13)).unwrap();
    assert_eq!(status["status"], "paused");
    assert_eq!(status["task_id"], b);
    assert_eq!(status["remaining_seconds"], 17 * 60);
    assert_eq!(p.history()[0]["elapsed_seconds"], 480);
    assert_eq!(p.history()[0]["task_id"], a);

    p.command("resume", None, 20).unwrap();
    session::tick(p.path(), &p.at(37)).unwrap();
    let history = p.history();
    assert_eq!(history[0]["outcome"], "completed");
    assert_eq!(history[0]["task_id"], b);
    assert_eq!(history[0]["elapsed_seconds"], 17 * 60);
    // The first completed focus at cadence 1 proposes the long break.
    assert_eq!(p.status(37)["phase"], "long_break");
}

#[test]
fn switch_to_a_completed_or_missing_task_changes_nothing() {
    let p = Profile::new();
    let (a, done) = (p.task("a"), p.task("done"));
    catalog::set_task_status(p.path(), done, "completed").unwrap();
    p.command("start", Some(a), 0).unwrap();
    let before = p.status(8);
    for target in [done, 99] {
        assert!(session::switch(p.path(), target, &p.at(8)).is_err());
        assert_eq!(p.status(8), before);
        assert!(p.history().is_empty());
        assert_eq!(p.count("SELECT count(*) FROM session_segments"), 0);
        assert_eq!(p.count("SELECT count(*) FROM timer_segments"), 0);
        assert_eq!(p.count("SELECT accumulated_ms FROM timer_state"), 0);
    }
}

#[test]
fn switch_without_elapsed_time_equals_assign() {
    let p = Profile::new();
    let (a, b) = (p.task("a"), p.task("b"));
    p.command("start", Some(a), 0).unwrap();
    let status = session::switch(p.path(), b, &p.at(0)).unwrap();
    assert!(p.history().is_empty());
    assert_eq!(status["task_id"], b);
    assert_eq!(status["remaining_seconds"], 25 * 60);

    let q = Profile::new();
    let (a, b) = (q.task("a"), q.task("b"));
    q.command("start", Some(a), 0).unwrap();
    assert_eq!(
        session::assign_task(q.path(), Some(b), &q.at(0)).unwrap(),
        status
    );
}

#[test]
fn switch_works_from_a_completed_or_missing_current_task_and_rejects_non_focus() {
    let p = Profile::new();
    let (a, b) = (p.task("a"), p.task("b"));
    // No task on the focus: the closed half stays unassigned.
    p.command("start", None, 0).unwrap();
    session::switch(p.path(), a, &p.at(5)).unwrap();
    assert_eq!(p.history()[0]["task_id"], Value::Null);
    assert_eq!(p.history()[0]["elapsed_seconds"], 300);

    // The current task completed meanwhile; the time still belongs to it.
    catalog::set_task_status(p.path(), a, "completed").unwrap();
    session::switch(p.path(), b, &p.at(10)).unwrap();
    let history = p.history();
    assert_eq!(history[0]["task_id"], a);
    assert_eq!(history[0]["elapsed_seconds"], 300);
    assert_eq!(p.status(10)["task_id"], b);
    assert_eq!(p.status(10)["remaining_seconds"], 15 * 60);

    // Breaks and idle cannot switch.
    p.command("skip", None, 11).unwrap();
    p.command("start", None, 11).unwrap();
    assert!(session::switch(p.path(), a, &p.at(12)).is_err());
    p.command("cancel", None, 12).unwrap();
    let rows = p.history().len();
    assert!(session::switch(p.path(), b, &p.at(13)).is_err());
    assert_eq!(p.history().len(), rows);
}

#[test]
fn start_explains_what_to_do_while_a_timer_is_active() {
    let p = Profile::new();
    let task = p.task("a");
    p.command("start", Some(task), 0).unwrap();
    let running = p.command("start", None, 1).unwrap_err();
    assert!(running.contains("already running"), "{running}");
    for hint in [
        "`timer switch --task-id N`",
        "`timer finish`",
        "`timer cancel`",
    ] {
        assert!(running.contains(hint), "{running}");
    }
    p.command("pause", None, 2).unwrap();
    let paused = p.command("start", None, 3).unwrap_err();
    assert!(paused.contains("already paused"), "{paused}");
    assert!(paused.contains("`timer resume`"), "{paused}");

    p.command("cancel", None, 3).unwrap();
    // Waiting accepts a start, so there is nothing to explain.
    p.command("start", None, 3).unwrap();
    p.command("skip", None, 4).unwrap();
    p.command("start", None, 4).unwrap();
    let in_break = p.command("start", None, 5).unwrap_err();
    assert!(in_break.contains("break"), "{in_break}");
    assert!(in_break.contains("`timer skip`"), "{in_break}");
    assert!(!in_break.contains("switch"), "{in_break}");
}

#[test]
fn estimates_keep_pomodoro_counts_and_add_worked_time() {
    let p = Profile::new();
    let task = catalog::add_task(
        p.path(),
        TaskInput {
            title: "a".into(),
            estimate: Some(2),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    p.command("start", Some(task), 0).unwrap();
    p.command("finish", None, 15).unwrap();
    p.command("start", None, 15).unwrap();
    p.command("skip", None, 16).unwrap();
    p.command("start", Some(task), 16).unwrap();
    session::tick(p.path(), &p.at(41)).unwrap();

    catalog::set_task_status(p.path(), task, "completed").unwrap();
    storage::open_writable(p.path())
        .unwrap()
        .execute(
            "UPDATE tasks SET completed_at_ms=?1 WHERE id=?2",
            (p.noon + 60 * MINUTE, task),
        )
        .unwrap();
    let day = Local.timestamp_millis_opt(p.noon).unwrap().date_naive();
    let report = session::estimate_metrics(p.path(), "day", day, None, None).unwrap();
    assert_eq!((report.total.actual, report.total.estimated), (1, 2));
    assert_eq!(report.total.worked_seconds, 15 * 60 + 25 * 60);
    assert_eq!(report.by_task[0].worked_seconds, 40 * 60);
    assert_eq!(report.by_project[0].totals.worked_seconds, 40 * 60);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["by_task"][0]["worked_seconds"], 2400);
    assert_eq!(json["total"]["worked_seconds"], 2400);
}

#[test]
fn cli_finish_and_switch_use_the_library_use_cases() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .arg("--data-dir")
            .arg(dir.path())
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    for title in ["a", "b"] {
        run(&["task", "add", title]);
    }
    run(&["timer", "start", "--task-id", "1"]);
    let refused = run(&["timer", "start"]);
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("timer switch --task-id N")
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    let switched = run(&["timer", "switch", "--task-id", "2"]);
    assert_eq!(switched["data"]["task_id"], 2);
    assert_eq!(switched["data"]["status"], "running");
    std::thread::sleep(std::time::Duration::from_millis(50));
    let finished = run(&["timer", "finish"]);
    assert_eq!(finished["data"]["status"], "waiting");
    assert_eq!(finished["data"]["phase"], "short_break");
    let rows = run(&["history", "list", "--outcome", "finished_early"]);
    let tasks: Vec<_> = rows["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["task_id"].clone())
        .collect();
    assert_eq!(tasks, [Value::from(2), Value::from(1)]);
    assert_eq!(run(&["timer", "finish"])["error"]["code"], "timer_error");
}
