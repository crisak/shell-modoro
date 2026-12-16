//! Desktop integration: theme reading, bar plugin installation and notifications.
//!
//! Everything here is optional. A desktop that lacks Omarchy, Waybar or a
//! notifier reports that through values, never through a failure of the core
//! timer, and no function in this module touches the database.

pub mod integration;
pub mod notify;
pub mod theme;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The directories and executable search path desktop code works against.
///
/// Production code builds it once with [`DesktopEnv::from_process`]. Tests build
/// it from temporary directories so that nothing touches the real home.
#[derive(Clone, Debug)]
pub struct DesktopEnv {
    /// Where applications keep user configuration (`XDG_CONFIG_HOME`).
    pub config_home: PathBuf,
    /// Where applications keep user state (`XDG_STATE_HOME`).
    pub state_home: PathBuf,
    /// Directories searched for executables, in order.
    pub path: Vec<PathBuf>,
}

impl DesktopEnv {
    /// Reads the process environment. Returns `None` when no absolute home
    /// directory can be determined.
    pub fn from_process() -> Option<Self> {
        Self::from_vars(
            std::env::home_dir().as_deref(),
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("XDG_STATE_HOME").as_deref(),
            std::env::var_os("PATH").as_deref(),
        )
    }

    /// Applies the XDG rules to explicit values: an `XDG_*` value is used only
    /// when it is absolute, otherwise the directory falls back to a place under
    /// the absolute home directory.
    pub fn from_vars(
        home: Option<&Path>,
        xdg_config_home: Option<&OsStr>,
        xdg_state_home: Option<&OsStr>,
        path: Option<&OsStr>,
    ) -> Option<Self> {
        let home = home.filter(|home| home.is_absolute());
        let pick = |xdg: Option<&OsStr>, fallback: &str| {
            xdg.map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .or_else(|| home.map(|home| home.join(fallback)))
        };
        Some(Self {
            config_home: pick(xdg_config_home, ".config")?,
            state_home: pick(xdg_state_home, ".local/state")?,
            path: std::env::split_paths(path.unwrap_or_default())
                .filter(|dir| dir.is_absolute())
                .collect(),
        })
    }

    /// Finds an executable by file name in [`DesktopEnv::path`]. Names with a
    /// path separator are never accepted.
    pub fn find_executable(&self, name: &str) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return None;
        }
        self.path
            .iter()
            .map(|dir| dir.join(name))
            .find(|candidate| is_executable_file(candidate))
    }
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}
