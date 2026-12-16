use std::path::Path;

use clap::{Args, Subcommand, ValueEnum};
use serde_json::json;
use shell_modoro::{profile, service, session};

use super::{CliError, CliResult, Output};

#[derive(Args)]
pub struct IntegrationArgs {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect the desktop integration.
    Status,
    /// Install a user integration.
    Install { target: Target },
    /// Remove an integration installed by Shell Modoro.
    Uninstall { target: Target },
}

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Systemd,
}

fn failure(error: impl std::fmt::Display) -> CliError {
    CliError::new("integration_error", error.to_string())
}

pub fn integration(path: &Path, args: IntegrationArgs) -> CliResult {
    match args.command {
        Command::Status => {
            let status = service::status().map_err(failure)?;
            Ok(Output::new(
                json!({"systemd": {"available": status.available, "installed": status.installed, "enabled": status.enabled}}),
                format!(
                    "User systemd available: {}\nWorker unit installed: {}\nStart on login: {}",
                    status.available, status.installed, status.enabled
                ),
            ))
        }
        Command::Install {
            target: Target::Systemd,
        } => {
            default_only(path)?;
            let file = service::install().map_err(failure)?;
            Ok(Output::new(
                json!({"file": file}),
                format!("Installed {}", file.display()),
            ))
        }
        Command::Uninstall {
            target: Target::Systemd,
        } => {
            default_only(path)?;
            let file = service::uninstall().map_err(failure)?;
            if session::preferences(path).map_err(failure)?["autostart"] == "true" {
                session::set_preference(path, "autostart", Some("false")).map_err(failure)?;
            }
            Ok(Output::new(
                json!({"file": file}),
                "The worker unit is absent.",
            ))
        }
    }
}

pub fn default_only(path: &Path) -> Result<(), CliError> {
    let default = profile::data_dir(None).map_err(failure)?;
    if std::path::absolute(path).map_err(failure)? != default {
        return Err(CliError::new(
            "default_profile_required",
            "The user systemd integration controls the default profile.",
        ));
    }
    Ok(())
}
