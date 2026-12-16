//! Desktop integration tests. Every test works in temporary directories with
//! stub executables: nothing reads or writes the real home, Omarchy
//! configuration, bar, themes, notification daemon or sound server.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use shell_modoro::desktop::DesktopEnv;
use shell_modoro::desktop::integration::{
    Action, FileState, InstallState, Installer, Operation, Target,
};
use shell_modoro::desktop::notify::{Notifier, NotifyError, SoundPlayer, clean_text};
use shell_modoro::desktop::theme::{Mode, Rgb, Theme, ThemeLoader, ThemeSource};
use tempfile::{TempDir, tempdir};

const INSTALL: Operation = Operation::Install {
    replace_modified: false,
};

fn isolated() -> (TempDir, DesktopEnv) {
    let temp = tempdir().unwrap();
    let env = DesktopEnv {
        config_home: temp.path().join("config"),
        state_home: temp.path().join("state"),
        path: vec![temp.path().join("bin")],
    };
    fs::create_dir_all(&env.config_home).unwrap();
    fs::create_dir_all(&env.state_home).unwrap();
    fs::create_dir_all(temp.path().join("bin")).unwrap();
    (temp, env)
}

/// Makes the desktop component look present by creating its config directory.
fn detect(env: &DesktopEnv, target: Target) {
    let dir = match target {
        Target::Omarchy => "omarchy",
        Target::Waybar => "waybar",
    };
    fs::create_dir_all(env.config_home.join(dir)).unwrap();
}

fn stub(dir: &Path, name: &str, script: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

// ---------------------------------------------------------------- environment

#[test]
fn xdg_values_must_be_absolute_and_fall_back_to_home() {
    let home = Path::new("/home/user");
    let env = DesktopEnv::from_vars(
        Some(home),
        Some(OsStr::new("relative/config")),
        None,
        Some(OsStr::new("/usr/bin:relative:/bin")),
    )
    .unwrap();
    assert_eq!(env.config_home, Path::new("/home/user/.config"));
    assert_eq!(env.state_home, Path::new("/home/user/.local/state"));
    assert_eq!(env.path, [PathBuf::from("/usr/bin"), PathBuf::from("/bin")]);

    let env = DesktopEnv::from_vars(
        Some(home),
        Some(OsStr::new("/xdg/config")),
        Some(OsStr::new("/xdg/state")),
        None,
    )
    .unwrap();
    assert_eq!(env.config_home, Path::new("/xdg/config"));
    assert_eq!(env.state_home, Path::new("/xdg/state"));

    assert!(DesktopEnv::from_vars(None, None, None, None).is_none());
}

#[test]
fn executable_lookup_rejects_paths_and_non_executables() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    stub(&bin, "tool", "exit 0");
    fs::write(bin.join("plain"), "data").unwrap();
    assert!(env.find_executable("tool").is_some());
    assert!(env.find_executable("plain").is_none());
    assert!(env.find_executable("../bin/tool").is_none());
    assert!(env.find_executable("").is_none());
}

// ---------------------------------------------------------------------- theme

const OMARCHY_COLORS: &str = r##"mode = "light"

accent = "#1e66f5"
selection = "#ccd0da"
muted = "#acb0be"
background = "#eff1f5"
foreground = "#4c4f69"   # trailing comment
red = "#D20F39"
yellow = '#df8e1d'
green = "#40a02b"
blue = "#1e66f5"
icon_mark = "#8839ef"
"##;

fn write_theme(env: &DesktopEnv, text: &str) -> PathBuf {
    let path = env.state_home.join("omarchy/current/theme/colors.toml");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

#[test]
fn colors_toml_parses_omarchy_shape() {
    let theme = Theme::parse_colors_toml(OMARCHY_COLORS).unwrap();
    assert_eq!(theme.mode, Mode::Light);
    assert_eq!(theme.background, Rgb(0xef, 0xf1, 0xf5));
    assert_eq!(theme.foreground, Rgb(0x4c, 0x4f, 0x69));
    assert_eq!(theme.accent, Rgb(0x1e, 0x66, 0xf5));
    assert_eq!(theme.red, Rgb(0xd2, 0x0f, 0x39));
    assert_eq!(theme.yellow, Rgb(0xdf, 0x8e, 0x1d));
}

#[test]
fn optional_keys_default_and_mode_follows_background() {
    let theme = Theme::parse_colors_toml(
        "background = \"#101010\"\nforeground = \"#eeeeee\"\naccent = \"#ff0000\"\n",
    )
    .unwrap();
    assert_eq!(theme.mode, Mode::Dark);
    assert_eq!(theme.green, Theme::BUILTIN.green);
    let light = Theme::parse_colors_toml(
        "background = \"#fafafa\"\nforeground = \"#111111\"\naccent = \"#ff0000\"\n",
    )
    .unwrap();
    assert_eq!(light.mode, Mode::Light);
}

#[test]
fn malformed_colors_are_rejected_instead_of_mixed() {
    let base = "background = \"#101010\"\nforeground = \"#eeeeee\"\naccent = \"#ff0000\"\n";
    for (name, text) in [
        ("empty", String::new()),
        (
            "missing accent",
            "background = \"#101010\"\nforeground = \"#eeeeee\"\n".into(),
        ),
        ("short hex", format!("{base}red = \"#f00\"\n")),
        ("named color", format!("{base}red = \"red\"\n")),
        ("not hex digits", format!("{base}red = \"#gg0000\"\n")),
        ("unquoted", format!("{base}red = #ff0000\n")),
        ("escape", format!("{base}red = \"\\u0023ff0000\"\n")),
        ("trailing junk", format!("{base}red = \"#ff0000\" extra\n")),
        ("duplicate key", format!("{base}accent = \"#00ff00\"\n")),
        ("no equals", format!("{base}garbage\n")),
        ("bad key", format!("{base}re d = \"#ff0000\"\n")),
    ] {
        assert!(
            Theme::parse_colors_toml(&text).is_err(),
            "{name} was accepted"
        );
    }
}

#[test]
fn keys_after_a_table_header_are_ignored() {
    let text = "background = \"#101010\"\nforeground = \"#eeeeee\"\naccent = \"#ff0000\"\n[other]\nred = \"nonsense\"\n";
    let theme = Theme::parse_colors_toml(text).unwrap();
    assert_eq!(theme.red, Theme::BUILTIN.red);
}

#[test]
fn fixed_sources_load_without_a_file() {
    let (_temp, env) = isolated();
    let palette = Theme {
        accent: Rgb(1, 2, 3),
        ..Theme::BUILTIN
    };
    assert_eq!(ThemeSource::Builtin.load(&env).unwrap(), Theme::BUILTIN);
    assert_eq!(ThemeSource::Palette(palette).load(&env).unwrap(), palette);
    let mut loader = ThemeLoader::new(ThemeSource::Palette(palette), env);
    assert_eq!(*loader.theme(), palette);
    assert!(!loader.refresh(Instant::now() + Duration::from_secs(60)));
}

#[test]
fn auto_uses_the_active_omarchy_theme_or_the_builtin_one() {
    let (_temp, env) = isolated();
    assert_eq!(ThemeSource::Auto.load(&env).unwrap(), Theme::BUILTIN);
    write_theme(&env, OMARCHY_COLORS);
    let theme = ThemeSource::Auto.load(&env).unwrap();
    assert_eq!(theme.background, Rgb(0xef, 0xf1, 0xf5));
}

#[test]
fn explicit_file_errors_are_reported_but_never_fail_the_loader() {
    let (temp, env) = isolated();
    let missing = temp.path().join("nope.toml");
    assert!(ThemeSource::File(missing.clone()).load(&env).is_err());
    let loader = ThemeLoader::new(ThemeSource::File(missing), env);
    assert_eq!(*loader.theme(), Theme::BUILTIN);
    assert!(loader.last_error().is_some());
}

#[test]
fn oversized_and_non_regular_files_are_rejected() {
    let (temp, env) = isolated();
    let big = temp.path().join("big.toml");
    fs::write(&big, "#".repeat(70_000)).unwrap();
    assert!(ThemeSource::File(big).load(&env).is_err());
    assert!(
        ThemeSource::File(temp.path().to_path_buf())
            .load(&env)
            .is_err()
    );
}

#[test]
fn loader_applies_changes_and_keeps_the_last_valid_palette() {
    let (_temp, env) = isolated();
    let path = write_theme(&env, OMARCHY_COLORS);
    let mut loader =
        ThemeLoader::new(ThemeSource::Auto, env).with_recheck(Duration::from_millis(0));
    let first = *loader.theme();
    assert_eq!(first.background, Rgb(0xef, 0xf1, 0xf5));
    assert!(loader.last_error().is_none());

    // No change on disk: no reread, no change reported.
    assert!(!loader.refresh(Instant::now()));

    // A new valid palette is applied.
    fs::write(&path, OMARCHY_COLORS.replace("#eff1f5", "#101820")).unwrap();
    assert!(loader.refresh(Instant::now()));
    let second = *loader.theme();
    assert_eq!(second.background, Rgb(0x10, 0x18, 0x20));

    // A broken file keeps the last valid palette and reports the problem.
    fs::write(&path, "background = \"#12\"\n").unwrap();
    assert!(!loader.refresh(Instant::now()));
    assert_eq!(*loader.theme(), second);
    assert!(loader.last_error().is_some());

    // Deleting the file also keeps it.
    fs::remove_file(&path).unwrap();
    assert!(!loader.refresh(Instant::now()));
    assert_eq!(*loader.theme(), second);

    // Recovery.
    fs::write(&path, OMARCHY_COLORS.replace("#eff1f5", "#202020")).unwrap();
    assert!(loader.refresh(Instant::now()));
    assert_eq!(loader.theme().background, Rgb(0x20, 0x20, 0x20));
    assert!(loader.last_error().is_none());
}

#[test]
fn loader_rereads_at_most_once_per_interval() {
    let (_temp, env) = isolated();
    let path = write_theme(&env, OMARCHY_COLORS);
    let mut loader =
        ThemeLoader::new(ThemeSource::Auto, env).with_recheck(Duration::from_secs(3600));
    fs::write(&path, OMARCHY_COLORS.replace("#eff1f5", "#101820")).unwrap();
    let now = Instant::now();
    assert!(!loader.refresh(now));
    assert_eq!(loader.theme().background, Rgb(0xef, 0xf1, 0xf5));
    assert!(loader.refresh(now + Duration::from_secs(3601)));
    assert_eq!(loader.theme().background, Rgb(0x10, 0x18, 0x20));
}

#[test]
fn loader_follows_a_replaced_theme_directory() {
    // Omarchy swaps the whole `theme` directory when the theme changes.
    let (_temp, env) = isolated();
    write_theme(&env, OMARCHY_COLORS);
    let mut loader = ThemeLoader::new(ThemeSource::Auto, env.clone()).with_recheck(Duration::ZERO);

    let current = env.state_home.join("omarchy/current");
    let next = current.join("theme.next");
    fs::create_dir_all(&next).unwrap();
    // Same length as the old file, so only the identity can tell them apart.
    fs::write(
        next.join("colors.toml"),
        OMARCHY_COLORS.replace("#eff1f5", "#e0e0e0"),
    )
    .unwrap();
    fs::rename(current.join("theme"), current.join("theme.old")).unwrap();
    fs::rename(&next, current.join("theme")).unwrap();

    assert!(loader.refresh(Instant::now()));
    assert_eq!(loader.theme().background, Rgb(0xe0, 0xe0, 0xe0));
}

#[test]
fn loader_follows_a_retargeted_symlink() {
    let (temp, env) = isolated();
    let a = temp.path().join("a.toml");
    let b = temp.path().join("b.toml");
    fs::write(&a, OMARCHY_COLORS).unwrap();
    fs::write(&b, OMARCHY_COLORS.replace("#eff1f5", "#e0e0e0")).unwrap();
    let link = temp.path().join("colors.toml");
    symlink(&a, &link).unwrap();
    let mut loader =
        ThemeLoader::new(ThemeSource::File(link.clone()), env).with_recheck(Duration::ZERO);
    assert_eq!(loader.theme().background, Rgb(0xef, 0xf1, 0xf5));

    fs::remove_file(&link).unwrap();
    symlink(&b, &link).unwrap();
    assert!(loader.refresh(Instant::now()));
    assert_eq!(loader.theme().background, Rgb(0xe0, 0xe0, 0xe0));
}

// ---------------------------------------------------------------- integration

fn files_below(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return found;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_below(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

#[test]
fn undetected_desktop_installs_nothing_and_is_not_an_error() {
    let (temp, env) = isolated();
    let installer = Installer::new(&env);
    for target in Target::ALL {
        let applied = installer.apply(target, INSTALL).unwrap();
        assert!(!applied.plan.detected);
        assert!(applied.plan.is_noop());
        assert_eq!(installer.status(target).state, InstallState::NotInstalled);
    }
    assert!(files_below(temp.path()).is_empty());
}

#[test]
fn planning_never_writes() {
    let (temp, env) = isolated();
    detect(&env, Target::Omarchy);
    let plan = Installer::new(&env).plan(Target::Omarchy, INSTALL);
    assert!(plan.changes.iter().all(|c| c.action == Action::Create));
    assert!(files_below(temp.path()).is_empty());
    let text = plan.to_string();
    for change in &plan.changes {
        assert!(text.contains(&change.path.display().to_string()));
    }
}

#[test]
fn omarchy_install_is_scoped_idempotent_and_leaves_other_config_alone() {
    let (_temp, env) = isolated();
    detect(&env, Target::Omarchy);
    let sibling = env
        .config_home
        .join("omarchy/plugins/other.plugin/manifest.json");
    fs::create_dir_all(sibling.parent().unwrap()).unwrap();
    fs::write(&sibling, "{}").unwrap();
    let shell_json = env.config_home.join("omarchy/shell.json");
    fs::write(&shell_json, "{\"layout\":1}").unwrap();

    let installer = Installer::new(&env);
    let applied = installer.apply(Target::Omarchy, INSTALL).unwrap();
    assert!(applied.backups.is_empty());

    let root = Target::Omarchy.root(&env);
    assert!(root.ends_with("omarchy/plugins/shellmodoro.timer"));
    let manifest = fs::read_to_string(root.join("manifest.json")).unwrap();
    assert!(manifest.contains("\"id\": \"shellmodoro.timer\""));
    for name in ["BarWidget.qml", "Status.js", "i18n/en.json"] {
        assert!(root.join(name).is_file(), "{name} missing");
    }
    assert_eq!(
        installer.status(Target::Omarchy).state,
        InstallState::Installed
    );

    // Nothing outside the plugin directory and our state changed.
    assert_eq!(fs::read_to_string(&sibling).unwrap(), "{}");
    assert_eq!(fs::read_to_string(&shell_json).unwrap(), "{\"layout\":1}");

    let again = installer.apply(Target::Omarchy, INSTALL).unwrap();
    assert!(again.plan.is_noop());
    assert!(
        again
            .plan
            .changes
            .iter()
            .all(|c| c.action == Action::Unchanged)
    );
}

#[test]
fn waybar_files_are_installed_with_an_executable_script() {
    let (_temp, env) = isolated();
    detect(&env, Target::Waybar);
    let installer = Installer::new(&env);
    installer.apply(Target::Waybar, INSTALL).unwrap();
    let root = Target::Waybar.root(&env);
    assert!(root.ends_with("shell-modoro/waybar"));
    let mode = fs::metadata(root.join("shell-modoro-waybar"))
        .unwrap()
        .permissions()
        .mode();
    assert!(mode & 0o100 != 0, "script must be executable by its owner");
    assert_eq!(
        fs::metadata(root.join("style.css"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0
    );
    // The user's own Waybar files are never created or edited.
    assert!(files_below(&env.config_home.join("waybar")).is_empty());
}

#[test]
fn personal_edits_survive_install_and_uninstall() {
    let (_temp, env) = isolated();
    detect(&env, Target::Waybar);
    let installer = Installer::new(&env);
    installer.apply(Target::Waybar, INSTALL).unwrap();
    let root = Target::Waybar.root(&env);
    let style = root.join("style.css");
    fs::write(&style, "/* my colors */\n").unwrap();
    assert_eq!(
        installer.status(Target::Waybar).state,
        InstallState::Modified
    );

    // Install keeps the edit.
    let kept = installer.apply(Target::Waybar, INSTALL).unwrap();
    assert!(
        kept.plan
            .changes
            .iter()
            .any(|c| c.path == style && c.action == Action::KeepModified)
    );
    assert_eq!(fs::read_to_string(&style).unwrap(), "/* my colors */\n");

    // Uninstall removes only what is ours.
    let removed = installer
        .apply(Target::Waybar, Operation::Uninstall)
        .unwrap();
    assert!(
        removed
            .plan
            .changes
            .iter()
            .any(|c| c.path == style && c.action == Action::KeepModified)
    );
    assert_eq!(fs::read_to_string(&style).unwrap(), "/* my colors */\n");
    assert!(!root.join("config.jsonc").exists());
    assert!(!root.join("shell-modoro-waybar").exists());
}

#[test]
fn replacing_an_edited_file_backs_it_up_first() {
    let (_temp, env) = isolated();
    detect(&env, Target::Waybar);
    let installer = Installer::new(&env);
    installer.apply(Target::Waybar, INSTALL).unwrap();
    let style = Target::Waybar.root(&env).join("style.css");
    let shipped = fs::read(&style).unwrap();
    fs::write(&style, "/* mine */\n").unwrap();

    let applied = installer
        .apply(
            Target::Waybar,
            Operation::Install {
                replace_modified: true,
            },
        )
        .unwrap();
    assert_eq!(applied.backups.len(), 1);
    assert_eq!(
        fs::read_to_string(&applied.backups[0]).unwrap(),
        "/* mine */\n"
    );
    assert!(applied.backups[0].starts_with(env.state_home.join("shell-modoro/desktop/backups")));
    assert_eq!(fs::read(&style).unwrap(), shipped);
    assert_eq!(
        installer.status(Target::Waybar).state,
        InstallState::Installed
    );
}

#[test]
fn uninstall_removes_only_owned_directories_and_the_record() {
    let (_temp, env) = isolated();
    detect(&env, Target::Omarchy);
    detect(&env, Target::Waybar);
    let installer = Installer::new(&env);
    installer.apply(Target::Omarchy, INSTALL).unwrap();
    installer.apply(Target::Waybar, INSTALL).unwrap();
    let plugins = env.config_home.join("omarchy/plugins");
    let user_file = env.config_home.join("shell-modoro/config.toml");
    fs::write(&user_file, "mine").unwrap();

    installer
        .apply(Target::Omarchy, Operation::Uninstall)
        .unwrap();
    installer
        .apply(Target::Waybar, Operation::Uninstall)
        .unwrap();

    assert!(!Target::Omarchy.root(&env).exists());
    assert!(plugins.is_dir(), "the shared plugin directory must stay");
    assert!(!Target::Waybar.root(&env).exists());
    assert_eq!(
        fs::read_to_string(&user_file).unwrap(),
        "mine",
        "other files in shell-modoro/ stay"
    );
    assert!(
        !env.state_home
            .join("shell-modoro/desktop/omarchy.manifest")
            .exists()
    );
    for target in Target::ALL {
        assert_eq!(installer.status(target).state, InstallState::NotInstalled);
    }
}

#[test]
fn uninstall_without_install_changes_nothing() {
    let (temp, env) = isolated();
    detect(&env, Target::Omarchy);
    let before = files_below(temp.path());
    let applied = Installer::new(&env)
        .apply(Target::Omarchy, Operation::Uninstall)
        .unwrap();
    assert!(applied.plan.is_noop());
    assert!(
        applied
            .plan
            .changes
            .iter()
            .all(|c| c.action == Action::Absent)
    );
    assert_eq!(files_below(temp.path()), before);
}

#[test]
fn a_symlinked_plugin_directory_is_never_written_through() {
    // For example a plugin directory linked to a development checkout.
    let (temp, env) = isolated();
    detect(&env, Target::Omarchy);
    let dev = temp.path().join("dev-checkout");
    fs::create_dir_all(&dev).unwrap();
    fs::write(dev.join("BarWidget.qml"), "my work").unwrap();
    let root = Target::Omarchy.root(&env);
    fs::create_dir_all(root.parent().unwrap()).unwrap();
    symlink(&dev, &root).unwrap();

    let installer = Installer::new(&env);
    assert_eq!(
        installer.status(Target::Omarchy).state,
        InstallState::Linked
    );
    for operation in [
        INSTALL,
        Operation::Install {
            replace_modified: true,
        },
        Operation::Uninstall,
    ] {
        let applied = installer.apply(Target::Omarchy, operation).unwrap();
        assert!(
            applied
                .plan
                .changes
                .iter()
                .all(|c| c.action == Action::KeepLinked)
        );
    }
    assert_eq!(
        fs::read_to_string(dev.join("BarWidget.qml")).unwrap(),
        "my work"
    );
    assert_eq!(files_below(&dev), [dev.join("BarWidget.qml")]);
    assert!(root.is_symlink());
}

#[test]
fn a_symlinked_file_is_replaced_by_nothing_and_its_target_is_untouched() {
    let (temp, env) = isolated();
    detect(&env, Target::Waybar);
    let root = Target::Waybar.root(&env);
    fs::create_dir_all(&root).unwrap();
    let outside = temp.path().join("dotfiles-style.css");
    fs::write(&outside, "dotfiles").unwrap();
    symlink(&outside, root.join("style.css")).unwrap();

    let installer = Installer::new(&env);
    let applied = installer.apply(Target::Waybar, INSTALL).unwrap();
    assert!(
        applied
            .plan
            .changes
            .iter()
            .any(|c| c.action == Action::KeepLinked)
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "dotfiles");
    assert!(root.join("style.css").is_symlink());
    assert!(
        root.join("config.jsonc").is_file(),
        "the other files still install"
    );
    assert_eq!(installer.status(Target::Waybar).state, InstallState::Linked);

    installer
        .apply(Target::Waybar, Operation::Uninstall)
        .unwrap();
    assert_eq!(fs::read_to_string(&outside).unwrap(), "dotfiles");
    assert!(root.join("style.css").is_symlink());
}

#[test]
fn a_partial_install_is_outdated_and_completes_on_install() {
    let (_temp, env) = isolated();
    detect(&env, Target::Omarchy);
    let installer = Installer::new(&env);
    installer.apply(Target::Omarchy, INSTALL).unwrap();
    let missing = Target::Omarchy.root(&env).join("Status.js");
    fs::remove_file(&missing).unwrap();
    let status = installer.status(Target::Omarchy);
    assert_eq!(status.state, InstallState::Outdated);
    assert!(
        status
            .files
            .contains(&(missing.clone(), FileState::Missing))
    );
    installer.apply(Target::Omarchy, INSTALL).unwrap();
    assert!(missing.is_file());
}

#[test]
fn shipped_state_keys_are_stable() {
    assert_eq!(Target::from_key("omarchy"), Some(Target::Omarchy));
    assert_eq!(Target::from_key("waybar"), Some(Target::Waybar));
    assert_eq!(Target::from_key("hyprland"), None);
    let keys: Vec<_> = [
        InstallState::NotInstalled,
        InstallState::Installed,
        InstallState::Outdated,
        InstallState::Modified,
        InstallState::Linked,
    ]
    .map(InstallState::key)
    .into();
    assert_eq!(
        keys,
        [
            "not_installed",
            "installed",
            "outdated",
            "modified",
            "linked"
        ]
    );
}

// ------------------------------------------------------------------- notifier

fn recorded_args(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn notifier_detection_prefers_omarchy_and_absence_is_none() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    assert!(Notifier::detect(&env).is_none());
    assert!(SoundPlayer::detect(&env).is_none());
    stub(&bin, "notify-send", "exit 0");
    assert!(
        Notifier::detect(&env)
            .unwrap()
            .program()
            .ends_with("notify-send")
    );
    stub(&bin, "omarchy-notification-send", "exit 0");
    assert!(
        Notifier::detect(&env)
            .unwrap()
            .program()
            .ends_with("omarchy-notification-send")
    );
    stub(&bin, "aplay", "exit 0");
    stub(&bin, "pw-play", "exit 0");
    assert!(
        SoundPlayer::detect(&env)
            .unwrap()
            .program()
            .ends_with("pw-play")
    );
}

#[test]
fn notification_text_is_passed_as_plain_arguments_without_a_shell() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    let out = temp.path().join("args");
    let pwned = temp.path().join("pwned");
    let script = format!("printf '%s\\n' \"$@\" > '{}'", out.display());
    stub(&bin, "notify-send", &script);
    let notifier = Notifier::detect(&env).unwrap();

    let hostile = format!(
        "$(touch {p}); `touch {p}`; <b>x</b> & more",
        p = pwned.display()
    );
    notifier
        .send("Focus done", &hostile, Duration::from_secs(5))
        .unwrap();

    assert!(!pwned.exists(), "text must never reach a shell");
    let args = recorded_args(&out);
    assert_eq!(
        &args[..4],
        ["--app-name", "Shell Modoro", "--", "Focus done"]
    );
    assert_eq!(args.len(), 5);
    assert!(args[4].starts_with("$(touch "));
    assert!(args[4].contains("&lt;b&gt;x&lt;/b&gt; &amp; more"));
}

#[test]
fn omarchy_sender_never_sees_option_shaped_text() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    let out = temp.path().join("args");
    let script = format!("printf '%s\\n' \"$@\" > '{}'", out.display());
    stub(&bin, "omarchy-notification-send", &script);
    let notifier = Notifier::detect(&env).unwrap();

    notifier
        .send("--help", "--exec", Duration::from_secs(5))
        .unwrap();
    let args = recorded_args(&out);
    assert_eq!(args[..2], ["--app-name", "Shell Modoro"]);
    assert!(
        !args.contains(&"--".to_owned()),
        "this sender has no -- terminator"
    );
    for text in &args[2..] {
        assert!(
            !text.starts_with('-'),
            "{text:?} could be read as an option"
        );
        assert!(text.ends_with("--help") || text.ends_with("--exec"));
    }
}

#[test]
fn clean_text_bounds_and_escapes() {
    assert_eq!(clean_text("a\u{0007}b\n\tc   d\r\n", 50), "a b c d");
    assert_eq!(
        clean_text("<img src=x> & y", 50),
        "&lt;img src=x&gt; &amp; y"
    );
    let long = clean_text(&"é".repeat(500), 10);
    assert_eq!(long.chars().count(), 10);
    assert!(long.ends_with('…'));
    assert!(clean_text("-rf", 10).starts_with('\u{a0}'));
    assert_eq!(clean_text("", 10), "");
}

#[test]
fn a_hung_helper_is_stopped_and_a_failing_one_is_reported() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    stub(&bin, "notify-send", "exec sleep 30");
    let notifier = Notifier::detect(&env).unwrap();
    let started = Instant::now();
    let error = notifier
        .send("x", "y", Duration::from_millis(300))
        .unwrap_err();
    assert!(matches!(error, NotifyError::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(5));

    stub(&bin, "notify-send", "exit 3");
    let error = notifier.send("x", "y", Duration::from_secs(5)).unwrap_err();
    assert!(matches!(error, NotifyError::Failed(Some(3))));

    fs::remove_file(bin.join("notify-send")).unwrap();
    let error = notifier.send("x", "y", Duration::from_secs(5)).unwrap_err();
    assert!(matches!(error, NotifyError::Spawn(_)));
}

#[test]
fn sound_player_takes_only_absolute_paths() {
    let (temp, env) = isolated();
    let bin = temp.path().join("bin");
    let out = temp.path().join("args");
    let script = format!("printf '%s\\n' \"$@\" > '{}'", out.display());
    stub(&bin, "canberra-gtk-play", &script);
    let player = SoundPlayer::detect(&env).unwrap();

    let error = player
        .play(Path::new("-evil.ogg"), Duration::from_secs(5))
        .unwrap_err();
    assert!(matches!(error, NotifyError::InvalidSoundPath));
    assert!(!out.exists());

    player
        .play(Path::new("/sounds/done.ogg"), Duration::from_secs(5))
        .unwrap();
    assert_eq!(recorded_args(&out), ["-f", "/sounds/done.ogg"]);
}

// ------------------------------------------------------- shipped bar assets

fn repo(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn tool(env: &DesktopEnv, names: &[&str], extra_dirs: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .find_map(|name| env.find_executable(name))
        .or_else(|| {
            extra_dirs
                .iter()
                .flat_map(|dir| names.iter().map(move |name| Path::new(dir).join(name)))
                .find(|path| path.is_file())
        })
}

fn waybar_output(stub_script: &str) -> Option<serde_json::Value> {
    let real = DesktopEnv::from_process()?;
    real.find_executable("jq")?;
    let (temp, _) = isolated();
    let bin = temp.path().join("bin");
    stub(&bin, "shell-modoro", stub_script);
    let path = std::env::join_paths(std::iter::once(bin).chain(real.path.iter().cloned())).unwrap();
    let output = Command::new("bash")
        .arg(repo("integrations/waybar/shell-modoro-waybar"))
        .env("PATH", path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "the script must never fail the bar"
    );
    Some(serde_json::from_slice(&output.stdout).expect("one JSON object"))
}

fn print_json(json: &str) -> String {
    format!("printf '%s\\n' '{json}'")
}

#[test]
fn waybar_script_renders_each_state_from_fixed_words() {
    let cases = [
        (
            r#"{"version":1,"data":{"status":"running","phase":"focus","remaining_seconds":1490,"task_id":3},"error":null}"#,
            "focus",
            "24:50",
            "Focus: 24:50 left (task 3)",
        ),
        (
            r#"{"version":1,"data":{"status":"running","phase":"long_break","remaining_seconds":65,"task_id":null},"error":null}"#,
            "break",
            "01:05",
            "Long break: 01:05 left",
        ),
        (
            r#"{"version":1,"data":{"status":"paused","phase":"short_break","remaining_seconds":300,"task_id":null},"error":null}"#,
            "paused",
            "05:00",
            "Short break paused: 05:00 left",
        ),
        (
            r#"{"version":1,"data":{"status":"idle","phase":null,"remaining_seconds":null,"task_id":null},"error":null}"#,
            "inactive",
            "",
            "Shell Modoro: no interval running",
        ),
        (
            r#"{"version":1,"data":{"status":"waiting","phase":"focus"},"error":null}"#,
            "inactive",
            "",
            "Shell Modoro: next interval is ready",
        ),
    ];
    for (json, class, time, tooltip) in cases {
        let Some(out) = waybar_output(&print_json(json)) else {
            eprintln!("skipped: jq is not installed");
            return;
        };
        assert_eq!(out["class"], class, "{json}");
        assert_eq!(out["alt"], class);
        assert_eq!(out["tooltip"], tooltip);
        assert!(out["text"].as_str().unwrap().ends_with(time), "{json}");
    }
}

#[test]
fn waybar_script_never_passes_process_text_to_the_bar() {
    let hostile = [
        r#"{"version":1,"data":{"status":"running","phase":"<b>x</b>","remaining_seconds":5,"task_id":1},"error":null}"#,
        r#"{"version":1,"data":{"status":"<img src=\"https://example.invalid/t\">","phase":"focus","remaining_seconds":5},"error":null}"#,
        r#"{"version":1,"data":{"status":"running","phase":"focus","remaining_seconds":-4},"error":null}"#,
        r#"{"version":1,"data":{"status":"running","phase":"focus","remaining_seconds":"90"},"error":null}"#,
        r#"{"version":1,"data":{"status":"running"},"error":null}"#,
        r#"{"version":1,"data":null,"error":{"code":"x","message":"<b>boom</b>"}}"#,
        "not json at all",
        "",
    ];
    for json in hostile {
        let Some(out) = waybar_output(&print_json(json)) else {
            eprintln!("skipped: jq is not installed");
            return;
        };
        assert_eq!(out["class"], "unavailable", "{json}");
        assert_eq!(out["tooltip"], "Shell Modoro: status unavailable");
    }
    // A bad task id never shows up; the rest of the reading still does.
    let out = waybar_output(&print_json(
        r#"{"version":1,"data":{"status":"running","phase":"focus","remaining_seconds":60,"task_id":"<b>"},"error":null}"#,
    ));
    if let Some(out) = out {
        assert_eq!(out["tooltip"], "Focus: 01:00 left");
    }
}

#[test]
fn waybar_script_bounds_output_and_a_missing_or_hung_cli() {
    let Some(out) = waybar_output("head -c 200000 /dev/zero | tr '\\0' 'a'") else {
        eprintln!("skipped: jq is not installed");
        return;
    };
    assert_eq!(out["class"], "unavailable");

    let started = Instant::now();
    let out = waybar_output("exec sleep 30").unwrap();
    assert_eq!(out["class"], "unavailable");
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "the wait must be bounded"
    );

    let out = waybar_output("exit 7").unwrap();
    assert_eq!(out["class"], "unavailable");
}

#[test]
fn waybar_example_files_are_well_formed() {
    let config = fs::read_to_string(repo("integrations/waybar/config.jsonc")).unwrap();
    let css = fs::read_to_string(repo("integrations/waybar/style.css")).unwrap();
    // The example must hold only fixed commands: no interpolation of timer data.
    assert!(config.contains("\"return-type\": \"json\""));
    assert!(config.contains("\"escape\": true"));
    assert!(config.contains("xdg-terminal-exec shell-modoro tui"));
    for class in ["focus", "break", "paused", "inactive", "unavailable"] {
        assert!(
            css.contains(&format!("#custom-shell-modoro.{class}")),
            "{class} is not styled"
        );
    }
    assert_eq!(css.matches('{').count(), css.matches('}').count());

    let real = DesktopEnv::from_process().unwrap();
    if real.find_executable("bash").is_some() {
        let status = Command::new("bash")
            .arg("-n")
            .arg(repo("integrations/waybar/shell-modoro-waybar"))
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[test]
fn omarchy_status_logic_passes_its_headless_checks() {
    let real = DesktopEnv::from_process().unwrap();
    let Some(qml) = tool(&real, &["qml6", "qml"], &["/usr/lib/qt6/bin"]) else {
        eprintln!("skipped: the Qt qml runtime is not installed");
        return;
    };
    let status = Command::new(qml)
        .arg(repo("tests/fixtures/status_test.qml"))
        .env("QT_QPA_PLATFORM", "offscreen")
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Status.js checks failed; run the qml file by hand for details"
    );
}
