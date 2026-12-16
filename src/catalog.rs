//! Shared catalog use cases. All mutations commit atomically.
use crate::session::{self, Clock};
use crate::storage::{self, StorageError};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt, path::Path};

#[derive(Debug)]
pub enum Error {
    Storage(StorageError),
    Sql(rusqlite::Error),
    Timer(session::Error),
    Invalid(String),
    NotFound(&'static str),
    ActiveFocus,
    Confirmation,
    StaleTask,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(e) => e.fmt(f),
            Self::Sql(e) => e.fmt(f),
            Self::Timer(e) => e.fmt(f),
            Self::Invalid(s) => write!(f, "{s}"),
            Self::NotFound(s) => write!(f, "{s} not found"),
            Self::ActiveFocus => write!(f, "task has an active focus interval"),
            Self::Confirmation => write!(
                f,
                "deletion requires --yes; task associations may be removed and history may be detached"
            ),
            Self::StaleTask => write!(f, "task changed since it was loaded"),
        }
    }
}
impl std::error::Error for Error {}
impl From<StorageError> for Error {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}
impl From<session::Error> for Error {
    fn from(e: session::Error) -> Self {
        Self::Timer(e)
    }
}
impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sql(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Named {
    pub id: i64,
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Task {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub project_id: Option<i64>,
    pub tags: Vec<Named>,
    pub due_date: Option<String>,
    pub status: String,
    pub priority: String,
    pub estimate: Option<u32>,
    pub completed_at_ms: Option<i64>,
    pub completed_focus_count: i64,
    /// Elapsed seconds of logged focus intervals (completed or finished early); excludes the running interval.
    pub focus_seconds: i64,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskInput {
    pub title: String,
    pub description: String,
    pub project_id: Option<i64>,
    pub new_project: Option<String>,
    pub tag_ids: Vec<i64>,
    pub new_tags: Vec<String>,
    pub estimate: Option<u32>,
    pub due_date: Option<String>,
    pub priority: Option<String>,
}
/// Fields set to None remain unchanged; nested options allow clearing nullable fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub project_id: Option<Option<i64>>,
    pub new_project: Option<String>,
    pub tag_ids: Option<Vec<i64>>,
    pub new_tags: Vec<String>,
    pub estimate: Option<Option<u32>>,
    pub due_date: Option<Option<String>>,
    pub priority: Option<String>,
    pub status: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskFilter {
    pub text: Option<String>,
    pub status: Option<String>,
    pub project_id: Option<i64>,
    pub tag_id: Option<i64>,
    pub priority: Option<String>,
    pub due_date: Option<String>,
}
#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Project,
    Tag,
}
impl Kind {
    fn table(self) -> &'static str {
        match self {
            Self::Project => "projects",
            Self::Tag => "tags",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Tag => "tag",
        }
    }
}
fn name(value: &str) -> Result<String> {
    let s = value.trim();
    if s.is_empty() || value.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "name must be nonempty and contain no control characters".into(),
        ));
    }
    Ok(s.into())
}
fn date(s: &str) -> Result<()> {
    let b = s.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || b.iter()
            .enumerate()
            .any(|(i, c)| i != 4 && i != 7 && !c.is_ascii_digit())
    {
        return Err(Error::Invalid("date must be YYYY-MM-DD".into()));
    }
    let y: u32 = s[0..4].parse().unwrap();
    let m: u32 = s[5..7].parse().unwrap();
    let d: u32 = s[8..10].parse().unwrap();
    let leap = y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => 0,
    };
    if y == 0 || d == 0 || d > max {
        return Err(Error::Invalid("invalid calendar date".into()));
    }
    Ok(())
}
pub fn resolve_due(value: &str, today: chrono::NaiveDate) -> Result<Option<String>> {
    let value = value.trim();
    let resolved = match value {
        "" | "none" => return Ok(None),
        "today" => Some(today),
        "tomorrow" => today.checked_add_days(chrono::Days::new(1)),
        "+1w" => today.checked_add_days(chrono::Days::new(7)),
        "+1m" => today.checked_add_months(chrono::Months::new(1)),
        _ => {
            date(value)?;
            return Ok(Some(value.to_owned()));
        }
    };
    Ok(Some(
        resolved
            .ok_or_else(|| Error::Invalid("date out of range".into()))?
            .format("%Y-%m-%d")
            .to_string(),
    ))
}
fn validate_estimate(value: Option<u32>) -> Result<()> {
    if value.is_some_and(|n| !(1..=9999).contains(&n)) {
        return Err(Error::Invalid("estimate must be between 1 and 9999".into()));
    }
    Ok(())
}
fn inline_named(db: &Connection, kind: Kind, value: &str) -> Result<i64> {
    let value = name(value)?;
    db.execute(
        &format!("INSERT OR IGNORE INTO {}(name) VALUES (?1)", kind.table()),
        [&value],
    )?;
    Ok(db.query_row(
        &format!("SELECT id FROM {} WHERE name=?1", kind.table()),
        [&value],
        |r| r.get(0),
    )?)
}
fn priority(s: &str) -> Result<()> {
    if !["low", "normal", "high"].contains(&s) {
        return Err(Error::Invalid(
            "priority must be low, normal, or high".into(),
        ));
    }
    Ok(())
}
fn status(s: &str) -> Result<()> {
    if !["pending", "completed"].contains(&s) {
        return Err(Error::Invalid("status must be pending or completed".into()));
    }
    Ok(())
}
fn read(path: &Path) -> Result<Option<Connection>> {
    if !storage::database_path(path).exists() {
        return Ok(None);
    }
    Ok(Some(storage::open_read_only(path)?))
}
fn exists(db: &Connection, kind: Kind, id: i64) -> Result<()> {
    let found: bool = db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {} WHERE id=?1)", kind.table()),
        [id],
        |r| r.get(0),
    )?;
    if !found {
        return Err(Error::NotFound(kind.label()));
    }
    Ok(())
}
pub fn list_named(path: &Path, kind: Kind) -> Result<Vec<Named>> {
    let Some(db) = read(path)? else {
        return Ok(vec![]);
    };
    let mut q = db.prepare(&format!(
        "SELECT id,name FROM {} ORDER BY name COLLATE BINARY,id",
        kind.table()
    ))?;
    let rows = q.query_map([], |r| {
        Ok(Named {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
pub fn show_named(path: &Path, kind: Kind, id: i64) -> Result<Named> {
    list_named(path, kind)?
        .into_iter()
        .find(|n| n.id == id)
        .ok_or(Error::NotFound(kind.label()))
}
pub fn add_named(path: &Path, kind: Kind, value: &str) -> Result<Named> {
    let value = name(value)?;
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        &format!("INSERT INTO {}(name) VALUES (?1)", kind.table()),
        [&value],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(Named { id, name: value })
}
pub fn update_named(path: &Path, kind: Kind, id: i64, value: &str) -> Result<Named> {
    let value = name(value)?;
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    exists(&tx, kind, id)?;
    tx.execute(
        &format!("UPDATE {} SET name=?1 WHERE id=?2", kind.table()),
        params![value, id],
    )?;
    tx.commit()?;
    Ok(Named { id, name: value })
}
pub fn delete_named(path: &Path, kind: Kind, id: i64, yes: bool) -> Result<()> {
    if !yes {
        return Err(Error::Confirmation);
    }
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    exists(&tx, kind, id)?;
    tx.execute(&format!("DELETE FROM {} WHERE id=?1", kind.table()), [id])?;
    tx.commit()?;
    Ok(())
}
/// Compact duration used in text output: `45s` below a minute, `12m` below an
/// hour, then `1h 05m`. Zero stays `0m`.
pub fn compact_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let minutes = seconds / 60;
    if minutes >= 60 {
        format!("{}h {:02}m", minutes / 60, minutes % 60)
    } else if minutes == 0 && seconds > 0 {
        format!("{seconds}s")
    } else {
        format!("{minutes}m")
    }
}
/// Per task `(completed focus count, logged focus milliseconds)` from one grouped query.
/// Attribution uses the history snapshot, or the live task id before schema 4.
fn focus_totals(db: &Connection, only: Option<i64>) -> Result<HashMap<i64, (i64, i64)>> {
    let has_sessions: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='sessions')",
        [],
        |r| r.get(0),
    )?;
    if !has_sessions {
        return Ok(HashMap::new());
    }
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let column = if version >= 4 {
        "snapshot_task_id"
    } else {
        "task_id"
    };
    let mut q = db.prepare(&format!(
        "SELECT {column},SUM(outcome='completed'),SUM(elapsed_ms) FROM sessions \
         WHERE phase='focus' AND outcome IN ('completed','finished_early') \
         AND {column} IS NOT NULL AND (?1 IS NULL OR {column}=?1) GROUP BY {column}"
    ))?;
    let rows = q.query_map([only], |r| {
        Ok((r.get(0)?, (r.get(1)?, r.get::<_, i64>(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
/// The task with its closed focus history only.
fn get_task(db: &Connection, id: i64) -> Result<Task> {
    load_task(db, id, &focus_totals(db, Some(id))?)
}
/// Adds the focus running or paused now to its task. Only worked time grows: the
/// interval is not a completed pomodoro until it closes.
fn add_live_focus(
    db: &Connection,
    totals: &mut HashMap<i64, (i64, i64)>,
    now: &Clock,
) -> Result<()> {
    if let Some((task, ms)) = session::live_focus(db, now)? {
        totals.entry(task).or_default().1 += ms;
    }
    Ok(())
}
/// The task with its closed history plus the focus that is running now.
fn get_task_live(db: &Connection, id: i64, now: &Clock) -> Result<Task> {
    let mut totals = focus_totals(db, Some(id))?;
    add_live_focus(db, &mut totals, now)?;
    load_task(db, id, &totals)
}
fn load_task(db: &Connection, id: i64, totals: &HashMap<i64, (i64, i64)>) -> Result<Task> {
    let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let columns = if version >= 5 {
        "estimate,completed_at_ms"
    } else {
        "NULL,NULL"
    };
    let (completed_focus_count, focus_ms) = totals.get(&id).copied().unwrap_or((0, 0));
    let focus_seconds = focus_ms / 1000;
    let mut t=db.query_row(&format!("SELECT id,title,description,project_id,due_date,status,priority,{columns} FROM tasks WHERE id=?1"),[id],|r|Ok(Task{id:r.get(0)?,title:r.get(1)?,description:r.get(2)?,project_id:r.get(3)?,due_date:r.get(4)?,status:r.get(5)?,priority:r.get(6)?,estimate:r.get(7)?,completed_at_ms:r.get(8)?,tags:vec![],completed_focus_count,focus_seconds})).optional()?.ok_or(Error::NotFound("task"))?;
    let mut q=db.prepare("SELECT tags.id,tags.name FROM tags JOIN task_tags ON tags.id=task_tags.tag_id WHERE task_tags.task_id=?1 ORDER BY tags.name COLLATE BINARY,tags.id")?;
    t.tags = q
        .query_map([id], |r| {
            Ok(Named {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(t)
}
/// Shows a task; `focus_seconds` includes the focus running now.
pub fn show_task(path: &Path, id: i64) -> Result<Task> {
    show_task_at(path, id, &Clock::system()?)
}
/// [`show_task`] against an explicit clock. A pure read: it never advances the timer.
pub fn show_task_at(path: &Path, id: i64, now: &Clock) -> Result<Task> {
    let db = read(path)?.ok_or(Error::NotFound("task"))?;
    // One snapshot, so a focus closing meanwhile is counted once.
    let tx = db.unchecked_transaction()?;
    get_task_live(&tx, id, now)
}
/// Lists tasks; `focus_seconds` includes the focus running now.
pub fn list_tasks(path: &Path, filter: &TaskFilter) -> Result<Vec<Task>> {
    list_tasks_at(path, filter, &Clock::system()?)
}
/// [`list_tasks`] against an explicit clock. A pure read: it never advances the timer.
pub fn list_tasks_at(path: &Path, filter: &TaskFilter, now: &Clock) -> Result<Vec<Task>> {
    if let Some(s) = &filter.status {
        status(s)?
    }
    if let Some(s) = &filter.priority {
        priority(s)?
    }
    if let Some(s) = &filter.due_date {
        date(s)?
    }
    let Some(db) = read(path)? else {
        return Ok(vec![]);
    };
    let db = db.unchecked_transaction()?;
    let mut q=db.prepare("SELECT id FROM tasks WHERE (?1 IS NULL OR instr(lower(title),lower(?1))>0 OR instr(lower(description),lower(?1))>0) AND (?2 IS NULL OR status=?2) AND (?3 IS NULL OR project_id=?3) AND (?4 IS NULL OR EXISTS (SELECT 1 FROM task_tags WHERE task_id=tasks.id AND tag_id=?4)) AND (?5 IS NULL OR priority=?5) AND (?6 IS NULL OR due_date=?6) ORDER BY id")?;
    let ids = q
        .query_map(
            params![
                filter.text,
                filter.status,
                filter.project_id,
                filter.tag_id,
                filter.priority,
                filter.due_date
            ],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let mut totals = focus_totals(&db, None)?;
    add_live_focus(&db, &mut totals, now)?;
    ids.into_iter()
        .map(|id| load_task(&db, id, &totals))
        .collect()
}
fn validate_refs(db: &Connection, project: Option<i64>, tags: &[i64]) -> Result<()> {
    if let Some(id) = project {
        exists(db, Kind::Project, id)?
    }
    for id in tags {
        exists(db, Kind::Tag, *id)?
    }
    Ok(())
}
fn set_tags(db: &Connection, id: i64, tags: &[i64]) -> Result<()> {
    db.execute("DELETE FROM task_tags WHERE task_id=?1", [id])?;
    for tag in tags {
        db.execute(
            "INSERT OR IGNORE INTO task_tags(task_id,tag_id) VALUES (?1,?2)",
            params![id, tag],
        )?;
    }
    Ok(())
}
pub fn add_task(path: &Path, input: TaskInput) -> Result<Task> {
    let title = name(&input.title)?;
    let p = input.priority.as_deref().unwrap_or("normal");
    priority(p)?;
    if let Some(d) = &input.due_date {
        date(d)?
    }
    validate_estimate(input.estimate)?;
    if input.project_id.is_some() && input.new_project.is_some() {
        return Err(Error::Invalid(
            "project and new project are ambiguous".into(),
        ));
    }
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let project = match &input.new_project {
        Some(n) => Some(inline_named(&tx, Kind::Project, n)?),
        None => input.project_id,
    };
    let mut tags = input.tag_ids.clone();
    for n in &input.new_tags {
        tags.push(inline_named(&tx, Kind::Tag, n)?);
    }
    validate_refs(&tx, project, &tags)?;
    tx.execute(
        "INSERT INTO tasks(title,description,project_id,due_date,priority,estimate) VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            title,
            input.description,
            project,
            input.due_date,
            p,
            input.estimate
        ],
    )?;
    let id = tx.last_insert_rowid();
    set_tags(&tx, id, &tags)?;
    let task = get_task(&tx, id)?;
    tx.commit()?;
    Ok(task)
}
pub fn update_task(path: &Path, id: i64, update: TaskUpdate) -> Result<Task> {
    update_task_inner(path, id, update, None)
}

/// Update only if the editable task snapshot still matches, checked under the write lock.
pub fn update_task_if_unchanged(path: &Path, expected: &Task, update: TaskUpdate) -> Result<Task> {
    update_task_inner(path, expected.id, update, Some(expected))
}

fn update_task_inner(
    path: &Path,
    id: i64,
    update: TaskUpdate,
    expected: Option<&Task>,
) -> Result<Task> {
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let old = get_task(&tx, id)?;
    if let Some(expected) = expected {
        let mut snapshot = old.clone();
        snapshot.completed_focus_count = expected.completed_focus_count;
        snapshot.focus_seconds = expected.focus_seconds;
        if &snapshot != expected {
            return Err(Error::StaleTask);
        }
    }
    let title = match update.title {
        Some(s) => name(&s)?,
        None => old.title,
    };
    let description = update.description.unwrap_or(old.description);
    if update.project_id.is_some() && update.new_project.is_some() {
        return Err(Error::Invalid(
            "project and new project are ambiguous".into(),
        ));
    }
    let project = match &update.new_project {
        Some(n) => Some(inline_named(&tx, Kind::Project, n)?),
        None => update.project_id.unwrap_or(old.project_id),
    };
    let mut tags = update
        .tag_ids
        .unwrap_or_else(|| old.tags.iter().map(|t| t.id).collect());
    for n in &update.new_tags {
        tags.push(inline_named(&tx, Kind::Tag, n)?);
    }
    let estimate = update.estimate.unwrap_or(old.estimate);
    validate_estimate(estimate)?;
    let due = update.due_date.unwrap_or(old.due_date);
    let p = update.priority.unwrap_or(old.priority);
    let task_status = update.status.unwrap_or(old.status.clone());
    let completed_at = if task_status != old.status {
        if task_status == "completed" {
            Some(chrono::Utc::now().timestamp_millis())
        } else {
            None
        }
    } else {
        old.completed_at_ms
    };
    priority(&p)?;
    status(&task_status)?;
    if let Some(d) = &due {
        date(d)?
    }
    validate_refs(&tx, project, &tags)?;
    tx.execute("UPDATE tasks SET title=?1,description=?2,project_id=?3,due_date=?4,priority=?5,status=?6,estimate=?7,completed_at_ms=?8 WHERE id=?9",params![title,description,project,due,p,task_status,estimate,completed_at,id])?;
    set_tags(&tx, id, &tags)?;
    let task = get_task_live(&tx, id, &Clock::system()?)?;
    tx.commit()?;
    Ok(task)
}
pub fn set_task_status(path: &Path, id: i64, value: &str) -> Result<Task> {
    update_task(
        path,
        id,
        TaskUpdate {
            status: Some(value.into()),
            ..Default::default()
        },
    )
}
pub fn delete_task(path: &Path, id: i64, yes: bool) -> Result<()> {
    if !yes {
        return Err(Error::Confirmation);
    }
    let mut db = storage::open_writable(path)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    get_task(&tx, id)?;
    let has_table: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='timer_state')",
        [],
        |r| r.get(0),
    )?;
    if has_table {
        let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM timer_state WHERE task_id=?1 AND status IN ('running','paused'))",[id],|r|r.get(0))?;
        if active {
            return Err(Error::ActiveFocus);
        }
    }
    tx.execute("DELETE FROM tasks WHERE id=?1", [id])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_grouped_query_covers_every_task() {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "user_version", 5).unwrap();
        db.execute_batch(
            "CREATE TABLE sessions(id INTEGER PRIMARY KEY, task_id INTEGER, snapshot_task_id INTEGER, phase TEXT NOT NULL, outcome TEXT NOT NULL, elapsed_ms INTEGER NOT NULL);",
        )
        .unwrap();
        for task in 1..=50 {
            db.execute(
                "INSERT INTO sessions(snapshot_task_id,phase,outcome,elapsed_ms) VALUES (?1,'focus','completed',60000),(?1,'focus','finished_early',30000),(?1,'focus','canceled',99000)",
                [task],
            )
            .unwrap();
        }
        let totals = focus_totals(&db, None).unwrap();
        assert_eq!(totals.len(), 50);
        assert!(totals.values().all(|&t| t == (1, 90_000)));
        assert_eq!(focus_totals(&db, Some(7)).unwrap().len(), 1);
    }

    #[test]
    fn compact_duration_matches_app_style() {
        assert_eq!(compact_duration(0), "0m");
        assert_eq!(compact_duration(1), "1s");
        assert_eq!(compact_duration(59), "59s");
        assert_eq!(compact_duration(60), "1m");
        assert_eq!(compact_duration(3480), "58m");
        assert_eq!(compact_duration(5100), "1h 25m");
        assert_eq!(compact_duration(3900), "1h 05m");
    }
}
