use std::path::Path;
use std::time::Duration;

use clap::{Args, Subcommand};
use serde_json::json;
use shell_modoro::{notification, runtime, service, session};

use super::{CliError, CliResult, Output};

#[derive(Args)]
pub struct DaemonArgs {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the worker in the foreground.
    Run,
    /// Start a detached worker for this profile.
    Start,
    /// Show whether this profile has a worker.
    Status,
    /// Stop the worker while preserving the current interval.
    Stop,
}

fn failure(error: impl std::fmt::Display) -> CliError {
    CliError::new("worker_error", error.to_string())
}

pub fn daemon(profile: &Path, is_default: bool, args: DaemonArgs) -> CliResult {
    match args.command {
        Command::Run => {
            runtime::run(profile, || run_tick(profile)).map_err(failure)?;
            Ok(Output::new(json!({"running": false}), "Worker stopped."))
        }
        Command::Start => {
            start(profile, is_default)?;
            Ok(Output::new(json!({"running": true}), "Worker running."))
        }
        Command::Status => {
            let running = runtime::is_running(profile).map_err(failure)?;
            Ok(Output::new(
                json!({"running": running}),
                if running {
                    "Worker running."
                } else {
                    "Worker stopped."
                },
            ))
        }
        Command::Stop => {
            let was_running = runtime::is_running(profile).map_err(failure)?;
            if is_default && was_running {
                service::stop_if_active().map_err(failure)?;
            }
            runtime::request_stop(profile).map_err(failure)?;
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while runtime::is_running(profile).map_err(failure)? {
                if std::time::Instant::now() >= deadline {
                    return Err(failure("The worker has not stopped yet."));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(Output::new(
                json!({"running": false, "stopped": was_running}),
                "Worker stopped. Completion alerts resume when the worker starts.",
            ))
        }
    }
}

pub fn start(profile: &Path, is_default: bool) -> Result<(), CliError> {
    if runtime::is_running(profile).map_err(failure)? {
        return Ok(());
    }
    if is_default && service::start_if_installed(profile).map_err(failure)? {
        return Ok(());
    }
    runtime::start(profile).map_err(failure)
}

fn run_tick(profile: &Path) -> Duration {
    match tick(profile) {
        Ok(delay) => delay,
        Err(error) => {
            runtime::report_tick_error(error.as_ref());
            Duration::from_secs(1)
        }
    }
}

fn tick(profile: &Path) -> Result<Duration, Box<dyn std::error::Error>> {
    let _maintenance = runtime::maintenance_lock(profile)?;
    let clock = session::Clock::system()?;
    if !shell_modoro::storage::database_path(profile).try_exists()? {
        return Ok(Duration::from_secs(1));
    }
    for event in session::tick(profile, &clock)? {
        let result = match event.channel.as_str() {
            "desktop" => notification::desktop("Pomodoro interval complete"),
            "sound" => notification::sound(),
            _ => Err(std::io::Error::other("Unknown notification channel.")),
        };
        let message = result.as_ref().err().map(ToString::to_string);
        if let Some(error) = &message {
            eprintln!("Shell Modoro worker: {error}");
        }
        session::settle_notification(profile, event.id, result.is_ok(), message.as_deref())?;
    }
    Ok(session::next_wakeup(profile, &clock)?
        .unwrap_or(Duration::from_secs(1))
        .max(Duration::from_millis(100)))
}
