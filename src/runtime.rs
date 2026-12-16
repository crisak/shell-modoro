use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    AlreadyRunning,
    StartTimeout,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Worker error: {error}"),
            Self::AlreadyRunning => f.write_str("A worker is already running for this profile."),
            Self::StartTimeout => f.write_str("The background worker did not become ready."),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

struct Worker {
    _lock: File,
    stop: PathBuf,
}

impl Worker {
    fn acquire(profile: &Path) -> Result<Self, Error> {
        create_private_dir(profile)?;
        let lock = open_lock(profile)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(Error::AlreadyRunning),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
        }
        let stop = stop_path(profile);
        remove_request(&stop)?;
        Ok(Self { _lock: lock, stop })
    }
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn open_lock(profile: &Path) -> io::Result<File> {
    open_profile_lock(&profile.join("worker.lock"))
}

fn open_profile_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Hold across a worker tick with notification delivery, or an import.
pub fn maintenance_lock(profile: &Path) -> Result<File, Error> {
    create_private_dir(profile)?;
    let lock = open_profile_lock(&profile.join("maintenance.lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn stop_path(profile: &Path) -> PathBuf {
    profile.join("worker.stop")
}

fn remove_request(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn is_running(profile: &Path) -> Result<bool, Error> {
    let lock = match File::open(profile.join("worker.lock")) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    match lock.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

pub fn request_stop(profile: &Path) -> Result<bool, Error> {
    if !is_running(profile)? {
        return Ok(false);
    }
    // The marker is profile-scoped. A new worker clears an old stop request.
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(stop_path(profile))?;
    Ok(true)
}

pub fn start(profile: &Path) -> Result<(), Error> {
    if is_running(profile)? {
        return Ok(());
    }
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--data-dir")
        .arg(std::path::absolute(profile)?)
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        if is_running(profile)? {
            // Reap a raced or subsequently terminated child while this process lives.
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        if child.try_wait()?.is_some() {
            return Err(Error::StartTimeout);
        }
        thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(Error::StartTimeout)
}

pub fn run(profile: &Path, mut tick: impl FnMut() -> Duration) -> Result<(), Error> {
    let worker = Worker::acquire(profile)?;
    while !worker.stop.try_exists()? {
        let deadline = Instant::now() + tick().min(Duration::from_secs(1));
        while Instant::now() < deadline && !worker.stop.try_exists()? {
            thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(100)),
            );
        }
    }
    remove_request(&worker.stop)?;
    Ok(())
}

pub fn report_tick_error(error: &dyn fmt::Display) {
    let _ = writeln!(io::stderr().lock(), "Shell Modoro worker: {error}");
}
