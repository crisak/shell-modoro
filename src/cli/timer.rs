use super::{CliError, CliResult, Output};
use clap::{Args, Subcommand};
use serde_json::json;
use shell_modoro::{
    service,
    session::{self, Clock, HistoryFilter},
};
use std::path::Path;
#[derive(Debug, Args)]
pub struct TimerArgs {
    #[command(subcommand)]
    pub command: TimerCommand,
}
#[derive(Debug, Subcommand)]
pub enum TimerCommand {
    Assign {
        #[arg(long, required_unless_present = "clear", conflicts_with = "clear")]
        task_id: Option<i64>,
        #[arg(long)]
        clear: bool,
    },
    Start {
        #[arg(long)]
        task_id: Option<i64>,
    },
    /// End the running or paused focus early and keep its elapsed time
    Finish,
    /// Move the rest of the running or paused focus to another task
    Switch {
        #[arg(long)]
        task_id: i64,
    },
    Status,
    Pause,
    Resume,
    Cancel,
    Skip,
}
#[derive(Debug, Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}
#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    Show,
    Get { key: String },
    Set { key: String, value: String },
    Reset { key: Option<String> },
}
#[derive(Debug, Args)]
pub struct StatsArgs {
    #[command(subcommand)]
    pub command: StatsCommand,
}
#[derive(Debug, Args)]
pub struct FilterArgs {
    #[arg(long)]
    pub task_id: Option<i64>,
    #[arg(long)]
    pub project_id: Option<i64>,
    #[arg(long)]
    pub phase: Option<String>,
    #[arg(long)]
    pub outcome: Option<String>,
}
impl From<FilterArgs> for HistoryFilter {
    fn from(f: FilterArgs) -> Self {
        Self {
            task_id: f.task_id,
            project_id: f.project_id,
            phase: f.phase,
            outcome: f.outcome,
        }
    }
}
#[derive(Debug, Args)]
pub struct PeriodArgs {
    #[arg(long)]
    pub date: Option<String>,
    #[arg(long, value_parser = ["project", "tag", "estimate"])]
    pub by: Option<String>,
    #[command(flatten)]
    pub filter: FilterArgs,
}
#[derive(Debug, Subcommand)]
pub enum StatsCommand {
    Day(PeriodArgs),
    Week(PeriodArgs),
    Month(PeriodArgs),
}
#[derive(Debug, Args)]
pub struct HistoryArgs {
    #[command(subcommand)]
    pub command: HistoryCommand,
}
#[derive(Debug, Subcommand)]
pub enum HistoryCommand {
    List(FilterArgs),
    Show { id: i64 },
}
fn err(e: session::Error) -> CliError {
    let message = e.to_string();
    if let Some(rest) = message.strip_prefix("timer_conflict: ") {
        CliError::new("timer_conflict", rest)
    } else if message.starts_with("invalid ") || message.starts_with("unknown preference") {
        CliError::new("invalid_value", message)
    } else {
        CliError::new("timer_error", message)
    }
}
fn output(data: serde_json::Value) -> Output {
    fn text(value: &serde_json::Value) -> String {
        match value {
            serde_json::Value::Object(fields) => fields
                .iter()
                .map(|(k, v)| format!("{}: {}", k.replace('_', " "), text(v)))
                .collect::<Vec<_>>()
                .join("\n"),
            serde_json::Value::Array(items) if items.is_empty() => "No results.".into(),
            serde_json::Value::Array(items) => {
                items.iter().map(text).collect::<Vec<_>>().join("\n\n")
            }
            serde_json::Value::String(text) => text
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect(),
            serde_json::Value::Null => "—".into(),
            other => other.to_string(),
        }
    }
    let rendered = text(&data);
    Output::new(data, rendered)
}
pub fn timer(path: &Path, args: TimerArgs) -> CliResult {
    let now = Clock::system().map_err(err)?;
    let result = match args.command {
        TimerCommand::Assign { task_id, clear: _ } => session::assign_task(path, task_id, &now),
        TimerCommand::Switch { task_id } => session::switch(path, task_id, &now),
        TimerCommand::Finish => session::command(path, "finish", None, &now),
        TimerCommand::Status => session::status(path, &now),
        TimerCommand::Start { task_id } => session::command(path, "start", task_id, &now),
        TimerCommand::Pause => session::command(path, "pause", None, &now),
        TimerCommand::Resume => session::command(path, "resume", None, &now),
        TimerCommand::Cancel => session::command(path, "cancel", None, &now),
        TimerCommand::Skip => session::command(path, "skip", None, &now),
    };
    result
        .map(|data| {
            let mut rendered = data.clone();
            if let Some(fields) = rendered.as_object_mut() {
                fields.remove("task_name");
                fields.remove("task_estimate");
                fields.remove("task_completed_focus");
            }
            let mut result = output(rendered);
            result.data = data;
            result
        })
        .map_err(err)
}
pub fn config(path: &Path, args: ConfigArgs) -> CliResult {
    match args.command {
        ConfigCommand::Show => Ok(output(json!(session::preferences(path).map_err(err)?))),
        ConfigCommand::Get { key } => {
            let p = session::preferences(path).map_err(err)?;
            let value = p.get(&key).ok_or_else(|| {
                CliError::new("invalid_preference", format!("unknown preference: {key}"))
            })?;
            Ok(output(json!({"key":key,"value":value})))
        }
        ConfigCommand::Set { key, value } => {
            if key == "autostart" {
                session::validate_preference(&key, &value).map_err(err)?;
                service::configure_autostart(path, value == "true")
                    .map_err(|error| CliError::new("integration_error", error.to_string()))?;
            } else {
                session::set_preference(path, &key, Some(&value)).map_err(err)?;
            }
            Ok(output(json!({"key":key,"value":value})))
        }
        ConfigCommand::Reset { key } => {
            if key.as_deref().is_none_or(|key| key == "autostart")
                && session::preferences(path).map_err(err)?["autostart"] == "true"
            {
                service::configure_autostart(path, false)
                    .map_err(|error| CliError::new("integration_error", error.to_string()))?;
            }
            if let Some(k) = key {
                session::set_preference(path, &k, None).map_err(err)?;
            } else {
                session::reset_preferences(path).map_err(err)?;
            }
            Ok(output(json!(session::preferences(path).map_err(err)?)))
        }
    }
}
pub fn stats(path: &Path, args: StatsArgs) -> CliResult {
    let (period, a) = match args.command {
        StatsCommand::Day(a) => ("day", a),
        StatsCommand::Week(a) => ("week", a),
        StatsCommand::Month(a) => ("month", a),
    };
    let date = match a.date {
        Some(d) => chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d")
            .map_err(|e| CliError::new("invalid_date", e.to_string()))?,
        None => chrono::Local::now().date_naive(),
    };
    if a.by.as_deref() == Some("estimate") {
        if a.filter.phase.is_some() || a.filter.outcome.is_some() {
            return Err(CliError::new(
                "invalid_value",
                "Estimate reports accept only task and project filters.",
            ));
        }
        let report =
            session::estimate_metrics(path, period, date, a.filter.task_id, a.filter.project_id)
                .map_err(err)?;
        let mut text = format!(
            "{} tasks · {} estimated · {} completed · {:+} ({:+.1}%)",
            report.total.tasks,
            report.total.estimated,
            report.total.actual,
            report.total.delta(),
            report.total.percent(),
        );
        for (label, groups) in [("Project", &report.by_project), ("Tag", &report.by_tag)] {
            for group in groups {
                use std::fmt::Write;
                let name = group.name.as_deref().unwrap_or("Unassigned").escape_debug();
                let _ = write!(
                    text,
                    "\n{label}: {name}  {}/{}  {:+}",
                    group.totals.actual,
                    group.totals.estimated,
                    group.totals.delta()
                );
            }
        }
        for task in &report.by_task {
            use std::fmt::Write;
            let _ = write!(
                text,
                "\nTask #{}: {}  {}/{}  {:+}",
                task.id,
                task.title.escape_debug(),
                task.actual,
                task.estimated,
                task.delta()
            );
        }
        return Ok(Output {
            data: json!(report),
            text,
        });
    }
    let data = session::metrics(path, period, date, &a.filter.into()).map_err(err)?;
    let mut rendered = data.clone();
    if let Some(by) = a.by {
        rendered = rendered[format!("by_{by}")].clone();
    } else if let Some(fields) = rendered.as_object_mut() {
        fields.remove("by_tag");
    }
    let mut result = output(rendered);
    result.data = data;
    Ok(result)
}
pub fn history(path: &Path, args: HistoryArgs) -> CliResult {
    let (filter, id) = match args.command {
        HistoryCommand::List(f) => (f.into(), None),
        HistoryCommand::Show { id } => (HistoryFilter::default(), Some(id)),
    };
    let rows = session::history(path, &filter, id).map_err(err)?;
    if id.is_some() {
        rows.into_iter()
            .next()
            .map(output)
            .ok_or_else(|| CliError::new("not_found", "session not found"))
    } else {
        Ok(output(json!(rows)))
    }
}
