use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value as SqlValue};
use serde_json::{Map, Value, json};

use crate::{runtime, storage};

type Error = Box<dyn std::error::Error>;
type Result<T> = std::result::Result<T, Error>;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

struct Table {
    name: &'static str,
    columns: &'static str,
    order: &'static str,
}

const TABLES: &[Table] = &[
    Table {
        name: "projects",
        columns: "id,name",
        order: "id",
    },
    Table {
        name: "tags",
        columns: "id,name",
        order: "id",
    },
    Table {
        name: "tasks",
        columns: "id,title,description,project_id,due_date,status,priority,estimate,completed_at_ms",
        order: "id",
    },
    Table {
        name: "task_tags",
        columns: "task_id,tag_id",
        order: "task_id,tag_id",
    },
    Table {
        name: "sessions",
        columns: "id,task_id,project_id,task_name,project_name,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms,snapshot_task_id,snapshot_project_id",
        order: "id",
    },
    Table {
        name: "session_tags",
        columns: "session_id,id,name",
        order: "session_id,id",
    },
    Table {
        name: "session_segments",
        columns: "id,session_id,started_at_ms,ended_at_ms",
        order: "id",
    },
    Table {
        name: "preferences",
        columns: "key,value",
        order: "key",
    },
    Table {
        name: "timer_state",
        columns: "singleton,status,phase,duration_ms,remaining_ms,cadence,task_id,task_name,project_id,project_name,started_wall_ms,accumulated_ms,interruption,snapshot_task_id,snapshot_project_id",
        order: "singleton",
    },
    Table {
        name: "timer_tags",
        columns: "id,name",
        order: "id",
    },
    Table {
        name: "timer_segments",
        columns: "started_at_ms,ended_at_ms",
        order: "rowid",
    },
];

pub fn export(profile: &Path, destination: &Path, overwrite: bool) -> Result<()> {
    for reserved in [
        "shell-modoro.sqlite3",
        "shell-modoro.sqlite3-wal",
        "shell-modoro.sqlite3-shm",
        "shell-modoro.sqlite3-journal",
        "worker.lock",
        "worker.stop",
        "maintenance.lock",
    ] {
        if same_file(destination, &profile.join(reserved))? {
            return Err(invalid(
                "Choose a JSON file outside the profile's managed files.",
            ));
        }
    }
    let snapshot = if storage::database_path(profile).try_exists()? {
        let mut db = storage::open_read_only(profile)?;
        let transaction = db.transaction()?;
        snapshot(&transaction)?
    } else {
        Value::Object(empty_snapshot())
    };
    write_snapshot(destination, &snapshot, overwrite)
}

pub fn import(profile: &Path, source: &Path) -> Result<PathBuf> {
    let mut bytes = Vec::new();
    File::open(source)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("Backup exceeds 64 MiB."));
    }
    let data: Value = serde_json::from_slice(&bytes)?;
    let rows = validate_snapshot(&data)?;
    let _maintenance = runtime::maintenance_lock(profile)?;
    let mut db = storage::open_writable(profile)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let status: String = tx.query_row(
        "SELECT status FROM timer_state WHERE singleton = 1",
        [],
        |row| row.get(0),
    )?;
    if status == "running" {
        return Err(invalid(
            "Pause or cancel the current timer before replacing profile data.",
        ));
    }
    let recovery = snapshot(&tx)?;
    tx.execute("DELETE FROM notifications", [])?;
    for table in TABLES.iter().rev() {
        if table.name == "preferences" {
            tx.execute(
                "DELETE FROM preferences WHERE key <> 'autostart' AND NOT (key = 'theme' AND value LIKE '/%')",
                [],
            )?;
        } else {
            tx.execute(&format!("DELETE FROM {}", table.name), [])?;
        }
    }
    for (table, values) in TABLES.iter().zip(rows) {
        let placeholders = vec!["?"; table.columns.split(',').count()].join(",");
        let verb = if table.name == "preferences" {
            "INSERT OR REPLACE"
        } else {
            "INSERT"
        };
        let sql = format!(
            "{verb} INTO {} ({}) VALUES ({})",
            table.name, table.columns, placeholders
        );
        let mut insert = tx.prepare(&sql)?;
        for row in values {
            insert.execute(params_from_iter(row))?;
        }
    }
    // Restored snapshots can reference catalog IDs whose rows were deleted.
    // Reserve those IDs without lowering sequences already used by this profile.
    for (table, query) in [
        (
            "tasks",
            "SELECT max(id) FROM (SELECT snapshot_task_id AS id FROM sessions UNION ALL SELECT snapshot_task_id FROM timer_state)",
        ),
        (
            "projects",
            "SELECT max(id) FROM (SELECT snapshot_project_id AS id FROM sessions UNION ALL SELECT snapshot_project_id FROM timer_state)",
        ),
        (
            "tags",
            "SELECT max(id) FROM (SELECT id FROM session_tags UNION ALL SELECT id FROM timer_tags)",
        ),
    ] {
        let floor: Option<i64> = tx.query_row(query, [], |row| row.get(0))?;
        if let Some(floor) = floor {
            let updated = tx.execute(
                "UPDATE sqlite_sequence SET seq = max(seq, ?2) WHERE name = ?1",
                rusqlite::params![table, floor],
            )?;
            if updated == 0 {
                tx.execute(
                    "INSERT INTO sqlite_sequence(name,seq) VALUES(?1,?2)",
                    rusqlite::params![table, floor],
                )?;
            }
        }
    }
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let backup = profile.join(format!("before-import-{timestamp}.json"));
    write_snapshot(&backup, &recovery, false)?;
    tx.commit()?;
    Ok(backup)
}

fn empty_snapshot() -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("version".into(), json!(1));
    for table in TABLES {
        data.insert(table.name.into(), json!([]));
    }
    data.insert(
        "timer_state".into(),
        json!([{"singleton": 1, "status": "idle", "accumulated_ms": 0}]),
    );
    data
}

fn snapshot(db: &Connection) -> Result<Value> {
    let mut document = empty_snapshot();
    let (progress, portable_segment) =
        crate::session::export_progress(db, &crate::session::Clock::system()?)?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for table in TABLES {
        if version < 4 && matches!(table.name, "session_tags" | "timer_tags") {
            continue;
        }
        let columns = if version < 5 && table.name == "tasks" {
            table.columns.trim_end_matches(",estimate,completed_at_ms")
        } else if version < 4 {
            table
                .columns
                .trim_end_matches(",snapshot_task_id,snapshot_project_id")
        } else {
            table.columns
        };
        let sql = format!(
            "SELECT {} FROM {} ORDER BY {}",
            columns, table.name, table.order
        );
        let mut statement = db.prepare(&sql)?;
        let mut result = statement.query([])?;
        let mut records = Vec::new();
        while let Some(row) = result.next()? {
            let mut record = Map::new();
            for (index, name) in columns.split(',').enumerate() {
                let value = match row.get::<_, SqlValue>(index)? {
                    SqlValue::Null => Value::Null,
                    SqlValue::Integer(value) => json!(value),
                    SqlValue::Text(value) => json!(value),
                    _ => return Err(invalid("Unsupported SQLite value in profile.")),
                };
                record.insert(name.to_owned(), value);
            }
            if table.name == "preferences" && !portable_preference(&record) {
                continue;
            }
            if table.name == "timer_state" && record["status"] == "running" {
                record.insert("status".into(), json!("paused"));
                record.insert(
                    "remaining_ms".into(),
                    json!(record["remaining_ms"].as_i64().unwrap_or(0) - progress),
                );
                record.insert(
                    "accumulated_ms".into(),
                    json!(record["accumulated_ms"].as_i64().unwrap_or(0) + progress),
                );
            }
            records.push(Value::Object(record));
        }
        document.insert(table.name.into(), Value::Array(records));
    }
    if let Some((start, end)) = portable_segment
        && let Some(segments) = document
            .get_mut("timer_segments")
            .and_then(Value::as_array_mut)
    {
        segments.push(json!({"started_at_ms": start, "ended_at_ms": end}));
    }
    Ok(Value::Object(document))
}

fn portable_preference(record: &Map<String, Value>) -> bool {
    match record.get("key").and_then(Value::as_str) {
        Some("autostart") => false,
        Some("theme") => record
            .get("value")
            .and_then(Value::as_str)
            .is_some_and(|value| matches!(value, "auto" | "builtin" | "\"auto\"" | "\"builtin\"")),
        _ => true,
    }
}

fn validate_snapshot(data: &Value) -> Result<Vec<Vec<Vec<SqlValue>>>> {
    let document = data
        .as_object()
        .ok_or_else(|| invalid("Backup must be a JSON object."))?;
    if document.get("version").and_then(Value::as_u64) != Some(1) {
        return Err(invalid("Unsupported backup format version."));
    }
    if document
        .keys()
        .any(|key| key != "version" && !TABLES.iter().any(|table| table.name == key))
    {
        return Err(invalid("The backup has unexpected or missing sections."));
    }
    TABLES
        .iter()
        .map(|table| {
            if matches!(table.name, "session_tags" | "timer_tags")
                && !document.contains_key(table.name)
            {
                return Ok(Vec::new());
            }
            let rows = document
                .get(table.name)
                .and_then(Value::as_array)
                .ok_or_else(|| invalid(format!("Missing records for {}.", table.name)))?;
            if table.name == "timer_state" && rows.len() != 1 {
                return Err(invalid("The backup must contain exactly one timer state."));
            }
            rows.iter().map(|row| validate_row(table, row)).collect()
        })
        .collect()
}

fn validate_row(table: &Table, data: &Value) -> Result<Vec<SqlValue>> {
    let row = data
        .as_object()
        .ok_or_else(|| invalid("Backup records must be JSON objects."))?;
    if row
        .keys()
        .any(|key| !table.columns.split(',').any(|column| column == key))
    {
        return Err(invalid(format!("Unexpected field in {}.", table.name)));
    }
    if table.name == "preferences" && !portable_preference(row) {
        return Err(invalid(
            "The backup contains a profile-specific preference.",
        ));
    }
    let get = |key: &str| {
        row.get(key)
            .or_else(|| match key {
                "snapshot_task_id" => row.get("task_id"),
                "snapshot_project_id" => row.get("project_id"),
                _ => None,
            })
            .unwrap_or(&Value::Null)
    };
    let whole = |key: &str| get(key).as_i64();
    let text = |key: &str| get(key).as_str();
    if table.name == "preferences" {
        crate::session::validate_preference(
            text("key").ok_or_else(|| invalid("Missing preference key."))?,
            text("value").ok_or_else(|| invalid("Missing preference value."))?,
        )?;
    }
    if table.name == "timer_state" {
        if whole("singleton") != Some(1)
            || !matches!(text("status"), Some("idle" | "waiting" | "paused"))
        {
            return Err(invalid("Invalid timer status in backup."));
        }
        if text("status") == Some("paused")
            && !(matches!(text("phase"), Some("focus" | "short_break" | "long_break"))
                && whole("cadence").is_some_and(|value| (1..=u32::MAX.into()).contains(&value))
                && whole("duration_ms")
                    .zip(whole("remaining_ms"))
                    .is_some_and(|(duration, remaining)| (1..=duration).contains(&remaining))
                && whole("started_wall_ms").is_some()
                && matches!(text("interruption"), Some("continue" | "pause")))
        {
            return Err(invalid("Invalid paused timer in backup."));
        }
        if text("status") == Some("waiting")
            && !matches!(text("phase"), Some("focus" | "short_break" | "long_break"))
        {
            return Err(invalid("Missing or invalid waiting timer phase."));
        }
    }
    if matches!(
        table.name,
        "sessions" | "session_segments" | "timer_segments"
    ) && !whole("started_at_ms")
        .zip(whole("ended_at_ms"))
        .is_some_and(|(start, end)| start <= end)
    {
        return Err(invalid("A history record has invalid timestamps."));
    }
    if table.name == "sessions"
        && !whole("duration_ms")
            .zip(whole("elapsed_ms"))
            .is_some_and(|(duration, elapsed)| duration > 0 && (0..=duration).contains(&elapsed))
    {
        return Err(invalid("A session has invalid time values."));
    }
    table
        .columns
        .split(',')
        .map(|column| {
            let value = get(column);
            let text_column = matches!(
                column,
                "name"
                    | "title"
                    | "description"
                    | "due_date"
                    | "status"
                    | "priority"
                    | "task_name"
                    | "project_name"
                    | "phase"
                    | "outcome"
                    | "interruption"
                    | "key"
                    | "value"
            );
            match value {
                Value::Null
                    if matches!(
                        column,
                        "task_id"
                            | "project_id"
                            | "snapshot_task_id"
                            | "snapshot_project_id"
                            | "estimate"
                            | "completed_at_ms"
                            | "due_date"
                            | "task_name"
                            | "project_name"
                    ) || table.name == "timer_state"
                        && !matches!(column, "singleton" | "status" | "accumulated_ms") =>
                {
                    Ok(SqlValue::Null)
                }
                Value::String(value) if text_column && valid_text(column, value) => {
                    Ok(SqlValue::Text(value.clone()))
                }
                Value::Number(number) if !text_column => match number.as_i64() {
                    Some(value) if value >= 0 && (!column.ends_with("id") || value > 0) => {
                        Ok(SqlValue::Integer(value))
                    }
                    _ => Err(invalid(format!("Invalid {}.{}.", table.name, column))),
                },
                _ => Err(invalid(format!("Invalid {}.{}.", table.name, column))),
            }
        })
        .collect()
}

fn valid_text(column: &str, value: &str) -> bool {
    if value.len() > 65_536 || value.contains('\0') {
        return false;
    }
    match column {
        "name" | "title" => !value.trim().is_empty() && !value.chars().any(char::is_control),
        "phase" => matches!(value, "focus" | "short_break" | "long_break"),
        "outcome" => matches!(
            value,
            "completed" | "canceled" | "skipped" | "finished_early"
        ),
        "interruption" => matches!(value, "continue" | "pause"),
        "due_date" => chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .is_ok_and(|date| value.len() == 10 && value == date.format("%Y-%m-%d").to_string()),
        _ => true,
    }
}

fn invalid(message: impl Into<String>) -> Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into()).into()
}

fn same_file(left: &Path, right: &Path) -> io::Result<bool> {
    if left == right {
        return Ok(true);
    }
    if left.file_name() == right.file_name() {
        let canonical_parent = |path: &Path| {
            path.parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .canonicalize()
        };
        if canonical_parent(left)
            .ok()
            .zip(canonical_parent(right).ok())
            .is_some_and(|(left, right)| left == right)
        {
            return Ok(true);
        }
    }
    if !left.try_exists()? || !right.try_exists()? {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (left, right) = (left.metadata()?, right.metadata()?);
        Ok(left.dev() == right.dev() && left.ino() == right.ino())
    }
    #[cfg(not(unix))]
    Ok(left.canonicalize()? == right.canonicalize()?)
}

fn write_snapshot(path: &Path, document: &Value, overwrite: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    let mut writer = BufWriter::new(temporary.as_file_mut());
    serde_json::to_writer_pretty(&mut writer, document)?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    drop(writer);
    temporary.as_file().sync_all()?;
    if overwrite {
        temporary.persist(path)?;
    } else {
        temporary.persist_noclobber(path)?;
    }
    Ok(())
}
