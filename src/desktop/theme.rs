//! Color theme reading for the TUI.
//!
//! The module yields plain RGB values and knows nothing about the TUI toolkit.
//! [`ThemeSource`] says where colors come from, [`ThemeSource::load`] reads
//! them once, and [`ThemeLoader`] keeps the last valid [`Theme`] while it
//! notices changes to the file, including a swapped directory or retargeted
//! symlink, with a bounded reread.

use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::DesktopEnv;

/// Largest `colors.toml` accepted. Real files are under 1 KiB.
const MAX_THEME_BYTES: u64 = 64 * 1024;
/// Default minimum time between two looks at the file.
const DEFAULT_RECHECK: Duration = Duration::from_secs(1);

/// An 8-bit RGB color.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    /// Parses `#rrggbb` in either letter case.
    pub fn parse_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let channel = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
        Some(Self(channel(0)?, channel(2)?, channel(4)?))
    }

    fn luminance(self) -> u32 {
        // Integer Rec. 601 weights scaled by 1000, so the range is 0..=255_000.
        299 * u32::from(self.0) + 587 * u32::from(self.1) + 114 * u32::from(self.2)
    }

    fn is_light(self) -> bool {
        self.luminance() > 127_500
    }
}

/// Whether a palette is meant for a light or a dark background.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Light,
    Dark,
}

/// The colors the TUI draws with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Theme {
    pub mode: Mode,
    pub background: Rgb,
    pub foreground: Rgb,
    pub accent: Rgb,
    pub selection: Rgb,
    pub muted: Rgb,
    pub red: Rgb,
    pub yellow: Rgb,
    pub green: Rgb,
    pub blue: Rgb,
}

impl Theme {
    /// The palette used when nothing else is available.
    pub const BUILTIN: Theme = Theme {
        mode: Mode::Dark,
        background: Rgb(0x1a, 0x1b, 0x26),
        foreground: Rgb(0xc0, 0xca, 0xf5),
        accent: Rgb(0x7a, 0xa2, 0xf7),
        selection: Rgb(0x33, 0x46, 0x7c),
        muted: Rgb(0x56, 0x5f, 0x89),
        red: Rgb(0xf7, 0x76, 0x8e),
        yellow: Rgb(0xe0, 0xaf, 0x68),
        green: Rgb(0x9e, 0xce, 0x6a),
        blue: Rgb(0x7a, 0xa2, 0xf7),
    };

    /// Parses an Omarchy `colors.toml`.
    ///
    /// `background`, `foreground` and `accent` are required. The other keys
    /// (`selection`, `muted`, `red`, `yellow`, `green`, `blue`) take the
    /// built-in value when absent. Any key that is present must hold a valid
    /// `#rrggbb` value, so a half-written file is rejected instead of mixing
    /// two palettes. Unknown keys are ignored.
    pub fn parse_colors_toml(text: &str) -> Result<Theme, ThemeError> {
        let table = parse_flat_toml(text)?;
        let color = |key: &str| -> Result<Option<Rgb>, ThemeError> {
            match table.iter().find(|(k, _)| k == key) {
                None => Ok(None),
                Some((_, value)) => Rgb::parse_hex(value)
                    .map(Some)
                    .ok_or_else(|| ThemeError::InvalidColor(key.to_owned())),
            }
        };
        let required =
            |key: &str| color(key)?.ok_or_else(|| ThemeError::MissingKey(key.to_owned()));
        let base = Theme::BUILTIN;
        let background = required("background")?;
        let mode = match table
            .iter()
            .find(|(k, _)| k == "mode")
            .map(|(_, v)| v.as_str())
        {
            Some("light") => Mode::Light,
            Some("dark") => Mode::Dark,
            _ if background.is_light() => Mode::Light,
            _ => Mode::Dark,
        };
        Ok(Theme {
            mode,
            background,
            foreground: required("foreground")?,
            accent: required("accent")?,
            selection: color("selection")?.unwrap_or(base.selection),
            muted: color("muted")?.unwrap_or(base.muted),
            red: color("red")?.unwrap_or(base.red),
            yellow: color("yellow")?.unwrap_or(base.yellow),
            green: color("green")?.unwrap_or(base.green),
            blue: color("blue")?.unwrap_or(base.blue),
        })
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::BUILTIN
    }
}

/// Why a theme could not be read.
#[derive(Debug)]
pub enum ThemeError {
    Io(std::io::Error),
    NotRegularFile,
    TooLarge,
    Syntax { line: usize },
    DuplicateKey(String),
    MissingKey(String),
    InvalidColor(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "The theme file could not be read: {error}."),
            Self::NotRegularFile => f.write_str("The theme path is not a regular file."),
            Self::TooLarge => write!(f, "The theme file is larger than {MAX_THEME_BYTES} bytes."),
            Self::Syntax { line } => write!(f, "The theme file has invalid syntax on line {line}."),
            Self::DuplicateKey(key) => write!(f, "The theme file repeats the key {key:?}."),
            Self::MissingKey(key) => write!(f, "The theme file has no {key:?} color."),
            Self::InvalidColor(key) => write!(f, "The theme color {key:?} is not #rrggbb."),
        }
    }
}

impl std::error::Error for ThemeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Where the TUI takes its colors from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThemeSource {
    /// The active Omarchy theme when the desktop has one, else the built-in palette.
    Auto,
    /// A specific `colors.toml` file.
    File(PathBuf),
    /// A palette given by the caller. It never changes.
    Palette(Theme),
    /// The built-in palette.
    Builtin,
}

impl ThemeSource {
    /// The file this source watches, if it reads one.
    pub fn path(&self, env: &DesktopEnv) -> Option<PathBuf> {
        match self {
            Self::Auto => Some(omarchy_colors_path(env)),
            Self::File(path) => Some(path.clone()),
            Self::Palette(_) | Self::Builtin => None,
        }
    }

    /// Reads the palette once. `Auto` returns the built-in palette when the
    /// Omarchy file does not exist, so a desktop without Omarchy is not an error;
    /// every other read problem is reported.
    pub fn load(&self, env: &DesktopEnv) -> Result<Theme, ThemeError> {
        match self {
            Self::Palette(theme) => Ok(*theme),
            Self::Builtin => Ok(Theme::BUILTIN),
            Self::File(path) => read_theme_file(path),
            Self::Auto => match read_theme_file(&omarchy_colors_path(env)) {
                Err(ThemeError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok(Theme::BUILTIN)
                }
                other => other,
            },
        }
    }
}

/// Where Omarchy keeps the active theme's palette. The `theme` directory is
/// replaced as a whole when the theme changes, so the path is stable.
pub fn omarchy_colors_path(env: &DesktopEnv) -> PathBuf {
    env.state_home.join("omarchy/current/theme/colors.toml")
}

/// Holds the current palette and refreshes it when the source file changes.
#[derive(Debug)]
pub struct ThemeLoader {
    source: ThemeSource,
    env: DesktopEnv,
    theme: Theme,
    fingerprint: Option<Fingerprint>,
    last_check: Option<Instant>,
    recheck: Duration,
    last_error: Option<String>,
}

impl ThemeLoader {
    /// Loads the source now. A problem never fails construction: the loader
    /// starts on the built-in palette and records the problem.
    pub fn new(source: ThemeSource, env: DesktopEnv) -> Self {
        let mut loader = Self {
            source,
            env,
            theme: Theme::BUILTIN,
            fingerprint: None,
            last_check: None,
            recheck: DEFAULT_RECHECK,
            last_error: None,
        };
        loader.reload();
        loader.last_check = Some(Instant::now());
        loader
    }

    /// Sets the minimum time between two looks at the file.
    pub fn with_recheck(mut self, recheck: Duration) -> Self {
        self.recheck = recheck;
        self
    }

    /// The palette to draw with.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Text of the last problem, cleared by the next successful read. The
    /// palette in [`ThemeLoader::theme`] is still the last valid one.
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Looks for a change and applies it. Meant to be called from a UI tick;
    /// it returns without touching the disk when called again within the
    /// recheck interval, and reads the file only when its identity changed.
    /// Returns whether the palette changed.
    pub fn refresh(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last_check
            && now.saturating_duration_since(last) < self.recheck
        {
            return false;
        }
        self.last_check = Some(now);
        self.reload()
    }

    fn reload(&mut self) -> bool {
        let Some(path) = self.source.path(&self.env) else {
            // A fixed source has no file to watch and cannot fail to load.
            let before = self.theme;
            self.theme = self.source.load(&self.env).unwrap_or(Theme::BUILTIN);
            return before != self.theme;
        };
        let seen = Fingerprint::of(&path);
        if self.fingerprint.as_ref() == Some(&seen) {
            return false;
        }
        self.fingerprint = Some(seen);
        // Read the file itself rather than `ThemeSource::load`: its fallback to
        // the built-in palette is for a first look on a desktop without Omarchy,
        // not for a theme that disappears while the TUI is running.
        match read_theme_file(&path) {
            Ok(theme) => {
                self.last_error = None;
                let changed = theme != self.theme;
                self.theme = theme;
                changed
            }
            Err(ThemeError::Io(error))
                if error.kind() == std::io::ErrorKind::NotFound
                    && self.source == ThemeSource::Auto =>
            {
                // No Omarchy theme right now. Not worth reporting.
                self.last_error = None;
                false
            }
            Err(error) => {
                // Keep the last valid palette. The fingerprint is already
                // recorded, so an unchanged broken file is not parsed again.
                self.last_error = Some(error.to_string());
                false
            }
        }
    }
}

/// Identity of the file a path currently leads to.
#[derive(Debug, Eq, PartialEq)]
enum Fingerprint {
    Missing,
    File {
        resolved: PathBuf,
        device: u64,
        inode: u64,
        length: u64,
        modified: Option<SystemTime>,
        changed_secs: i64,
        changed_nanos: i64,
    },
}

impl Fingerprint {
    fn of(path: &Path) -> Self {
        use std::os::unix::fs::MetadataExt;
        let (Ok(meta), Ok(resolved)) = (fs::metadata(path), fs::canonicalize(path)) else {
            return Self::Missing;
        };
        Self::File {
            resolved,
            device: meta.dev(),
            inode: meta.ino(),
            length: meta.len(),
            modified: meta.modified().ok(),
            changed_secs: meta.ctime(),
            changed_nanos: meta.ctime_nsec(),
        }
    }
}

fn read_theme_file(path: &Path) -> Result<Theme, ThemeError> {
    let file = File::open(path).map_err(ThemeError::Io)?;
    let meta = file.metadata().map_err(ThemeError::Io)?;
    if !meta.is_file() {
        return Err(ThemeError::NotRegularFile);
    }
    if meta.len() > MAX_THEME_BYTES {
        return Err(ThemeError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_THEME_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ThemeError::Io)?;
    if bytes.len() as u64 > MAX_THEME_BYTES {
        return Err(ThemeError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| ThemeError::Syntax { line: 1 })?;
    Theme::parse_colors_toml(&text)
}

/// Parses the flat `key = "value"` subset of TOML that `colors.toml` uses.
///
/// Keys after a `[table]` header are ignored, comments run to the end of the
/// line, and values are basic or literal strings. Repeated keys are an error,
/// as they are in TOML.
fn parse_flat_toml(text: &str) -> Result<Vec<(String, String)>, ThemeError> {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut in_table = false;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            in_table = true;
            continue;
        }
        if in_table {
            continue;
        }
        let (key, rest) = trimmed.split_once('=').ok_or(ThemeError::Syntax { line })?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(ThemeError::Syntax { line });
        }
        let value = parse_string_value(rest.trim()).ok_or(ThemeError::Syntax { line })?;
        if entries.iter().any(|(k, _)| k == key) {
            return Err(ThemeError::DuplicateKey(key.to_owned()));
        }
        entries.push((key.to_owned(), value));
    }
    Ok(entries)
}

/// A quoted string followed by nothing or a comment. Escapes are not needed
/// for color values, so a backslash is rejected rather than interpreted.
fn parse_string_value(rest: &str) -> Option<String> {
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let inner = &rest[1..];
    let end = inner.find(quote)?;
    let value = &inner[..end];
    let after = inner[end + 1..].trim();
    if value.contains('\\') || !(after.is_empty() || after.starts_with('#')) {
        return None;
    }
    Some(value.to_owned())
}
