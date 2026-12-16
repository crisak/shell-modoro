use std::path::Path;
use std::process::ExitCode;

use serde_json::{Value, json};
use shell_modoro::storage;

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
    Ok(Output::new(
        json!({
            "application_version": version,
            "sqlite_version": sqlite_version,
            "data_dir": path,
            "database_path": database,
        }),
        format!(
            "Shell Modoro {version}\nData directory: {path}\nDatabase: {}\nSQLite: {sqlite_version}",
            database.display()
        ),
    ))
}
