use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const UNIT: &str = "shell-modoro.service";
const MARKER: &str = "# Managed by Shell Modoro\n";

#[derive(Debug)]
pub struct Status {
    pub available: bool,
    pub installed: bool,
    pub enabled: bool,
}

pub fn status() -> io::Result<Status> {
    let installed = match fs::read_to_string(unit_path()?) {
        Ok(content) => content.starts_with(MARKER),
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let available = systemctl(&["show-environment"]).is_ok_and(|output| output.status.success());
    let enabled = available
        && installed
        && systemctl(&["is-enabled", "--quiet", UNIT]).is_ok_and(|output| output.status.success());
    Ok(Status {
        available,
        installed,
        enabled,
    })
}

fn unit_path() -> io::Result<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::home_dir()
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })
        .ok_or_else(|| io::Error::other("Set XDG_CONFIG_HOME to an absolute path."))?;
    Ok(config.join("systemd/user").join(UNIT))
}

fn unit_content() -> io::Result<String> {
    let exe = env::current_exe()?;
    let profile = crate::profile::data_dir(None).map_err(io::Error::other)?;
    let exe = unit_argument(&exe)?;
    let profile = unit_argument(&profile)?;
    Ok(format!(
        "{MARKER}[Unit]\nDescription=Shell Modoro timer worker\n\n[Service]\nType=exec\nExecStart=\"{exe}\" --data-dir \"{profile}\" daemon run\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target\n"
    ))
}

fn unit_argument(path: &Path) -> io::Result<String> {
    let raw = path
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))
        .ok_or_else(|| io::Error::other("Unit paths must be UTF-8 without control characters."))?;
    Ok(raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$"))
}

pub fn install() -> io::Result<PathBuf> {
    require_session()?;
    let path = unit_path()?;
    let content = unit_content()?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid unit path."))?;
    fs::create_dir_all(parent)?;
    match fs::read_to_string(&path) {
        Ok(existing) if existing == content => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The systemd unit path contains a different file.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            use std::io::Write;
            let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
            temporary.write_all(content.as_bytes())?;
            temporary
                .persist_noclobber(&path)
                .map_err(|error| error.error)?;
        }
        Err(error) => return Err(error),
    }
    checked(&["daemon-reload"])?;
    Ok(path)
}

pub fn uninstall() -> io::Result<Option<PathBuf>> {
    require_session()?;
    let path = unit_path()?;
    match fs::read_to_string(&path) {
        Ok(existing) if existing == unit_content()? => {}
        Ok(_) => {
            return Err(io::Error::other(
                "The systemd unit has local changes. It was preserved.",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    checked(&["disable", "--now", UNIT])?;
    fs::remove_file(&path)?;
    checked(&["daemon-reload"])?;
    Ok(Some(path))
}

pub fn set_autostart(enabled: bool) -> io::Result<()> {
    let system = status()?;
    if !system.available {
        return Err(io::Error::other("A user systemd session is unavailable."));
    }
    if enabled && !system.installed {
        install()?;
    } else if !system.installed {
        return Ok(());
    }
    checked(&[if enabled { "enable" } else { "disable" }, UNIT])
}

/// Apply the session setting and persist it once the service change succeeds.
pub fn configure_autostart(
    profile: &std::path::Path,
    enabled: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let default = crate::profile::data_dir(None).map_err(io::Error::other)?;
    if std::path::absolute(profile)? != default {
        return Err(
            io::Error::other("Start on login is available for the default profile.").into(),
        );
    }
    let previous = status()?.enabled;
    set_autostart(enabled)?;
    if let Err(error) = crate::session::set_preference(
        profile,
        "autostart",
        Some(if enabled { "true" } else { "false" }),
    ) {
        if let Err(rollback) = set_autostart(previous) {
            return Err(io::Error::other(format!(
                "{error}. The systemd change could not be rolled back: {rollback}"
            ))
            .into());
        }
        return Err(error.into());
    }
    Ok(())
}

pub fn start_if_installed(profile: &Path) -> io::Result<bool> {
    let system = status()?;
    if system.available && system.installed {
        if fs::read_to_string(unit_path()?)? != unit_content()? {
            return Err(io::Error::other(
                "The installed unit does not match this executable and default profile.",
            ));
        }
        checked(&["start", UNIT])?;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if crate::runtime::is_running(profile).map_err(io::Error::other)? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::other(
                    "Systemd did not start a worker for this profile.",
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    Ok(false)
}

pub fn stop_if_active() -> io::Result<bool> {
    match fs::read_to_string(unit_path()?) {
        Ok(content) if content == unit_content()? => {}
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    if systemctl(&["is-active", "--quiet", UNIT]).is_ok_and(|output| output.status.success()) {
        checked(&["stop", UNIT])?;
        return Ok(true);
    }
    Ok(false)
}

fn require_session() -> io::Result<()> {
    checked(&["show-environment"])
}

fn systemctl(args: &[&str]) -> io::Result<Output> {
    Command::new("systemctl")
        .args(["--user", "--no-pager", "--no-ask-password"])
        .args(args)
        .stdin(Stdio::null())
        .env("SYSTEMD_BUS_TIMEOUT", "5s")
        .output()
}

fn checked(args: &[&str]) -> io::Result<()> {
    let output = systemctl(args)?;
    if output.status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "systemctl {} failed. {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}
