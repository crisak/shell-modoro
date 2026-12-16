//! Installation of the project's bar integrations.
//!
//! The files ship inside the binary, so `cargo install` is enough. Each target
//! owns an isolated directory and nothing else:
//!
//! * [`Target::Omarchy`]: the `shellmodoro.timer` shell plugin in the Omarchy
//!   plugin directory, which Omarchy discovers by itself. Adding the widget to
//!   the bar stays the user's step (`omarchy bar put`).
//! * [`Target::Waybar`]: an example module, script and style under
//!   `<config>/shell-modoro/waybar`, which the user opts into from their own
//!   Waybar config. No Waybar file is edited.
//!
//! [`Installer::plan`] lists exactly what a command would do without touching
//! the disk, and [`Installer::apply`] performs the same plan. A file that no
//! longer matches what was installed is the user's: it is kept on install and
//! on uninstall unless the caller asks to replace it, and then it is backed up
//! first. Symlinks and directories at an owned path are never written through.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::DesktopEnv;

/// Largest on-disk file inspected. Shipped files are far smaller, so anything
/// bigger was certainly edited.
const MAX_INSPECTED_BYTES: u64 = 1024 * 1024;
const MANIFEST_HEADER: &str = "shell-modoro-desktop-manifest 1";

struct Asset {
    rel: &'static str,
    bytes: &'static [u8],
    executable: bool,
}

const OMARCHY_ASSETS: &[Asset] = &[
    Asset {
        rel: "manifest.json",
        bytes: include_bytes!("../../integrations/omarchy/shellmodoro.timer/manifest.json"),
        executable: false,
    },
    Asset {
        rel: "BarWidget.qml",
        bytes: include_bytes!("../../integrations/omarchy/shellmodoro.timer/BarWidget.qml"),
        executable: false,
    },
    Asset {
        rel: "Status.js",
        bytes: include_bytes!("../../integrations/omarchy/shellmodoro.timer/Status.js"),
        executable: false,
    },
    Asset {
        rel: "i18n/en.json",
        bytes: include_bytes!("../../integrations/omarchy/shellmodoro.timer/i18n/en.json"),
        executable: false,
    },
];

const WAYBAR_ASSETS: &[Asset] = &[
    Asset {
        rel: "config.jsonc",
        bytes: include_bytes!("../../integrations/waybar/config.jsonc"),
        executable: false,
    },
    Asset {
        rel: "style.css",
        bytes: include_bytes!("../../integrations/waybar/style.css"),
        executable: false,
    },
    Asset {
        rel: "shell-modoro-waybar",
        bytes: include_bytes!("../../integrations/waybar/shell-modoro-waybar"),
        executable: true,
    },
];

/// A desktop component the project can integrate with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Omarchy,
    Waybar,
}

impl Target {
    pub const ALL: [Target; 2] = [Target::Omarchy, Target::Waybar];

    /// Stable lowercase name for CLI arguments and JSON.
    pub fn key(self) -> &'static str {
        match self {
            Self::Omarchy => "omarchy",
            Self::Waybar => "waybar",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.key() == key)
    }

    /// The directory this target owns.
    pub fn root(self, env: &DesktopEnv) -> PathBuf {
        match self {
            Self::Omarchy => env.config_home.join("omarchy/plugins/shellmodoro.timer"),
            Self::Waybar => env.config_home.join("shell-modoro/waybar"),
        }
    }

    /// Whether the desktop component looks present. Absence is not an error;
    /// an absent target is simply not installed.
    pub fn detected(self, env: &DesktopEnv) -> bool {
        let (program, config_dir) = match self {
            Self::Omarchy => ("omarchy-shell", "omarchy"),
            Self::Waybar => ("waybar", "waybar"),
        };
        env.find_executable(program).is_some() || env.config_home.join(config_dir).is_dir()
    }

    /// What the user does after installing, as plain text.
    pub fn next_step(self, env: &DesktopEnv) -> String {
        match self {
            Self::Omarchy => {
                "Add the widget to the bar with: omarchy bar put shellmodoro.timer --section right"
                    .to_owned()
            }
            Self::Waybar => format!(
                "Opt in from your Waybar config by following the comments in {}",
                self.root(env).join("config.jsonc").display()
            ),
        }
    }

    fn assets(self) -> &'static [Asset] {
        match self {
            Self::Omarchy => OMARCHY_ASSETS,
            Self::Waybar => WAYBAR_ASSETS,
        }
    }

    /// Directories removed on uninstall when they end up empty, deepest first.
    fn owned_dirs(self, root: &Path) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = self
            .assets()
            .iter()
            .filter_map(|asset| Path::new(asset.rel).parent())
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| root.join(parent))
            .collect();
        dirs.push(root.to_path_buf());
        if self == Self::Waybar {
            dirs.extend(root.parent().map(Path::to_path_buf));
        }
        dirs
    }
}

/// What a command does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    /// Install or update. `replace_modified` also replaces files the user
    /// changed, after backing them up.
    Install {
        replace_modified: bool,
    },
    Uninstall,
}

/// What happens to one file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Create,
    /// Replace an unmodified older copy of the shipped file.
    Update,
    /// Replace a file the user changed. Backed up first.
    Replace,
    Unchanged,
    Remove,
    /// Left alone because the user changed it.
    KeepModified,
    /// Left alone because the path is a symlink or not a regular file.
    KeepLinked,
    /// Nothing there to remove.
    Absent,
}

impl Action {
    fn writes(self) -> bool {
        matches!(self, Self::Create | Self::Update | Self::Replace)
    }

    fn backs_up(self) -> bool {
        matches!(self, Self::Update | Self::Replace)
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Replace => "replace",
            Self::Unchanged => "unchanged",
            Self::Remove => "remove",
            Self::KeepModified => "keep_modified",
            Self::KeepLinked => "keep_linked",
            Self::Absent => "absent",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Create => "create",
            Self::Update => "update (backs up the current file)",
            Self::Replace => "replace your edited copy (backs up the current file)",
            Self::Unchanged => "already up to date",
            Self::Remove => "remove",
            Self::KeepModified => "keep, you edited it",
            Self::KeepLinked => "keep, it is a symlink or not a regular file",
            Self::Absent => "not present",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub action: Action,
}

/// Everything one command would do for one target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub target: Target,
    pub operation: Operation,
    pub root: PathBuf,
    /// False when an install was skipped because the desktop component is absent.
    pub detected: bool,
    pub changes: Vec<Change>,
}

impl Plan {
    /// Whether applying the plan changes anything on disk.
    pub fn is_noop(&self) -> bool {
        !self
            .changes
            .iter()
            .any(|change| change.action.writes() || change.action == Action::Remove)
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verb = match self.operation {
            Operation::Install { .. } => "Install",
            Operation::Uninstall => "Uninstall",
        };
        writeln!(f, "{verb} {} in {}", self.target.key(), self.root.display())?;
        if !self.detected {
            return writeln!(f, "  skipped: {} was not detected", self.target.key());
        }
        for change in &self.changes {
            writeln!(f, "  {}: {}", change.path.display(), change.action)?;
        }
        Ok(())
    }
}

/// The result of [`Installer::apply`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Applied {
    pub plan: Plan,
    pub backups: Vec<PathBuf>,
}

/// State of one installed file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileState {
    Missing,
    Current,
    /// An unmodified copy from an older release.
    Outdated,
    Modified,
    Linked,
}

/// Overall state of a target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallState {
    NotInstalled,
    Installed,
    /// Some files are missing or from an older release; none are edited.
    Outdated,
    /// At least one file was edited by the user.
    Modified,
    /// At least one owned path is a symlink or not a regular file.
    Linked,
}

impl InstallState {
    pub fn key(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::Installed => "installed",
            Self::Outdated => "outdated",
            Self::Modified => "modified",
            Self::Linked => "linked",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Status {
    pub target: Target,
    pub detected: bool,
    pub root: PathBuf,
    pub state: InstallState,
    pub files: Vec<(PathBuf, FileState)>,
}

#[derive(Debug)]
pub struct IntegrationError {
    pub path: PathBuf,
    pub source: std::io::Error,
}

impl fmt::Display for IntegrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.source)
    }
}

impl std::error::Error for IntegrationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> IntegrationError + '_ {
    move |source| IntegrationError {
        path: path.to_path_buf(),
        source,
    }
}

/// What a path holds, for planning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Disk {
    Missing,
    Regular(u64),
    /// A symlink, a directory, an unreadable or oversized file, or a path
    /// below a symlinked directory.
    Other,
}

pub struct Installer<'a> {
    env: &'a DesktopEnv,
}

impl<'a> Installer<'a> {
    pub fn new(env: &'a DesktopEnv) -> Self {
        Self { env }
    }

    /// Reads the installed state. Never writes.
    pub fn status(&self, target: Target) -> Status {
        let root = target.root(self.env);
        let recorded = self.read_manifest(target);
        let files: Vec<(PathBuf, FileState)> = target
            .assets()
            .iter()
            .map(|asset| {
                let state = match inspect(&root, asset.rel) {
                    Disk::Missing => FileState::Missing,
                    Disk::Other => FileState::Linked,
                    Disk::Regular(digest) if digest == fnv1a(asset.bytes) => FileState::Current,
                    Disk::Regular(digest)
                        if recorded_digest(&recorded, asset.rel) == Some(digest) =>
                    {
                        FileState::Outdated
                    }
                    Disk::Regular(_) => FileState::Modified,
                };
                (root.join(asset.rel), state)
            })
            .collect();
        let has = |wanted: FileState| files.iter().any(|(_, state)| *state == wanted);
        let state = if has(FileState::Linked) {
            InstallState::Linked
        } else if has(FileState::Modified) {
            InstallState::Modified
        } else if files.iter().all(|(_, state)| *state == FileState::Missing) {
            InstallState::NotInstalled
        } else if files.iter().all(|(_, state)| *state == FileState::Current) {
            InstallState::Installed
        } else {
            InstallState::Outdated
        };
        Status {
            target,
            detected: target.detected(self.env),
            root,
            state,
            files,
        }
    }

    /// Lists what the operation would do. Never writes.
    pub fn plan(&self, target: Target, operation: Operation) -> Plan {
        let root = target.root(self.env);
        let detected = target.detected(self.env);
        let mut plan = Plan {
            target,
            operation,
            root: root.clone(),
            detected,
            changes: Vec::new(),
        };
        if !detected && matches!(operation, Operation::Install { .. }) {
            return plan;
        }
        let recorded = self.read_manifest(target);
        for asset in target.assets() {
            let disk = inspect(&root, asset.rel);
            let owned = |digest: u64| {
                digest == fnv1a(asset.bytes)
                    || recorded_digest(&recorded, asset.rel) == Some(digest)
            };
            let action = match (operation, disk) {
                (_, Disk::Other) => Action::KeepLinked,
                (Operation::Install { .. }, Disk::Missing) => Action::Create,
                (Operation::Install { .. }, Disk::Regular(digest))
                    if digest == fnv1a(asset.bytes) =>
                {
                    Action::Unchanged
                }
                (Operation::Install { .. }, Disk::Regular(digest)) if owned(digest) => {
                    Action::Update
                }
                (
                    Operation::Install {
                        replace_modified: true,
                    },
                    Disk::Regular(_),
                ) => Action::Replace,
                (
                    Operation::Install {
                        replace_modified: false,
                    },
                    Disk::Regular(_),
                ) => Action::KeepModified,
                (Operation::Uninstall, Disk::Missing) => Action::Absent,
                (Operation::Uninstall, Disk::Regular(digest)) if owned(digest) => Action::Remove,
                (Operation::Uninstall, Disk::Regular(_)) => Action::KeepModified,
            };
            plan.changes.push(Change {
                path: root.join(asset.rel),
                action,
            });
        }
        plan
    }

    /// Plans and performs the operation.
    pub fn apply(&self, target: Target, operation: Operation) -> Result<Applied, IntegrationError> {
        let plan = self.plan(target, operation);
        let mut backups = Vec::new();
        if plan.changes.is_empty() {
            return Ok(Applied { plan, backups });
        }
        match operation {
            Operation::Install { .. } => self.apply_install(&plan, &mut backups)?,
            Operation::Uninstall => self.apply_uninstall(&plan)?,
        }
        Ok(Applied { plan, backups })
    }

    fn apply_install(
        &self,
        plan: &Plan,
        backups: &mut Vec<PathBuf>,
    ) -> Result<(), IntegrationError> {
        let target = plan.target;
        let backup_dir = self.backup_dir(target);
        for (asset, change) in target.assets().iter().zip(&plan.changes) {
            if change.action.backs_up() {
                backups.push(backup_file(&change.path, &backup_dir.join(asset.rel))?);
            }
            if change.action.writes() {
                write_atomically(&change.path, asset.bytes, asset.executable)?;
            }
        }
        let owned: Vec<(&str, u64)> = target
            .assets()
            .iter()
            .zip(&plan.changes)
            .filter(|(_, change)| {
                matches!(
                    change.action,
                    Action::Create | Action::Update | Action::Replace | Action::Unchanged
                )
            })
            .map(|(asset, _)| (asset.rel, fnv1a(asset.bytes)))
            .collect();
        // Record what is ours even when nothing was written, so a lost record
        // is rebuilt by the next install. Files the user kept are not ours.
        if owned.is_empty() {
            return Ok(());
        }
        self.write_manifest(target, &owned)
    }

    fn apply_uninstall(&self, plan: &Plan) -> Result<(), IntegrationError> {
        for change in &plan.changes {
            if change.action == Action::Remove {
                fs::remove_file(&change.path).map_err(io_err(&change.path))?;
            }
        }
        // Only empty directories go; anything the user kept stays.
        for dir in plan.target.owned_dirs(&plan.root) {
            let _ = fs::remove_dir(&dir);
        }
        let manifest = self.manifest_path(plan.target);
        match fs::remove_file(&manifest) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(io_err(&manifest)(error))
            }
            _ => Ok(()),
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.env.state_home.join("shell-modoro/desktop")
    }

    fn manifest_path(&self, target: Target) -> PathBuf {
        self.state_dir().join(format!("{}.manifest", target.key()))
    }

    fn backup_dir(&self, target: Target) -> PathBuf {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        self.state_dir()
            .join("backups")
            .join(seconds.to_string())
            .join(target.key())
    }

    /// Digests recorded at install time. A missing or unreadable record means
    /// nothing is known, which makes every differing file count as edited.
    fn read_manifest(&self, target: Target) -> Vec<(String, u64)> {
        let Ok(text) = fs::read_to_string(self.manifest_path(target)) else {
            return Vec::new();
        };
        let mut lines = text.lines();
        if lines.next() != Some(MANIFEST_HEADER) {
            return Vec::new();
        }
        lines
            .filter_map(|line| {
                let (digest, rel) = line.split_once(' ')?;
                Some((rel.to_owned(), u64::from_str_radix(digest, 16).ok()?))
            })
            .collect()
    }

    fn write_manifest(
        &self,
        target: Target,
        owned: &[(&str, u64)],
    ) -> Result<(), IntegrationError> {
        let mut text = String::from(MANIFEST_HEADER);
        text.push('\n');
        for (rel, digest) in owned {
            text.push_str(&format!("{digest:016x} {rel}\n"));
        }
        write_atomically(&self.manifest_path(target), text.as_bytes(), false)
    }
}

fn recorded_digest(recorded: &[(String, u64)], rel: &str) -> Option<u64> {
    recorded
        .iter()
        .find(|(name, _)| name == rel)
        .map(|(_, digest)| *digest)
}

/// Classifies `root/rel` without following symlinks at the root, the parent
/// directory or the file itself.
fn inspect(root: &Path, rel: &str) -> Disk {
    let path = root.join(rel);
    let mut dirs = vec![root.to_path_buf()];
    if let Some(parent) = path.parent()
        && parent != root
    {
        dirs.push(parent.to_path_buf());
    }
    for dir in dirs {
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Disk::Other,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Disk::Missing,
            Err(_) => return Disk::Other,
        }
    }
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_INSPECTED_BYTES => {
            let mut bytes = Vec::new();
            match File::open(&path)
                .and_then(|file| file.take(MAX_INSPECTED_BYTES).read_to_end(&mut bytes))
            {
                Ok(_) => Disk::Regular(fnv1a(&bytes)),
                Err(_) => Disk::Other,
            }
        }
        Ok(_) => Disk::Other,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Disk::Missing,
        Err(_) => Disk::Other,
    }
}

/// FNV-1a, 64 bit. It tells apart "unchanged since install" from "edited";
/// it is not a security boundary, since anyone who can edit these files in
/// the user's config directory already controls them.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Copies `source` below `destination` choosing a name that is not taken.
fn backup_file(source: &Path, destination: &Path) -> Result<PathBuf, IntegrationError> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(io_err(parent))?;
    }
    let mut candidate = destination.to_path_buf();
    let mut n = 0;
    loop {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut out) => {
                let mut input = File::open(source).map_err(io_err(source))?;
                std::io::copy(&mut input, &mut out).map_err(io_err(&candidate))?;
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                n += 1;
                let mut name = destination.as_os_str().to_owned();
                name.push(format!(".{n}"));
                candidate = PathBuf::from(name);
            }
            Err(error) => return Err(io_err(&candidate)(error)),
        }
    }
}

/// Writes a sibling temporary file and renames it over `path`, so a reader
/// never sees half a file and a symlink at `path` is replaced, not followed.
fn write_atomically(path: &Path, bytes: &[u8], executable: bool) -> Result<(), IntegrationError> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent).map_err(io_err(parent))?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".shell-modoro-{}.tmp", std::process::id()));
    let temp = parent.join(name);
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if executable { 0o755 } else { 0o644 })
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(io_err(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_env() -> (tempfile::TempDir, DesktopEnv) {
        let temp = tempfile::tempdir().unwrap();
        let env = DesktopEnv {
            config_home: temp.path().join("config"),
            state_home: temp.path().join("state"),
            path: Vec::new(),
        };
        fs::create_dir_all(env.config_home.join("waybar")).unwrap();
        (temp, env)
    }

    #[test]
    fn digest_matches_published_fnv1a_vectors() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn an_unmodified_older_release_is_updated_with_a_backup() {
        let (_temp, env) = temp_env();
        let installer = Installer::new(&env);
        installer
            .apply(
                Target::Waybar,
                Operation::Install {
                    replace_modified: false,
                },
            )
            .unwrap();

        // Pretend the installed style.css came from an older release: the
        // record holds the digest of the bytes now on disk.
        let style = Target::Waybar.root(&env).join("style.css");
        fs::write(&style, "/* older release */\n").unwrap();
        let manifest = installer.manifest_path(Target::Waybar);
        let recorded = fs::read_to_string(&manifest).unwrap();
        let shipped = format!("{:016x} style.css", fnv1a(Target::Waybar.assets()[1].bytes));
        let older = format!("{:016x} style.css", fnv1a(b"/* older release */\n"));
        assert!(recorded.contains(&shipped));
        fs::write(&manifest, recorded.replace(&shipped, &older)).unwrap();

        assert_eq!(
            installer.status(Target::Waybar).state,
            InstallState::Outdated
        );
        let applied = installer
            .apply(
                Target::Waybar,
                Operation::Install {
                    replace_modified: false,
                },
            )
            .unwrap();
        assert!(
            applied
                .plan
                .changes
                .iter()
                .any(|c| c.path == style && c.action == Action::Update)
        );
        assert_eq!(applied.backups.len(), 1);
        assert_eq!(
            fs::read_to_string(&applied.backups[0]).unwrap(),
            "/* older release */\n"
        );
        assert_eq!(fs::read(&style).unwrap(), Target::Waybar.assets()[1].bytes);
        assert_eq!(
            installer.status(Target::Waybar).state,
            InstallState::Installed
        );
    }

    #[test]
    fn a_lost_record_is_rebuilt_by_install() {
        let (_temp, env) = temp_env();
        let installer = Installer::new(&env);
        installer
            .apply(
                Target::Waybar,
                Operation::Install {
                    replace_modified: false,
                },
            )
            .unwrap();
        fs::remove_file(installer.manifest_path(Target::Waybar)).unwrap();
        installer
            .apply(
                Target::Waybar,
                Operation::Install {
                    replace_modified: false,
                },
            )
            .unwrap();
        assert!(installer.manifest_path(Target::Waybar).is_file());
    }
}
