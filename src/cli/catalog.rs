//! Catalog commands. Examples: task add "Write report" --project 1 --tag 2;
//! task list --status pending --priority high; task update 1 --clear-due; task delete 1 --yes.
use super::{CliError, CliResult, Output};
use clap::{Args, Subcommand};
use serde::Serialize;
use shell_modoro::catalog::{self, Kind, TaskFilter, TaskInput, TaskUpdate};
use std::path::Path;

#[derive(Args)]
pub struct TaskArgs {
    #[command(subcommand)]
    command: TaskCommand,
}
#[derive(Subcommand)]
enum TaskCommand {
    Add {
        title: String,
        #[arg(long, default_value = "")]
        description: String,
        #[arg(long)]
        project: Option<i64>,
        #[arg(long = "tag")]
        tags: Vec<i64>,
        #[arg(long)]
        due: Option<String>,
        #[arg(long)]
        priority: Option<String>,
        #[arg(long)]
        estimate: Option<u32>,
    },
    List {
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        status: Option<String>,
        #[arg(long)]
        project: Option<i64>,
        #[arg(long)]
        tag: Option<i64>,
        #[arg(long)]
        priority: Option<String>,
        #[arg(long)]
        due: Option<String>,
    },
    Show {
        id: i64,
    },
    Update {
        id: i64,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        description: Option<String>,
        #[arg(long, conflicts_with = "clear_project")]
        project: Option<i64>,
        #[arg(long)]
        clear_project: bool,
        #[arg(long = "tag", conflicts_with = "clear_tags")]
        tags: Vec<i64>,
        #[arg(long)]
        clear_tags: bool,
        #[arg(long, conflicts_with = "clear_due")]
        due: Option<String>,
        #[arg(long)]
        clear_due: bool,
        #[arg(long)]
        priority: Option<String>,
        #[arg(long, conflicts_with = "clear_estimate")]
        estimate: Option<u32>,
        #[arg(long)]
        clear_estimate: bool,
    },
    Complete {
        id: i64,
    },
    Reopen {
        id: i64,
    },
    Delete {
        id: i64,
        #[arg(long)]
        yes: bool,
    },
}
#[derive(Args)]
pub struct ProjectArgs {
    #[command(subcommand)]
    command: NamedCommand,
}
#[derive(Args)]
pub struct TagArgs {
    #[command(subcommand)]
    command: NamedCommand,
}
#[derive(Subcommand)]
enum NamedCommand {
    Add {
        name: String,
    },
    List,
    Show {
        id: i64,
    },
    Update {
        id: i64,
        name: String,
    },
    Delete {
        id: i64,
        #[arg(long)]
        yes: bool,
    },
}
fn safe_text(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}
fn display_value(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => safe_text(s),
        serde_json::Value::Null => "-".into(),
        serde_json::Value::Array(items) => items
            .iter()
            .map(display_value)
            .collect::<Vec<_>>()
            .join(", "),
        serde_json::Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}: {}",
                    safe_text(&key.replace('_', " ")),
                    display_value(value)
                )
            })
            .collect::<Vec<_>>()
            .join(" | "),
        _ => value.to_string(),
    }
}
fn sanitize_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(s) => *s = safe_text(s),
        serde_json::Value::Array(items) => items.iter_mut().for_each(sanitize_value),
        serde_json::Value::Object(fields) => fields.values_mut().for_each(sanitize_value),
        _ => {}
    }
}
fn output<T: Serialize>(value: T) -> CliResult {
    let mut data = serde_json::to_value(value)
        .map_err(|e| CliError::new("serialization_error", e.to_string()))?;
    sanitize_value(&mut data);
    let text = match &data {
        serde_json::Value::Array(items) if items.is_empty() => "No results.".into(),
        serde_json::Value::Array(items) => items
            .iter()
            .map(display_value)
            .collect::<Vec<_>>()
            .join("\n"),
        _ => display_value(&data),
    };
    Ok(Output::new(data, text))
}
fn error(e: catalog::Error) -> CliError {
    let code = match e {
        catalog::Error::Invalid(_) => "invalid_input",
        catalog::Error::NotFound(_) => "not_found",
        catalog::Error::ActiveFocus => "active_focus",
        catalog::Error::Confirmation => "confirmation_required",
        catalog::Error::StaleTask => "stale_task",
        _ => "storage_error",
    };
    CliError::new(code, safe_text(&e.to_string()))
}
fn worked_line(task: &catalog::Task) -> String {
    let count = task.completed_focus_count;
    let noun = if count == 1 { "pomodoro" } else { "pomodoros" };
    let mut line = format!(
        "Worked: {}, {count} {noun}",
        catalog::compact_duration(task.focus_seconds)
    );
    if let Some(estimate) = task.estimate {
        line.push_str(&format!(" ({count}/{estimate} estimated)"));
    }
    line
}
pub fn task(path: &Path, args: TaskArgs) -> CliResult {
    match args.command {
        TaskCommand::Add {
            title,
            description,
            project,
            tags,
            due,
            priority,
            estimate,
        } => output(
            catalog::add_task(
                path,
                TaskInput {
                    title,
                    description,
                    project_id: project,
                    tag_ids: tags,
                    due_date: due
                        .map(|v| catalog::resolve_due(&v, chrono::Local::now().date_naive()))
                        .transpose()
                        .map_err(error)?
                        .flatten(),
                    priority,
                    estimate,
                    ..Default::default()
                },
            )
            .map_err(error)?,
        ),
        TaskCommand::List {
            text,
            status,
            project,
            tag,
            priority,
            due,
        } => output(
            catalog::list_tasks(
                path,
                &TaskFilter {
                    text,
                    status,
                    project_id: project,
                    tag_id: tag,
                    priority,
                    due_date: due
                        .map(|v| catalog::resolve_due(&v, chrono::Local::now().date_naive()))
                        .transpose()
                        .map_err(error)?
                        .flatten(),
                },
            )
            .map_err(error)?,
        ),
        TaskCommand::Show { id } => {
            let task = catalog::show_task(path, id).map_err(error)?;
            let worked = worked_line(&task);
            let mut shown = output(task)?;
            shown.text.push('\n');
            shown.text.push_str(&worked);
            Ok(shown)
        }
        TaskCommand::Update {
            id,
            title,
            description,
            project,
            clear_project,
            tags,
            clear_tags,
            due,
            clear_due,
            priority,
            estimate,
            clear_estimate,
        } => output(
            catalog::update_task(
                path,
                id,
                TaskUpdate {
                    status: None,
                    title,
                    description,
                    project_id: if clear_project {
                        Some(None)
                    } else {
                        project.map(Some)
                    },
                    tag_ids: if clear_tags {
                        Some(vec![])
                    } else if tags.is_empty() {
                        None
                    } else {
                        Some(tags)
                    },
                    due_date: if clear_due {
                        Some(None)
                    } else {
                        due.map(|v| catalog::resolve_due(&v, chrono::Local::now().date_naive()))
                            .transpose()
                            .map_err(error)?
                    },
                    priority,
                    estimate: if clear_estimate {
                        Some(None)
                    } else {
                        estimate.map(Some)
                    },
                    ..Default::default()
                },
            )
            .map_err(error)?,
        ),
        TaskCommand::Complete { id } => {
            output(catalog::set_task_status(path, id, "completed").map_err(error)?)
        }
        TaskCommand::Reopen { id } => {
            output(catalog::set_task_status(path, id, "pending").map_err(error)?)
        }
        TaskCommand::Delete { id, yes } => {
            catalog::delete_task(path, id, yes).map_err(error)?;
            output(serde_json::json!({"id":id,"deleted":true}))
        }
    }
}
fn named(path: &Path, kind: Kind, command: NamedCommand) -> CliResult {
    match command {
        NamedCommand::Add { name } => output(catalog::add_named(path, kind, &name).map_err(error)?),
        NamedCommand::List => output(catalog::list_named(path, kind).map_err(error)?),
        NamedCommand::Show { id } => output(catalog::show_named(path, kind, id).map_err(error)?),
        NamedCommand::Update { id, name } => {
            output(catalog::update_named(path, kind, id, &name).map_err(error)?)
        }
        NamedCommand::Delete { id, yes } => {
            catalog::delete_named(path, kind, id, yes).map_err(error)?;
            output(serde_json::json!({"id":id,"deleted":true}))
        }
    }
}
pub fn project(path: &Path, args: ProjectArgs) -> CliResult {
    named(path, Kind::Project, args.command)
}
pub fn tag(path: &Path, args: TagArgs) -> CliResult {
    named(path, Kind::Tag, args.command)
}
