use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, error::ErrorKind};
use shell_modoro::profile;

mod cli;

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
    /// Create and manage tasks.
    Task(cli::catalog::TaskArgs),
    /// Create and manage projects.
    Project(cli::catalog::ProjectArgs),
    /// Create and manage task tags.
    Tag(cli::catalog::TagArgs),
    /// Control the focus timer.
    Timer(cli::timer::TimerArgs),
    /// View or change preferences.
    Config(cli::timer::ConfigArgs),
    /// Show focus and break totals.
    Stats(cli::timer::StatsArgs),
    /// Inspect past intervals.
    History(cli::timer::HistoryArgs),
    /// Export or restore the profile.
    Data(cli::data::DataArgs),
    /// Manage the background timer worker.
    Daemon(cli::daemon::DaemonArgs),
    /// Inspect, install or remove a desktop integration.
    Integration(cli::integration::IntegrationArgs),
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
                return cli::print(true, Err(cli::CliError::arguments(error.to_string())));
            }
            error.exit();
        }
    };

    let path = match profile::data_dir(cli.data_dir.as_deref()) {
        Ok(path) => path,
        Err(message) => {
            return cli::print(
                cli.json,
                Err(cli::CliError::new("invalid_data_dir", message)),
            );
        }
    };
    let result = match cli.command {
        Command::Doctor => cli::doctor(&path),
        Command::Task(args) => cli::catalog::task(&path, args),
        Command::Project(args) => cli::catalog::project(&path, args),
        Command::Tag(args) => cli::catalog::tag(&path, args),
        Command::Timer(args) => {
            let start_worker = matches!(
                args.command,
                cli::timer::TimerCommand::Start { .. } | cli::timer::TimerCommand::Resume
            );
            cli::timer::timer(&path, args).and_then(|output| {
                if start_worker {
                    cli::daemon::start(&path, cli.data_dir.is_none()).map_err(|error| {
                        cli::CliError::new(
                            error.code,
                            format!("Timer state was saved. {}", error.message),
                        )
                    })?;
                }
                Ok(output)
            })
        }
        Command::Config(args) => cli::timer::config(&path, args),
        Command::Stats(args) => cli::timer::stats(&path, args),
        Command::History(args) => cli::timer::history(&path, args),
        Command::Data(args) => cli::data::data(&path, args),
        Command::Daemon(args) => cli::daemon::daemon(&path, cli.data_dir.is_none(), args),
        Command::Integration(args) => cli::integration::integration(&path, args),
    };
    cli::print(cli.json, result)
}
