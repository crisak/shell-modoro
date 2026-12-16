use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use shell_modoro::{
    desktop::{
        DesktopEnv,
        notify::{Notifier, SoundPlayer},
    },
    runtime, service, storage,
};

pub mod catalog;
pub mod daemon;
pub mod data;
pub mod integration;
pub mod timer;

pub type CliResult = Result<Output, CliError>;

pub struct Output {
    pub data: Value,
    pub text: String,
}

impl Output {
    pub fn new(data: Value, text: impl Into<String>) -> Self {
        Self {
            data,
            text: text.into(),
        }
    }
}

#[derive(Debug)]
pub struct CliError {
    pub code: &'static str,
    pub message: String,
    status: u8,
}

impl CliError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            status: 1,
        }
    }

    pub fn arguments(message: impl Into<String>) -> Self {
        Self {
            status: 2,
            ..Self::new("invalid_arguments", message)
        }
    }
}

pub fn print(as_json: bool, result: CliResult) -> ExitCode {
    match result {
        Ok(output) => {
            if as_json {
                println!(
                    "{}",
                    json!({"version": 1, "data": output.data, "error": null})
                );
            } else if !output.text.is_empty() {
                println!("{}", output.text);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if as_json {
                println!(
                    "{}",
                    json!({
                        "version": 1, "data": null,
                        "error": {"code": error.code, "message": error.message},
                    })
                );
            } else {
                eprintln!("{}", error.message);
            }
            ExitCode::from(error.status)
        }
    }
}

pub fn doctor(profile: &Path) -> CliResult {
    let path = profile
        .to_str()
        .ok_or_else(|| CliError::new("invalid_data_dir", "Use a UTF-8 path for diagnostics."))?;
    let database = storage::database_path(profile);
    let version = env!("CARGO_PKG_VERSION");
    let sqlite_version = storage::sqlite_version();
    let schema_version = if database.try_exists().map_err(diagnostic_error)? {
        Some(storage::schema_version(profile).map_err(diagnostic_error)?)
    } else {
        None
    };
    let worker_running = runtime::is_running(profile).map_err(diagnostic_error)?;
    let desktop = DesktopEnv::from_process();
    let notifier = desktop.as_ref().and_then(Notifier::detect);
    let player = desktop.as_ref().and_then(SoundPlayer::detect);
    let systemd_available = service::status().is_ok_and(|status| status.available);
    Ok(Output::new(
        json!({
            "application_version": version,
            "sqlite_version": sqlite_version,
            "data_dir": path,
            "database_path": database,
            "schema_version": schema_version,
            "supported_schema_version": storage::SCHEMA_VERSION,
            "worker_running": worker_running,
            "systemd_user_available": systemd_available,
            "notification_sender": notifier.as_ref().map(|sender| sender.program()),
            "sound_player": player.as_ref().map(|player| player.program()),
        }),
        format!(
            "Shell Modoro {version}\nData directory: {path}\nDatabase: {}\nSQLite: {sqlite_version}\nSchema: {} (supported: {})\nWorker running: {worker_running}\nUser systemd available: {systemd_available}\nNotification sender: {}\nSound player: {}",
            database.display(),
            schema_version.map_or_else(
                || "profile has no database".into(),
                |version| version.to_string()
            ),
            storage::SCHEMA_VERSION,
            notifier.as_ref().map_or_else(
                || "unavailable".into(),
                |sender| sender.program().display().to_string()
            ),
            player.as_ref().map_or_else(
                || "unavailable".into(),
                |player| player.program().display().to_string()
            ),
        ),
    ))
}

fn diagnostic_error(error: impl std::fmt::Display) -> CliError {
    CliError::new("diagnostics_error", error.to_string())
}
