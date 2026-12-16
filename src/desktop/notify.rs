//! Desktop notifications and completion sounds.
//!
//! Both helpers run one external program without a shell, with every value as
//! a separate argument, and wait for it only for a bounded time. A desktop
//! without a notifier or a sound player gets `None` from detection and the
//! timer carries on; a failing helper returns an error the caller may ignore.
//!
//! Text is treated as untrusted. [`clean_text`] removes control characters,
//! bounds the length and escapes markup characters, and the program receives
//! it as a plain argument. Omarchy's sender takes an exact option word in the
//! body slot as an option, so text never starts with `-`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::DesktopEnv;

/// Longest wait for a helper before it is killed.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_SUMMARY_CHARS: usize = 80;
const MAX_BODY_CHARS: usize = 240;
const APP_NAME: &str = "Shell Modoro";

#[derive(Debug)]
pub enum NotifyError {
    Spawn(std::io::Error),
    TimedOut,
    Failed(Option<i32>),
    InvalidSoundPath,
}

impl fmt::Display for NotifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(error) => write!(f, "The helper could not start: {error}."),
            Self::TimedOut => f.write_str("The helper did not finish in time and was stopped."),
            Self::Failed(Some(code)) => write!(f, "The helper exited with status {code}."),
            Self::Failed(None) => f.write_str("The helper was stopped by a signal."),
            Self::InvalidSoundPath => f.write_str("The sound path must be absolute."),
        }
    }
}

impl std::error::Error for NotifyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) => Some(error),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NotifierKind {
    Omarchy,
    NotifySend,
}

/// A detected notification sender.
#[derive(Clone, Debug)]
pub struct Notifier {
    program: PathBuf,
    kind: NotifierKind,
}

impl Notifier {
    /// Prefers Omarchy's sender, then `notify-send`.
    pub fn detect(env: &DesktopEnv) -> Option<Self> {
        [
            ("omarchy-notification-send", NotifierKind::Omarchy),
            ("notify-send", NotifierKind::NotifySend),
        ]
        .into_iter()
        .find_map(|(name, kind)| {
            Some(Self {
                program: env.find_executable(name)?,
                kind,
            })
        })
    }

    /// The program that would be run.
    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn send(&self, summary: &str, body: &str, timeout: Duration) -> Result<(), NotifyError> {
        let summary = clean_text(summary, MAX_SUMMARY_CHARS);
        let body = clean_text(body, MAX_BODY_CHARS);
        let mut command = Command::new(&self.program);
        command.args(["--app-name", APP_NAME]);
        if self.kind == NotifierKind::NotifySend {
            // Omarchy's sender has no `--`; it relies on the shielded text.
            command.arg("--");
        }
        command.arg(&summary);
        if !body.is_empty() {
            command.arg(&body);
        }
        run_bounded(command, timeout)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PlayerKind {
    PwPlay,
    Paplay,
    Aplay,
    Canberra,
}

/// A detected sound player.
#[derive(Clone, Debug)]
pub struct SoundPlayer {
    program: PathBuf,
    kind: PlayerKind,
}

impl SoundPlayer {
    pub fn detect(env: &DesktopEnv) -> Option<Self> {
        [
            ("pw-play", PlayerKind::PwPlay),
            ("paplay", PlayerKind::Paplay),
            ("canberra-gtk-play", PlayerKind::Canberra),
            ("aplay", PlayerKind::Aplay),
        ]
        .into_iter()
        .find_map(|(name, kind)| {
            Some(Self {
                program: env.find_executable(name)?,
                kind,
            })
        })
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    /// Plays an audio file. The path must be absolute, so it can never be read
    /// as an option.
    pub fn play(&self, file: &Path, timeout: Duration) -> Result<(), NotifyError> {
        if !file.is_absolute() {
            return Err(NotifyError::InvalidSoundPath);
        }
        let mut command = Command::new(&self.program);
        if self.kind == PlayerKind::Canberra {
            command.arg("-f");
        }
        command.arg(file);
        run_bounded(command, timeout)
    }
}

/// Makes text safe to show: control characters become spaces, runs of
/// whitespace collapse, the length is bounded, `&`, `<` and `>` are escaped for
/// notification servers that read markup, and a leading `-` is shielded.
pub fn clean_text(input: &str, max_chars: usize) -> String {
    let mut collapsed = String::new();
    for word in input
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
    {
        if !collapsed.is_empty() {
            collapsed.push(' ');
        }
        collapsed.push_str(word);
    }
    let mut text: String = collapsed.chars().take(max_chars).collect();
    if collapsed.chars().count() > max_chars {
        text.pop();
        text.push('…');
    }
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    if escaped.starts_with('-') {
        format!("\u{00A0}{escaped}")
    } else {
        escaped
    }
}

/// Runs a prepared command with no input or output, and kills it if it is
/// still running when the time is up.
fn run_bounded(mut command: Command, timeout: Duration) -> Result<(), NotifyError> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(NotifyError::Spawn)?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait().map_err(NotifyError::Spawn)? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(NotifyError::Failed(status.code())),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(NotifyError::TimedOut);
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}
