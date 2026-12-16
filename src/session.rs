//! Persistent timer use cases. Reads never advance the timer.
use crate::{
    storage,
    timer::{Phase, Settings, State, TransitionError},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fmt, path::Path, time::Duration};

#[derive(Debug)]
pub struct Error(pub String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self(e.to_string())
    }
}
impl From<storage::StorageError> for Error {
    fn from(e: storage::StorageError) -> Self {
        Self(e.to_string())
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self(e.to_string())
    }
}

/// An observation of the wall clock and both Linux boot clocks, in milliseconds.
#[derive(Debug, Clone)]
pub struct Clock {
    pub wall_ms: i64,
    pub boot_ms: i64,
    pub monotonic_ms: i64,
    pub boot_id: String,
}
impl Clock {
    pub fn system() -> Result<Self, Error> {
        fn read_clock(id: libc::clockid_t) -> Result<i64, Error> {
            let mut ts = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: ts is a valid, writable timespec.
            if unsafe { libc::clock_gettime(id, &mut ts) } != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            Ok(ts
                .tv_sec
                .saturating_mul(1000)
                .saturating_add(ts.tv_nsec / 1_000_000))
        }
        Ok(Self {
            wall_ms: read_clock(libc::CLOCK_REALTIME)?,
            boot_ms: read_clock(libc::CLOCK_BOOTTIME)?,
            monotonic_ms: read_clock(libc::CLOCK_MONOTONIC)?,
            boot_id: std::fs::read_to_string("/proc/sys/kernel/random/boot_id")?
                .trim()
                .to_owned(),
        })
    }
    fn selected(&self, policy: &str) -> i64 {
        if policy == "pause" {
            self.monotonic_ms
        } else {
            self.boot_ms
        }
    }
}

const DEFAULTS: [(&str, &str); 11] = [
    ("focus_minutes", "25"),
    ("short_break_minutes", "5"),
    ("long_break_minutes", "15"),
    ("long_break_every", "4"),
    ("auto_advance", "false"),
    ("interruption", "continue"),
    ("notification", "true"),
    ("sound", "true"),
    ("bar", "true"),
    ("autostart", "false"),
    ("theme", "auto"),
];
pub fn validate_preference(key: &str, value: &str) -> Result<(), Error> {
    let valid = match key {
        "focus_minutes" | "short_break_minutes" | "long_break_minutes" => {
            value.parse::<u32>().is_ok_and(|n| (1..=1440).contains(&n))
        }
        "long_break_every" => value.parse::<u32>().is_ok_and(|n| (1..=1000).contains(&n)),
        "auto_advance" | "notification" | "sound" | "bar" | "autostart" => {
            matches!(value, "true" | "false")
        }
        "interruption" => matches!(value, "continue" | "pause"),
        "theme" => {
            matches!(value, "auto" | "builtin" | "light" | "dark")
                || (!value.is_empty() && Path::new(value).is_absolute())
        }
        _ => return Err(Error(format!("unknown preference: {key}"))),
    };
    if !valid {
        return Err(Error(format!("invalid value for {key}")));
    }
    Ok(())
}
fn preferences_db(db: &Connection) -> Result<BTreeMap<String, String>, Error> {
    let mut values: BTreeMap<String, String> = DEFAULTS
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let mut q = db.prepare("SELECT key,value FROM preferences")?;
    for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (k, v) = row?;
        values.insert(k, v);
    }
    Ok(values)
}
pub fn preferences(path: &Path) -> Result<BTreeMap<String, String>, Error> {
    if !storage::database_path(path).exists() {
        return Ok(DEFAULTS
            .into_iter()
            .map(|(k, v)| (k.into(), v.into()))
            .collect());
    }
    preferences_db(&storage::open_read_only(path)?)
}
pub fn set_preference(path: &Path, key: &str, value: Option<&str>) -> Result<(), Error> {
    if let Some(v) = value {
        validate_preference(key, v)?;
    } else if !DEFAULTS.iter().any(|(k, _)| *k == key) {
        return Err(Error(format!("unknown preference: {key}")));
    }
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(v) = value {
        tx.execute("INSERT INTO preferences(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,v])?;
    } else {
        tx.execute("DELETE FROM preferences WHERE key=?1", [key])?;
    }
    tx.commit()?;
    Ok(())
}
pub fn reset_preferences(path: &Path) -> Result<(), Error> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM preferences", [])?;
    tx.commit()?;
    Ok(())
}

pub fn update_preferences(
    path: &Path,
    original: &BTreeMap<String, String>,
    changes: &BTreeMap<String, String>,
) -> Result<(), Error> {
    for (key, value) in changes {
        validate_preference(key, value)?;
    }
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = preferences_db(&tx)?;
    if changes
        .keys()
        .any(|key| current.get(key) != original.get(key))
    {
        return Err(Error(
            "Preferences changed in another process. Reload them before editing.".into(),
        ));
    }
    for (key, value) in changes {
        tx.execute(
            "INSERT INTO preferences(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
    }
    tx.commit()?;
    Ok(())
}
fn settings(p: &BTreeMap<String, String>) -> Result<Settings, Error> {
    let n = |k: &str| -> Result<u32, Error> {
        p[k].parse()
            .map_err(|_| Error(format!("invalid stored preference: {k}")))
    };
    Settings::new(
        Duration::from_secs(u64::from(n("focus_minutes")?) * 60),
        Duration::from_secs(u64::from(n("short_break_minutes")?) * 60),
        Duration::from_secs(u64::from(n("long_break_minutes")?) * 60),
        n("long_break_every")?,
    )
    .map_err(|e| Error(e.to_string()))
}
fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Focus => "focus",
        Phase::ShortBreak => "short_break",
        Phase::LongBreak => "long_break",
    }
}
fn phase(s: &str) -> Result<Phase, Error> {
    match s {
        "focus" => Ok(Phase::Focus),
        "short_break" => Ok(Phase::ShortBreak),
        "long_break" => Ok(Phase::LongBreak),
        _ => Err(Error("invalid stored phase".into())),
    }
}
#[derive(Debug)]
struct Row {
    status: String,
    phase: Option<String>,
    duration: i64,
    remaining: i64,
    cadence: u32,
    task: Option<i64>,
    task_name: Option<String>,
    project: Option<i64>,
    project_name: Option<String>,
    started: i64,
    wall: i64,
    clock: i64,
    boot: Option<String>,
    accumulated: i64,
    policy: Option<String>,
}
fn load(db: &Connection) -> Result<Row, Error> {
    Ok(db.query_row("SELECT status,phase,coalesce(duration_ms,0),coalesce(remaining_ms,0),coalesce(cadence,1),task_id,task_name,project_id,project_name,coalesce(started_wall_ms,0),coalesce(segment_wall_ms,0),coalesce(segment_clock_ms,0),boot_id,accumulated_ms,interruption FROM timer_state WHERE singleton=1",[],|r| Ok(Row {status:r.get(0)?,phase:r.get(1)?,duration:r.get(2)?,remaining:r.get(3)?,cadence:r.get(4)?,task:r.get(5)?,task_name:r.get(6)?,project:r.get(7)?,project_name:r.get(8)?,started:r.get(9)?,wall:r.get(10)?,clock:r.get(11)?,boot:r.get(12)?,accumulated:r.get(13)?,policy:r.get(14)?}))?)
}
fn state(r: &Row) -> Result<State, Error> {
    let p = || {
        phase(
            r.phase
                .as_deref()
                .ok_or_else(|| Error("missing phase".into()))?,
        )
    };
    let dur = || Duration::from_millis(r.duration.max(0) as u64);
    let rem = || Duration::from_millis(r.remaining.max(0) as u64);
    let cadence =
        || std::num::NonZeroU32::new(r.cadence).ok_or_else(|| Error("invalid cadence".into()));
    match r.status.as_str() {
        "idle" => Ok(State::Idle),
        "waiting" => Ok(State::Waiting { phase: p()? }),
        "running" => Ok(State::Running {
            phase: p()?,
            duration: dur(),
            remaining: rem(),
            long_break_every: cadence()?,
        }),
        "paused" => Ok(State::Paused {
            phase: p()?,
            duration: dur(),
            remaining: rem(),
            long_break_every: cadence()?,
        }),
        _ => Err(Error("invalid timer status".into())),
    }
}
fn raw_elapsed(r: &Row, now: &Clock) -> i64 {
    if r.status != "running" {
        return 0;
    }
    let policy = r.policy.as_deref().unwrap_or("continue");
    let d = if r.boot.as_deref() == Some(now.boot_id.as_str()) {
        now.selected(policy).saturating_sub(r.clock)
    } else if policy == "continue" {
        now.wall_ms.saturating_sub(r.wall)
    } else {
        0
    };
    d.max(0)
}
fn elapsed(r: &Row, now: &Clock) -> i64 {
    raw_elapsed(r, now).min(r.remaining.max(0))
}
/// Focus time of the interval that is running or paused now, as `(task_id, elapsed_ms)`.
/// A pure read of `timer_state`: it never completes or advances the interval. Past its
/// duration the time is capped at the duration, which is what closing it would record.
pub(crate) fn live_focus(db: &Connection, now: &Clock) -> Result<Option<(i64, i64)>, Error> {
    let has_timer: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='timer_state')",
        [],
        |r| r.get(0),
    )?;
    if !has_timer {
        return Ok(None);
    }
    let r = load(db)?;
    Ok(match (r.status.as_str(), r.phase.as_deref(), r.task) {
        ("running" | "paused", Some("focus"), Some(task)) => Some((
            task,
            (r.accumulated + elapsed(&r, now)).clamp(0, r.duration),
        )),
        _ => None,
    })
}
fn store_state(db: &Connection, s: State, now: &Clock, policy: &str) -> Result<(), Error> {
    match s {
        State::Idle => {
            db.execute("UPDATE timer_state SET status='idle',phase=NULL,duration_ms=NULL,remaining_ms=NULL,cadence=NULL,task_id=NULL,task_name=NULL,project_id=NULL,project_name=NULL,snapshot_task_id=NULL,snapshot_project_id=NULL,started_wall_ms=NULL,segment_wall_ms=NULL,segment_clock_ms=NULL,boot_id=NULL,accumulated_ms=0,interruption=NULL WHERE singleton=1",[])?;
        }
        State::Waiting { phase } => {
            db.execute("UPDATE timer_state SET status='waiting',phase=?1,duration_ms=NULL,remaining_ms=NULL,cadence=NULL,task_id=NULL,task_name=NULL,project_id=NULL,project_name=NULL,snapshot_task_id=NULL,snapshot_project_id=NULL,started_wall_ms=NULL,segment_wall_ms=NULL,segment_clock_ms=NULL,boot_id=NULL,accumulated_ms=0,interruption=NULL WHERE singleton=1",[phase_name(phase)])?;
        }
        State::Running {
            phase,
            duration,
            remaining,
            long_break_every,
        }
        | State::Paused {
            phase,
            duration,
            remaining,
            long_break_every,
        } => {
            let status = if matches!(s, State::Running { .. }) {
                "running"
            } else {
                "paused"
            };
            db.execute("UPDATE timer_state SET status=?1,phase=?2,duration_ms=?3,remaining_ms=?4,cadence=?5,segment_wall_ms=?6,segment_clock_ms=?7,boot_id=?8,interruption=?9 WHERE singleton=1",params![status,phase_name(phase),duration.as_millis() as i64,remaining.as_millis() as i64,long_break_every.get(),now.wall_ms,now.selected(policy),now.boot_id,policy])?;
        }
    }
    Ok(())
}
fn segment(db: &Connection, r: &Row, now: &Clock, ms: i64) -> Result<(), Error> {
    if ms > 0 {
        let end = now.wall_ms.max(r.started);
        db.execute(
            "INSERT INTO timer_segments(started_at_ms,ended_at_ms) VALUES(?1,?2)",
            params![end.saturating_sub(ms), end],
        )?;
        db.execute(
            "UPDATE timer_state SET accumulated_ms=accumulated_ms+?1 WHERE singleton=1",
            [ms],
        )?;
    }
    Ok(())
}
fn replace_task_snapshot(db: &Connection, task: Option<i64>) -> Result<(), Error> {
    let info = if let Some(id) = task {
        let row = db.query_row("SELECT t.title,t.project_id,p.name,t.status FROM tasks t LEFT JOIN projects p ON p.id=t.project_id WHERE t.id=?1", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, String>(3)?))).optional()?.ok_or_else(|| Error("task does not exist".into()))?;
        if row.3 == "completed" {
            return Err(Error(
                "task is completed; reopen it before assigning it".into(),
            ));
        }
        Some((row.0, row.1, row.2))
    } else {
        None
    };
    db.execute("DELETE FROM timer_tags", [])?;
    if let Some(id) = task {
        db.execute("INSERT INTO timer_tags(id,name) SELECT tags.id,tags.name FROM tags JOIN task_tags ON tags.id=task_tags.tag_id WHERE task_tags.task_id=?1", [id])?;
    }
    let (name, project, project_name) =
        info.map_or((None, None, None), |(n, p, pn)| (Some(n), p, pn));
    db.execute("UPDATE timer_state SET task_id=?1,task_name=?2,project_id=?3,project_name=?4,snapshot_task_id=?1,snapshot_project_id=?3 WHERE singleton=1", params![task,name,project,project_name])?;
    Ok(())
}
fn already_active(phase: Phase, status: &str) -> Error {
    Error(if phase == Phase::Focus {
        let resume = if status == "paused" {
            "`timer resume` to continue it, "
        } else {
            ""
        };
        format!(
            "A timer is already {status}; use {resume}`timer switch --task-id N` to move the remaining time to another task, `timer finish` to end the focus early, or `timer cancel`."
        )
    } else {
        format!("A break is already {status}; use `timer skip` to end it or `timer cancel`.")
    })
}
fn begin(db: &Connection, now: &Clock, task: Option<i64>) -> Result<(), Error> {
    let r = load(db)?;
    let p = preferences_db(db)?;
    let s = state(&r)?;
    let next = match s {
        State::Idle => Phase::Focus,
        State::Waiting { phase } => phase,
        State::Running { phase, .. } => return Err(already_active(phase, "running")),
        State::Paused { phase, .. } => return Err(already_active(phase, "paused")),
    };
    if next != Phase::Focus && task.is_some() {
        return Err(Error("a task can only be assigned to focus".into()));
    }
    let t = s
        .start(next, &settings(&p)?)
        .map_err(|e| Error(e.to_string()))?;
    db.execute("DELETE FROM timer_segments", [])?;
    replace_task_snapshot(db, task)?;
    db.execute(
        "UPDATE timer_state SET started_wall_ms=?1,accumulated_ms=0 WHERE singleton=1",
        [now.wall_ms],
    )?;
    store_state(db, t.state, now, &p["interruption"])
}
fn finish(
    db: &Connection,
    r: &Row,
    now: &Clock,
    outcome: &str,
    elapsed_ms: i64,
) -> Result<(), Error> {
    segment(db, r, now, elapsed_ms)?;
    let total = (r.accumulated + elapsed_ms).min(r.duration);
    db.execute("INSERT INTO sessions(task_id,project_id,task_name,project_name,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![r.task,r.project,r.task_name,r.project_name,r.phase,outcome,r.duration,total,r.started,now.wall_ms.max(r.started)])?;
    let id = db.last_insert_rowid();
    db.execute("UPDATE sessions SET snapshot_task_id=(SELECT snapshot_task_id FROM timer_state), snapshot_project_id=(SELECT snapshot_project_id FROM timer_state) WHERE id=?1", [id])?;
    db.execute(
        "INSERT INTO session_tags(session_id,id,name) SELECT ?1,id,name FROM timer_tags",
        [id],
    )?;
    db.execute("DELETE FROM timer_tags", [])?;
    db.execute("INSERT INTO session_segments(session_id,started_at_ms,ended_at_ms) SELECT ?1,started_at_ms,ended_at_ms FROM timer_segments",[id])?;
    db.execute("DELETE FROM timer_segments", [])?;
    if outcome == "completed" {
        let p = preferences_db(db)?;
        for (key, channel) in [("notification", "desktop"), ("sound", "sound")] {
            if p[key] == "true" {
                db.execute(
                    "INSERT INTO notifications(session_id,channel) VALUES(?1,?2)",
                    params![id, channel],
                )?;
            }
        }
    }
    Ok(())
}
fn complete_if_due(db: &Connection, now: &Clock) -> Result<bool, Error> {
    let r = load(db)?;
    if r.status != "running" {
        return Ok(false);
    }
    let ms = elapsed(&r, now);
    if ms < r.remaining {
        return Ok(false);
    }
    let count: i64 = db.query_row(
        "SELECT count(*) FROM sessions WHERE phase='focus' AND outcome='completed'",
        [],
        |r| r.get(0),
    )?;
    let t = state(&r)?
        .complete(Duration::from_millis(ms as u64), count as u64)
        .map_err(|e| Error(e.to_string()))?;
    let mut end = now.clone();
    end.wall_ms = end
        .wall_ms
        .saturating_sub(raw_elapsed(&r, now).saturating_sub(ms));
    finish(db, &r, &end, "completed", ms)?;
    store_state(db, t.state, now, "continue")?;
    if preferences_db(db)?["auto_advance"] == "true" {
        begin(db, now, None)?;
    }
    Ok(true)
}
fn recover_paused_on_reboot(db: &Connection, now: &Clock) -> Result<(), Error> {
    let r = load(db)?;
    if r.status == "running"
        && r.policy.as_deref() == Some("pause")
        && r.boot.as_deref() != Some(now.boot_id.as_str())
    {
        let t = state(&r)?
            .pause(Duration::ZERO)
            .map_err(|e| Error(e.to_string()))?;
        store_state(db, t.state, now, "pause")?;
    }
    Ok(())
}
#[derive(Debug, Clone)]
pub struct Notification {
    pub id: i64,
    pub session_id: i64,
    pub channel: String,
    pub attempts: u32,
    pub delivered: bool,
    pub last_error: Option<String>,
}
pub fn tick(path: &Path, now: &Clock) -> Result<Vec<Notification>, Error> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    complete_if_due(&tx, now)?;
    recover_paused_on_reboot(&tx, now)?;
    let r = load(&tx)?;
    if r.status == "running"
        && (r.boot.as_deref() != Some(now.boot_id.as_str())
            || (r.policy.as_deref() == Some("pause") && elapsed(&r, now) >= 15_000))
    {
        let ms = elapsed(&r, now);
        segment(&tx, &r, now, ms)?;
        tx.execute("UPDATE timer_state SET remaining_ms=remaining_ms-?1,segment_wall_ms=?2,segment_clock_ms=?3,boot_id=?4 WHERE singleton=1",params![ms,now.wall_ms,now.selected(r.policy.as_deref().unwrap_or("continue")),now.boot_id])?;
    }
    let events = {
        let mut q=tx.prepare("SELECT id,session_id,channel,attempts,delivered,last_error FROM notifications WHERE delivered=0 AND attempts<3 ORDER BY id")?;
        let rows = q.query_map([], |r| {
            Ok(Notification {
                id: r.get(0)?,
                session_id: r.get(1)?,
                channel: r.get(2)?,
                attempts: r.get(3)?,
                delivered: r.get(4)?,
                last_error: r.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    tx.commit()?;
    Ok(events)
}
/// List durable notification outcomes, including exhausted failures.
pub fn notifications(path: &Path) -> Result<Vec<Notification>, Error> {
    if !storage::database_path(path).exists() {
        return Ok(Vec::new());
    }
    let db = storage::open_read_only(path)?;
    let mut q = db.prepare(
        "SELECT id,session_id,channel,attempts,delivered,last_error FROM notifications ORDER BY id",
    )?;
    let rows = q.query_map([], |r| {
        Ok(Notification {
            id: r.get(0)?,
            session_id: r.get(1)?,
            channel: r.get(2)?,
            attempts: r.get(3)?,
            delivered: r.get(4)?,
            last_error: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
pub fn settle_notification(
    path: &Path,
    id: i64,
    success: bool,
    error: Option<&str>,
) -> Result<(), Error> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let n=tx.execute("UPDATE notifications SET attempts=attempts+1,delivered=?2,last_error=?3 WHERE id=?1 AND delivered=0 AND attempts<3",params![id,success,error])?;
    if n == 0 {
        return Err(Error("notification is missing or already settled".into()));
    }
    tx.commit()?;
    Ok(())
}
pub fn next_wakeup(path: &Path, now: &Clock) -> Result<Option<Duration>, Error> {
    if !storage::database_path(path).exists() {
        return Ok(None);
    }
    let db = storage::open_read_only(path)?;
    let r = load(&db)?;
    if r.status != "running" {
        return Ok(None);
    }
    if r.boot.as_deref() != Some(now.boot_id.as_str()) {
        return Ok(Some(Duration::ZERO));
    }
    let left = (r.remaining - elapsed(&r, now)).max(0) as u64;
    Ok(Some(Duration::from_millis(
        if r.policy.as_deref() == Some("pause") {
            left.min(15_000_u64.saturating_sub(elapsed(&r, now) as u64))
        } else {
            left
        },
    )))
}
pub fn status(path: &Path, now: &Clock) -> Result<Value, Error> {
    if !storage::database_path(path).exists() {
        return Ok(
            json!({"status":"idle","phase":null,"remaining_seconds":0,"duration_seconds":0,"task_id":null,"task_name":null,"task_estimate":null,"task_completed_focus":null,"bar_enabled":true}),
        );
    }
    let db = storage::open_read_only(path)?;
    let r = load(&db)?;
    let left = (r.remaining - elapsed(&r, now)).max(0);
    let bar_enabled: bool = db.query_row(
        "SELECT COALESCE((SELECT value FROM preferences WHERE key='bar'),'true') = 'true'",
        [],
        |row| row.get(0),
    )?;
    let projected_status = if r.status == "running"
        && r.policy.as_deref() == Some("pause")
        && r.boot.as_deref() != Some(now.boot_id.as_str())
    {
        "paused"
    } else {
        &r.status
    };
    let mut progress: Option<(Option<u32>, u32)> = None;
    if let Some(task_id) = r.task {
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version >= 5 {
            progress = db
                .query_row(
                    "SELECT estimate,(SELECT count(*) FROM sessions
                 WHERE snapshot_task_id=t.id AND phase='focus' AND outcome='completed')
                 FROM tasks t WHERE id=?1",
                    [task_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
        }
    }
    Ok(
        json!({"status":projected_status,"phase":r.phase,"remaining_seconds":(left+999)/1000,"duration_seconds":r.duration/1000,"task_id":r.task,"task_name":r.task_name,
            "task_estimate":progress.and_then(|(estimate, _)| estimate),
            "task_completed_focus":progress.map(|(_, count)| count),
            "bar_enabled":bar_enabled}),
    )
}

pub(crate) fn export_progress(
    db: &Connection,
    now: &Clock,
) -> Result<(i64, Option<(i64, i64)>), Error> {
    let timer = load(db)?;
    let progress = elapsed(&timer, now)
        .min(timer.remaining.saturating_sub(1))
        .max(0);
    let end = now.wall_ms.max(timer.started);
    Ok((
        progress,
        (progress > 0).then_some((end.saturating_sub(progress), end)),
    ))
}
pub fn command(path: &Path, cmd: &str, task: Option<i64>, now: &Clock) -> Result<Value, Error> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if complete_if_due(&tx, now)? {
        tx.commit()?;
        return Err(Error(
            "timer_conflict: previous interval completed; requested command was not applied".into(),
        ));
    }
    recover_paused_on_reboot(&tx, now)?;
    let r = load(&tx)?;
    let s = state(&r)?;
    let policy = r.policy.as_deref().unwrap_or("continue");
    match cmd {
        "start" => begin(&tx, now, task)?,
        "pause" => {
            let ms = elapsed(&r, now);
            let t = s
                .pause(Duration::from_millis(ms as u64))
                .map_err(|e| Error(e.to_string()))?;
            segment(&tx, &r, now, ms)?;
            store_state(&tx, t.state, now, policy)?;
        }
        "resume" => {
            let t = s.resume().map_err(|e| Error(e.to_string()))?;
            store_state(&tx, t.state, now, policy)?;
        }
        "cancel" | "skip" | "finish" => {
            let ms = elapsed(&r, now);
            let (t, outcome) = match cmd {
                "cancel" => (s.cancel(), "canceled"),
                "skip" => (s.skip(), "skipped"),
                _ => (
                    s.finish_early(Duration::from_millis(ms as u64)),
                    "finished_early",
                ),
            };
            let t = t.map_err(|e| Error(e.to_string()))?;
            finish(&tx, &r, now, outcome, ms)?;
            store_state(&tx, t.state, now, policy)?;
        }
        _ => return Err(Error("unknown timer command".into())),
    }
    tx.commit()?;
    status(path, now)
}

/// Replaces the task of the whole running or paused focus.
pub fn assign_task(path: &Path, task: Option<i64>, now: &Clock) -> Result<Value, Error> {
    retarget(path, task, now, false)
}

/// Moves the rest of a running or paused focus to `task`. The time already
/// worked closes as a `finished_early` focus on its current task and the
/// remaining time continues on the same clock as a new focus for `task`. With
/// nothing worked yet it equals [`assign_task`].
pub fn switch(path: &Path, task: i64, now: &Clock) -> Result<Value, Error> {
    retarget(path, Some(task), now, true)
}

fn retarget(path: &Path, task: Option<i64>, now: &Clock, split: bool) -> Result<Value, Error> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if complete_if_due(&tx, now)? {
        tx.commit()?;
        return Err(Error(
            "timer_conflict: previous interval completed; requested command was not applied".into(),
        ));
    }
    recover_paused_on_reboot(&tx, now)?;
    let r = load(&tx)?;
    if !matches!(r.status.as_str(), "running" | "paused") || r.phase.as_deref() != Some("focus") {
        return Err(Error(
            if split {
                "the remaining time can only be moved during a running or paused focus"
            } else {
                "a task can only be assigned to a running or paused focus"
            }
            .into(),
        ));
    }
    let ms = elapsed(&r, now);
    let continuation = if split {
        match state(&r)?.split_focus(Duration::from_millis(ms as u64)) {
            Ok(transition) => Some(transition),
            Err(TransitionError::NothingElapsed) => None,
            Err(error) => return Err(Error(error.to_string())),
        }
    } else {
        None
    };
    if let Some(transition) = continuation {
        // The error paths below drop the transaction, which rolls back the
        // closed half together with the continuation.
        finish(&tx, &r, now, "finished_early", ms)?;
        replace_task_snapshot(&tx, task)?;
        tx.execute(
            "UPDATE timer_state SET started_wall_ms=?1,accumulated_ms=0 WHERE singleton=1",
            [now.wall_ms],
        )?;
        store_state(
            &tx,
            transition.state,
            now,
            r.policy.as_deref().unwrap_or("continue"),
        )?;
    } else {
        replace_task_snapshot(&tx, task)?;
    }
    tx.commit()?;
    status(path, now)
}

#[derive(Debug, Default, Clone)]
pub struct HistoryFilter {
    pub task_id: Option<i64>,
    pub project_id: Option<i64>,
    pub phase: Option<String>,
    pub outcome: Option<String>,
}
pub fn history(path: &Path, filter: &HistoryFilter, id: Option<i64>) -> Result<Vec<Value>, Error> {
    if !storage::database_path(path).exists() {
        return Ok(Vec::new());
    }
    let db = storage::open_read_only(path)?;
    let mut q=db.prepare("SELECT id,task_id,project_id,task_name,project_name,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms FROM sessions WHERE (?1 IS NULL OR task_id=?1) AND (?2 IS NULL OR project_id=?2) AND (?3 IS NULL OR phase=?3) AND (?4 IS NULL OR outcome=?4) AND (?5 IS NULL OR id=?5) ORDER BY id DESC")?;
    let values=q.query_map(params![filter.task_id,filter.project_id,filter.phase,filter.outcome,id],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"task_id":r.get::<_,Option<i64>>(1)?,"project_id":r.get::<_,Option<i64>>(2)?,"task_name":r.get::<_,Option<String>>(3)?,"project_name":r.get::<_,Option<String>>(4)?,"phase":r.get::<_,String>(5)?,"outcome":r.get::<_,String>(6)?,"duration_seconds":r.get::<_,i64>(7)?/1000,"elapsed_seconds":r.get::<_,i64>(8)?/1000,"started_at_ms":r.get::<_,i64>(9)?,"ended_at_ms":r.get::<_,i64>(10)?})))?.collect::<Result<Vec<_>,_>>()?;
    Ok(values)
}
struct PeriodBounds {
    start: chrono::NaiveDate,
    end: chrono::NaiveDate,
    from: i64,
    to: i64,
}

fn period_bounds(period: &str, date: chrono::NaiveDate) -> Result<PeriodBounds, Error> {
    use chrono::{Datelike, Duration as Days, Local, TimeZone};
    let start = match period {
        "day" => date,
        "week" => date
            .checked_sub_signed(Days::days(i64::from(date.weekday().num_days_from_monday())))
            .ok_or_else(|| Error("date out of range".into()))?,
        "month" => date
            .with_day(1)
            .ok_or_else(|| Error("date out of range".into()))?,
        _ => return Err(Error("unknown statistics period".into())),
    };
    let end = match period {
        "day" => start.checked_add_signed(Days::days(1)),
        "week" => start.checked_add_signed(Days::days(7)),
        _ => {
            if start.month() == 12 {
                chrono::NaiveDate::from_ymd_opt(start.year() + 1, 1, 1)
            } else {
                chrono::NaiveDate::from_ymd_opt(start.year(), start.month() + 1, 1)
            }
        }
    }
    .ok_or_else(|| Error("date out of range".into()))?;
    let boundary = |d: chrono::NaiveDate| -> Result<i64, Error> {
        let midnight = d
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| Error("invalid date".into()))?;
        for minute in 0..=2880 {
            let Some(time) = midnight.checked_add_signed(Days::minutes(minute)) else {
                break;
            };
            if let Some(time) = Local.from_local_datetime(&time).earliest() {
                return Ok(time.timestamp_millis());
            }
        }
        Err(Error("No local time exists near this date.".into()))
    };
    Ok(PeriodBounds {
        start,
        end,
        from: boundary(start)?,
        to: boundary(end)?,
    })
}

/// Metrics count completions on their local end date and attribute focus time by segment.
pub fn metrics(
    path: &Path,
    period: &str,
    date: chrono::NaiveDate,
    filter: &HistoryFilter,
) -> Result<Value, Error> {
    let PeriodBounds {
        start,
        end,
        from,
        to,
    } = period_bounds(period, date)?;
    if !storage::database_path(path).exists() {
        return Ok(
            json!({"period":period,"start_date":start.to_string(),"end_date_exclusive":end.to_string(),"completed_focus":0,"completed_breaks":0,"focus_seconds":0,"outcomes":{"completed":0,"canceled":0,"skipped":0,"finished_early":0},"by_task":[],"by_project":[],"by_tag":[]}),
        );
    }
    let db = storage::open_read_only(path)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let (task_filter, project_filter) = if version >= 4 {
        ("snapshot_task_id", "snapshot_project_id")
    } else {
        ("task_id", "project_id")
    };
    let ids = if version >= 4 {
        "snapshot_task_id,task_name,snapshot_project_id,project_name"
    } else {
        "task_id,task_name,project_id,project_name"
    };
    let sql = format!(
        "SELECT id,phase,outcome,ended_at_ms,{ids}
         FROM sessions WHERE (?1 IS NULL OR {task_filter}=?1) AND (?2 IS NULL OR {project_filter}=?2)
         AND (?3 IS NULL OR phase=?3) AND (?4 IS NULL OR outcome=?4)
         AND (ended_at_ms >= ?5 AND ended_at_ms < ?6 OR
              EXISTS (SELECT 1 FROM session_segments
                      WHERE session_id=sessions.id AND ended_at_ms>?5 AND started_at_ms<?6))"
    );
    let mut q = db.prepare(&sql)?;
    let rows = q.query_map(
        params![
            filter.task_id,
            filter.project_id,
            filter.phase,
            filter.outcome,
            from,
            to
        ],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<i64>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<i64>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        },
    )?;
    let mut breakdown_by_task = BTreeMap::new();
    let mut breakdown_by_project = BTreeMap::new();
    let mut breakdown_by_tag = BTreeMap::new();
    let mut segments = db.prepare_cached(
        "SELECT started_at_ms,ended_at_ms FROM session_segments WHERE session_id=?1 AND ended_at_ms>?2 AND started_at_ms<?3",
    )?;
    let (mut completed, mut canceled, mut skipped, mut finished_early, mut focus, mut millis) =
        (0, 0, 0, 0, 0, 0_i64);
    for row in rows {
        let (id, phase, outcome, ended, task, task_name, project, project_name) = row?;
        let finished_in_period = (from..to).contains(&ended);
        if finished_in_period {
            match outcome.as_str() {
                "completed" => {
                    completed += 1;
                    if phase == "focus" {
                        focus += 1;
                    }
                }
                "canceled" => canceled += 1,
                "skipped" => skipped += 1,
                "finished_early" => finished_early += 1,
                _ => {}
            }
        }
        if phase == "focus" && matches!(outcome.as_str(), "completed" | "finished_early") {
            let counts_as_pomodoro = u64::from(finished_in_period && outcome == "completed");
            let mut time_in_period = 0_i64;
            for pair in segments.query_map(params![id, from, to], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })? {
                let (a, b) = pair?;
                time_in_period += (b.min(to) - a.max(from)).max(0);
            }
            millis += time_in_period;
            let tags = if version >= 4 {
                let mut query = db.prepare_cached(
                    "SELECT id,name FROM session_tags WHERE session_id=?1 ORDER BY id",
                )?;
                query
                    .query_map([id], |r| {
                        Ok((Some(r.get::<_, i64>(0)?), Some(r.get::<_, String>(1)?)))
                    })?
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                Vec::new()
            };
            for key in if tags.is_empty() {
                vec![(None, None)]
            } else {
                tags
            } {
                let entry = breakdown_by_tag.entry(key).or_insert((0_u64, 0_i64));
                entry.0 += counts_as_pomodoro;
                entry.1 += time_in_period;
            }
            for (groups, key, name) in [
                (&mut breakdown_by_task, task, task_name),
                (&mut breakdown_by_project, project, project_name),
            ] {
                let entry = groups.entry((key, name)).or_insert((0, 0_i64));
                entry.0 += counts_as_pomodoro;
                entry.1 += time_in_period;
            }
        }
    }
    let breakdown = |groups: BTreeMap<_, _>| {
        groups.into_iter().map(|((id, name), (count, duration))| {
            json!({"id":id,"name":name,"completed_focus":count,"focus_seconds":duration/1000})
        }).collect::<Vec<_>>()
    };
    Ok(
        json!({"period":period,"start_date":start.to_string(),"end_date_exclusive":end.to_string(),"completed_focus":focus,"completed_breaks":completed-focus,"focus_seconds":millis/1000,"outcomes":{"completed":completed,"canceled":canceled,"skipped":skipped,"finished_early":finished_early},"by_task":breakdown(breakdown_by_task),"by_project":breakdown(breakdown_by_project),"by_tag":breakdown(breakdown_by_tag)}),
    )
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct EstimateTotals {
    pub tasks: usize,
    pub estimated: i64,
    pub actual: i64,
    /// Seconds spent in completed and early-finished focus.
    pub worked_seconds: i64,
}

impl EstimateTotals {
    pub fn delta(self) -> i64 {
        self.actual - self.estimated
    }

    pub fn percent(self) -> f64 {
        self.delta() as f64 * 100.0 / self.estimated.max(1) as f64
    }

    fn add(&mut self, task: &TaskEstimate) {
        self.tasks += 1;
        self.estimated += task.estimated;
        self.actual += task.actual;
        self.worked_seconds += task.worked_seconds;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TaskEstimate {
    pub id: i64,
    pub title: String,
    pub estimated: i64,
    pub actual: i64,
    /// Seconds spent in completed and early-finished focus.
    pub worked_seconds: i64,
}

impl TaskEstimate {
    pub fn delta(&self) -> i64 {
        self.actual - self.estimated
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EstimateGroup {
    pub name: Option<String>,
    #[serde(flatten)]
    pub totals: EstimateTotals,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct EstimateReport {
    pub total: EstimateTotals,
    pub by_project: Vec<EstimateGroup>,
    pub by_tag: Vec<EstimateGroup>,
    pub by_task: Vec<TaskEstimate>,
}

/// Compare current estimates with all completed focus for tasks completed in the period.
/// Legacy tasks with no recorded completion date cannot be assigned to a period.
pub fn estimate_metrics(
    path: &Path,
    period: &str,
    date: chrono::NaiveDate,
    task_id: Option<i64>,
    project_id: Option<i64>,
) -> Result<EstimateReport, Error> {
    let PeriodBounds { from, to, .. } = period_bounds(period, date)?;
    let mut report = EstimateReport::default();
    if !storage::database_path(path).exists() {
        return Ok(report);
    }
    let mut db = storage::open_read_only(path)?;
    let tx = db.transaction()?;
    let version: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version < 5 {
        return Ok(report);
    }
    let mut query = tx.prepare(
        "SELECT t.id,t.title,t.estimate,p.name,(
             SELECT count(*) FROM sessions
             WHERE snapshot_task_id=t.id AND phase='focus' AND outcome='completed'
         ),(
             SELECT coalesce(sum(elapsed_ms),0)/1000 FROM sessions
             WHERE snapshot_task_id=t.id AND phase='focus' AND outcome IN ('completed','finished_early')
         ) FROM tasks t LEFT JOIN projects p ON p.id=t.project_id
         WHERE t.status='completed' AND t.estimate IS NOT NULL
           AND t.completed_at_ms>=?1 AND t.completed_at_ms<?2
           AND (?3 IS NULL OR t.id=?3) AND (?4 IS NULL OR t.project_id=?4)",
    )?;
    let rows = query.query_map(params![from, to, task_id, project_id], |r| {
        Ok((
            TaskEstimate {
                id: r.get(0)?,
                title: r.get(1)?,
                estimated: r.get(2)?,
                actual: r.get(4)?,
                worked_seconds: r.get(5)?,
            },
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut tags =
        tx.prepare("SELECT tags.name FROM task_tags JOIN tags ON tag_id=tags.id WHERE task_id=?1")?;
    let mut by_project = BTreeMap::<Option<String>, EstimateTotals>::new();
    let mut by_tag = BTreeMap::<Option<String>, EstimateTotals>::new();
    for row in rows {
        let (task, project) = row?;
        report.total.add(&task);
        by_project.entry(project).or_default().add(&task);
        let mut assigned = tags.query([task.id])?;
        if let Some(tag) = assigned.next()? {
            by_tag.entry(tag.get(0)?).or_default().add(&task);
            while let Some(tag) = assigned.next()? {
                by_tag.entry(tag.get(0)?).or_default().add(&task);
            }
        } else {
            by_tag.entry(None).or_default().add(&task);
        }
        report.by_task.push(task);
    }
    report
        .by_task
        .sort_by_key(|t| (std::cmp::Reverse(t.delta().abs()), t.id));
    let groups = |values: BTreeMap<_, _>| {
        values
            .into_iter()
            .map(|(name, totals)| EstimateGroup { name, totals })
            .collect()
    };
    report.by_project = groups(by_project);
    report.by_tag = groups(by_tag);
    Ok(report)
}
