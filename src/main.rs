use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, error::ErrorKind};
use serde_json::json;
use shell_modoro::{profile, storage};

#[derive(Parser)]
#[command(version, about, arg_required_else_help = true)]
struct Cli {
    /// Print structured JSON.
    #[arg(long, global = true)]
    json: bool,

    /// Use this directory for profile data.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show application and profile diagnostics.
    Doctor,
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().collect();
    let cli = match Cli::try_parse_from(&args) {
        Ok(cli) => cli,
        Err(error) => {
            let wants_json = args
                .iter()
                .skip(1)
                .take_while(|arg| *arg != OsStr::new("--"))
                .any(|arg| arg == OsStr::new("--json"));
            if wants_json
                && !matches!(
                    error.kind(),
                    ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                )
            {
                return report_error(true, "invalid_arguments", &error.to_string(), 2);
            }
            error.exit();
        }
    };

    match cli.command {
        Command::Doctor => doctor(&cli),
    }
}

fn doctor(cli: &Cli) -> ExitCode {
    let path = match profile::data_dir(cli.data_dir.as_deref()) {
        Ok(path) => path,
        Err(message) => return report_error(cli.json, "invalid_data_dir", message, 1),
    };
    let database = storage::database_path(&path);
    let version = env!("CARGO_PKG_VERSION");
    if cli.json {
        let Some(path) = path.to_str() else {
            return report_error(
                true,
                "invalid_data_dir",
                "Use a UTF-8 path for JSON output.",
                1,
            );
        };
        println!(
            "{}",
            json!({
                "version": 1,
                "data": {
                    "application_version": version,
                    "sqlite_version": storage::sqlite_version(),
                    "data_dir": path,
                    "database_path": database,
                },
                "error": null,
            })
        );
    } else {
        println!("Shell Modoro {version}\nData directory: {}", path.display());
        println!("Database: {}", database.display());
        println!("SQLite: {}", storage::sqlite_version());
    }
    ExitCode::SUCCESS
}

fn report_error(as_json: bool, code: &str, message: &str, status: u8) -> ExitCode {
    if as_json {
        println!(
            "{}",
            json!({
                "version": 1,
                "data": null,
                "error": { "code": code, "message": message },
            })
        );
    } else {
        eprintln!("{message}");
    }
    ExitCode::from(status)
}
