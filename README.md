# Shell Modoro

A Pomodoro timer for Linux with a keyboard-driven terminal interface and a CLI
for scripts and AI agents. Organize tasks into projects and tags, run focus and
break intervals in the background, and review your history and statistics. Your
profile is stored locally in SQLite.

![Shell Modoro terminal interface showing an active focus interval, tasks, and today's statistics](docs/images/shell-modoro-tui.png)

## Install or upgrade

Install the latest release for **x86-64 Linux** with one command:

```sh
curl -fsSL https://raw.githubusercontent.com/crisak/shell-modoro/main/install.sh | sh
```

The script downloads the release, verifies its SHA-256 checksum, and installs
`shell-modoro` into `~/.local/bin`. The binary is statically linked with musl
and needs no Rust or Git installation. Run the same command again to upgrade.
If your background worker is running, restart it after upgrading and before
making changes to the profile:

```sh
shell-modoro daemon stop && shell-modoro daemon start
```
To choose a version or directory, set the variables before `sh`:

```sh
curl -fsSL https://raw.githubusercontent.com/crisak/shell-modoro/main/install.sh |
  SHELL_MODORO_VERSION=v0.2.0 SHELL_MODORO_INSTALL_DIR="$HOME/bin" sh
```

To read the script before running it, download it first with
`curl -fsSLO https://raw.githubusercontent.com/crisak/shell-modoro/main/install.sh`,
then run `sh install.sh`.

### Install manually

If you prefer not to run the script, download a release from the
[releases page](https://github.com/crisak/shell-modoro/releases). The commands
below use `curl`, `sha256sum`, and `tar`. Set the version to the release you
want to install.

```sh
version=v0.2.0
archive="shell-modoro-$version-x86_64-unknown-linux-musl"
base="https://github.com/crisak/shell-modoro/releases/download/$version"
work=$(mktemp -d) &&
  cd "$work" &&
  curl -fLO "$base/$archive.tar.gz" &&
  curl -fLO "$base/SHA256SUMS" &&
  sha256sum -c SHA256SUMS &&
  tar -xzf "$archive.tar.gz" &&
  mkdir -p "$HOME/.local/bin" &&
  install -m 755 "$archive/shell-modoro" "$HOME/.local/bin/shell-modoro" &&
  "$HOME/.local/bin/shell-modoro" --version
```

Add `~/.local/bin` to `PATH` if needed. To upgrade, repeat these steps with the
new release version; the install command replaces the executable. Then return to
your home directory with `cd` and remove the temporary directory.

### Remove

To remove Shell Modoro, stop the worker and remove any integrations you
installed before deleting the executable:

```sh
shell-modoro daemon stop
# Run each applicable command if you installed that integration:
shell-modoro integration uninstall systemd
shell-modoro integration uninstall omarchy
shell-modoro integration uninstall waybar
rm -f "$HOME/.local/bin/shell-modoro"
```

Remove the skill directory you installed if no longer needed. Your profile is
preserved; delete it separately only if you no longer need its data.

## Start a focus session

Run `shell-modoro` in an interactive terminal to open the TUI. Press `a` to
add a task, enter its title, then press `Ctrl+S` to save. Select the task and
press `s` to start a focus interval. The worker keeps the timer running when
you quit the TUI.

| Key | Action |
| --- | --- |
| Arrow keys or `j` / `k` | Move through a list |
| `Tab` / `Shift+Tab` | Switch between Tasks, Projects, Tags, Stats, and Settings |
| `Enter` | Open the selected item |
| `Space` | Complete or reopen the selected task |
| `s` / `n` | Start or attach the selected task / start the next interval |
| `A` | Remove the task from an active focus |
| `p` / `r` | Pause / resume on the Tasks tab |
| `S` / `c` | Skip / cancel on the Tasks tab |
| `b` | Cycle between Overview, Projects, Tags, and Estimates on the Stats tab |
| `d` / `w` / `m` | Show the day, week, or month on the Stats tab |
| `?` / `q` | Show help for the current tab / quit |

In the task form, use the arrows to choose a due date and enter an optional
estimate in Pomodoros. New TUI tasks default to **Today**. Select **Project**
or **Tags** and press `n` to add a name. The new names are saved with the task.

You can also run a focus session entirely from the command line.

```sh
shell-modoro task add "Review pull requests" --estimate 3 --due tomorrow
shell-modoro task list
# Replace 1 with the ID printed by task add.
shell-modoro timer start --task-id 1
shell-modoro timer status
shell-modoro stats week --by project
shell-modoro stats week --by tag
shell-modoro stats week --by estimate
```

Omit `--task-id` to start focus without a task. By default, focus lasts 25
minutes, a short break lasts 5 minutes, and every fourth completed focus earns
a 15-minute break. Start the pending interval with `shell-modoro timer start`,
or press `n` in the TUI. When a focus interval is pending, press `s` to start
it for the selected task. A skipped interval queues the next phase. A
canceled interval returns the timer to idle. Only completed focus intervals
count toward the long break.

To attach a task to a running or paused focus, select it in the TUI and press
`s`, or run `shell-modoro timer assign --task-id 1`. Press `A` or run
`shell-modoro timer assign --clear` to remove the association. The whole
interval is credited to its final task. Reopen a completed task before
assigning it to focus.

Each project and tag is recorded when a focus interval starts. If a task has
multiple tags, its full focus time counts under each tag. Earlier sessions
without recorded tags appear under **No tag**.

The Estimates report compares the latest estimate to all completed focus for
each estimated task completed during the selected period. A positive
difference means the work took more Pomodoros than planned. Projects and tags
in this report use the task's current labels.

## Settings and desktop integration

```sh
shell-modoro config show
shell-modoro config set focus_minutes 30
shell-modoro config set auto_advance false
```

The timer waits for you to start the next interval by default. In Settings,
turn on **Start next interval automatically** or set `auto_advance` to
`true` to start the next focus or break automatically. A focus interval
started automatically has no associated task. In the TUI, select a setting
to read its description or press `i` for a pop-up. Press `w` to save or
`Esc` to discard edits.

The default interruption policy counts time while the computer is suspended
or off. The worker records an expired interval and delivers its alert when it
next runs. Set `interruption` to `pause` to exclude suspend time and recover
the last saved remaining time as paused after a reboot.

- **Alerts and sound.** The worker uses the Omarchy notification sender or
  `notify-send`, and an available local audio player such as `pw-play` or
  `paplay`. Disable either with `config set notification false` or
  `config set sound false`.
- **Start on login.** For the default profile, run
  `shell-modoro integration install systemd`, then
  `shell-modoro config set autostart true`. Use `daemon status` to check the
  worker, or `daemon stop` to stop it while preserving the current interval.
- **Omarchy.** Run `shell-modoro integration install omarchy`, then enable
  `shellmodoro.timer` in the Omarchy plugin controls. The TUI follows the
  active Omarchy palette by default.
- **Waybar.** Run `shell-modoro integration install waybar`, then follow the
  comments in the installed `config.jsonc` and `style.css` to add the module
  to your bar.

Run `shell-modoro doctor` to see your profile path, worker status and available
desktop tools. Run `shell-modoro integration status` for the installation
status of each desktop integration.

## Profiles and backups

The default profile is `$XDG_DATA_HOME/shell-modoro`, or
`~/.local/share/shell-modoro` when `XDG_DATA_HOME` is unset. Pass
`--data-dir <path>` to work with a different profile.

```sh
shell-modoro data export shell-modoro.json
shell-modoro --data-dir ./restored-profile data import shell-modoro.json --replace
```

Import replaces the selected profile and writes a recovery backup first.
Pause or cancel a running timer in the destination profile before importing.
A timer saved while running is restored as paused. Pass `--overwrite` when
you want an export to replace an existing file.

## Scripts and AI agents

```sh
shell-modoro task list --status pending --json
shell-modoro timer status --json
shell-modoro stats week --json
```

JSON responses include a schema `version`, `data`, and `error`. Check the
process exit status and read `error.code` to handle a failure. Use the IDs
returned by commands that create a task, project, or tag.

The repository includes an agent skill. Install the copy that matches your
installed version for either or both tools:

```sh
tag="v$(shell-modoro --version | awk '{ print $2 }')"
skill="https://raw.githubusercontent.com/crisak/shell-modoro/$tag/skills/shell-modoro/SKILL.md"
# Codex
mkdir -p "$HOME/.agents/skills/shell-modoro"
curl -fsSL "$skill" -o "$HOME/.agents/skills/shell-modoro/SKILL.md"
# Claude Code
mkdir -p "$HOME/.claude/skills/shell-modoro"
curl -fsSL "$skill" -o "$HOME/.claude/skills/shell-modoro/SKILL.md"
```

## Compatibility and contributing

Shell Modoro targets Linux. The terminal workflow and Omarchy widget have been
tested on Linux. The Waybar assets were tested with command output fixtures.
Cross-device sync, phone alerts, and support for macOS and Windows are future work.

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, checks, and commit
conventions.

## License

Shell Modoro is available under the [MIT License](LICENSE).
