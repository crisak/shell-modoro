use std::path::{Path, PathBuf};

use clap::{Args, Subcommand};
use serde_json::json;
use shell_modoro::backup;

use super::{CliError, CliResult, Output};

#[derive(Args)]
pub struct DataArgs {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write a portable JSON backup.
    Export {
        file: PathBuf,
        /// Replace an existing export file.
        #[arg(long)]
        overwrite: bool,
    },
    /// Replace profile data with a portable JSON backup.
    Import {
        file: PathBuf,
        /// Confirm replacement. A recovery backup is written first.
        #[arg(long)]
        replace: bool,
    },
}

pub fn data(path: &Path, args: DataArgs) -> CliResult {
    match args.command {
        Command::Export { file, overwrite } => {
            backup::export(path, &file, overwrite)
                .map_err(|error| CliError::new("export_failed", error.to_string()))?;
            Ok(Output::new(
                json!({"file": file}),
                format!("Exported {}", file.display()),
            ))
        }
        Command::Import { replace: false, .. } => Err(CliError::new(
            "confirmation_required",
            "Use --replace to confirm replacement of the profile.",
        )),
        Command::Import {
            file,
            replace: true,
        } => {
            let backup = backup::import(path, &file)
                .map_err(|error| CliError::new("import_failed", error.to_string()))?;
            Ok(Output::new(
                json!({"file": file, "recovery_backup": backup}),
                format!(
                    "Imported {}\nRecovery backup at {}",
                    file.display(),
                    backup.display()
                ),
            ))
        }
    }
}
