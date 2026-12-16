use std::path::Path;

use clap::{Args, Subcommand, ValueEnum};
use serde_json::json;
use shell_modoro::{
    desktop::{
        DesktopEnv,
        integration::{Installer, Operation, Target as BarTarget},
    },
    profile, service, session,
};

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
    Install {
        target: Target,
        /// Back up and replace edited files from a bar integration.
        #[arg(long)]
        replace_modified: bool,
    },
    /// Remove an integration installed by Shell Modoro.
    Uninstall { target: Target },
}

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Systemd,
    Omarchy,
    Waybar,
}

impl Target {
    fn bar(self) -> Option<BarTarget> {
        match self {
            Self::Omarchy => Some(BarTarget::Omarchy),
            Self::Waybar => Some(BarTarget::Waybar),
            Self::Systemd => None,
        }
    }
}

fn failure(error: impl std::fmt::Display) -> CliError {
    CliError::new("integration_error", error.to_string())
}

pub fn integration(path: &Path, args: IntegrationArgs) -> CliResult {
    match args.command {
        Command::Status => {
            let status = service::status().map_err(failure)?;
            let bars = DesktopEnv::from_process().map(|env| {
                let installer = Installer::new(&env);
                [BarTarget::Omarchy, BarTarget::Waybar].map(|target| installer.status(target))
            });
            let human = bars
                .as_ref()
                .map(|bars| {
                    bars.iter()
                        .map(|bar| format!("\n{}: {}", bar.target.key(), bar.state.key()))
                        .collect::<String>()
                })
                .unwrap_or_default();
            let bars = bars.map(|bars| {
                bars.map(|bar| {
                    json!({
                        "target": bar.target.key(), "detected": bar.detected,
                        "state": bar.state.key(), "root": bar.root,
                    })
                })
            });
            Ok(Output::new(
                json!({"systemd": {"available": status.available, "installed": status.installed, "enabled": status.enabled}, "bars": bars}),
                format!(
                    "User systemd available: {}\nWorker unit installed: {}\nStart on login: {}{human}",
                    status.available, status.installed, status.enabled,
                ),
            ))
        }
        Command::Install {
            target: Target::Systemd,
            replace_modified: false,
        } => {
            default_only(path)?;
            let file = service::install().map_err(failure)?;
            Ok(Output::new(
                json!({"file": file}),
                format!("Installed {}", file.display()),
            ))
        }
        Command::Install {
            target,
            replace_modified,
        } => {
            let bar = target
                .bar()
                .ok_or_else(|| failure("Replace-modified is only available for desktop bars."))?;
            apply_bar(path, bar, Operation::Install { replace_modified })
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
        Command::Uninstall { target } => {
            let bar = target
                .bar()
                .ok_or_else(|| failure("Unknown desktop bar."))?;
            apply_bar(path, bar, Operation::Uninstall)
        }
    }
}

fn apply_bar(path: &Path, target: BarTarget, operation: Operation) -> CliResult {
    default_only(path)?;
    let env = DesktopEnv::from_process()
        .ok_or_else(|| failure("An XDG configuration directory is required."))?;
    let applied = Installer::new(&env)
        .apply(target, operation)
        .map_err(failure)?;
    let plan = applied.plan;
    let changes = plan
        .changes
        .iter()
        .map(|entry| json!({"file": entry.path, "action": entry.action.to_string()}))
        .collect::<Vec<_>>();
    let mut text = plan.to_string();
    for backup in &applied.backups {
        text.push_str(&format!("Backup at {}\n", backup.display()));
    }
    Ok(Output::new(
        json!({"target": target.key(), "detected": plan.detected, "changes": changes, "backups": applied.backups}),
        text.trim_end(),
    ))
}

pub fn default_only(path: &Path) -> Result<(), CliError> {
    let default = profile::data_dir(None).map_err(failure)?;
    if std::path::absolute(path).map_err(failure)? != default {
        return Err(CliError::new(
            "default_profile_required",
            "User desktop integrations control the default profile.",
        ));
    }
    Ok(())
}
