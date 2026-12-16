use std::env;
use std::path::{Path, PathBuf};

/// Resolves the profile data directory without touching the filesystem.
pub fn data_dir(explicit: Option<&Path>) -> Result<PathBuf, &'static str> {
    if let Some(path) = explicit {
        if path.as_os_str().is_empty() {
            return Err("The data directory cannot be empty.");
        }
        return Ok(path.to_path_buf());
    }

    let base = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            env::home_dir()
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".local/share"))
        })
        .ok_or("Set XDG_DATA_HOME or pass --data-dir to select a profile.")?;

    Ok(base.join("shell-modoro"))
}
