use std::path::{Path, PathBuf};

pub fn database_path(data_dir: &Path) -> PathBuf {
    data_dir.join("shell-modoro.sqlite3")
}

pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}
