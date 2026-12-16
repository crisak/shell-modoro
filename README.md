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
  SHELL_MODORO_VERSION=v0.3.1 SHELL_MODORO_INSTALL_DIR="$HOME/bin" sh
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
version=v0.3.1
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
| `s` / `n` | Start the selected task, or move the rest of an active focus to it / start the next interval |
| `A` | Remove the task from the whole active focus |
| `p` / `r` | Pause / resume on the Tasks tab |
| `v` | Finish the focus early and keep its time on the Tasks tab |
| `S` / `c` | Skip / cancel on the Tasks tab. Neither keeps the time worked |
| `b` | Cycle between Overview, Projects, Tags, and Estimates on the Stats tab |
| `d` / `w` / `m` | Show the day, week, or month on the Stats tab |
| `?` / `q` | Show help for the current tab / quit |

The TUI takes its colors from the theme palette, and every color has a word or
symbol that says the same thing. A task due today is marked in the warning
color and an overdue task in the alert color, and the task details add
`due today` or `overdue`. A task past its estimate shows, for example,
`2/1 (1 over)` in the details. Focus, break and paused intervals have their own
colors next to their `▶` and `‖` markers, projects and tags have colors, and
the Stats and Settings values are colored, with on and off also shown as
`[x] on` and `[ ] off`.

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

Starting a timer while another interval is active fails with a message that
says what to do: switch, finish or cancel a running or paused focus (resume
it if it is paused), or skip or cancel a break.

### Finish a focus early

When you stop before the interval ends, keep the time you worked. Press `v` on
the Tasks tab, or run `shell-modoro timer finish`, to end a running or paused
focus with its real elapsed time. The time is kept for the task and counts as
worked time in task totals and statistics. It is not a completed Pomodoro, so
it does not change the Pomodoro count, the progress against an estimate or the
long break cadence. The timer then waits on the next break. If no time has
elapsed, finishing fails and points to `timer cancel`.

Cancel and skip do not count the time worked in statistics. The TUI asks you
to confirm both, says how much time would not count and points to `v`.
Skipping a focus that has worked time also asks for confirmation.

### Switch the rest of a focus to another task

If you started a focus on the wrong task partway through, or the work moved to
another task, move the rest of the focus. In the TUI, press `s` on another
pending task while a focus is running or paused. From the command line, run
`shell-modoro timer switch --task-id 2`. The time already worked stays with
the previous task as finished-early time, and the same clock continues for the
new task. A paused focus stays paused. If no time has elapsed, switching
behaves like `timer assign`. When the continuation runs out, it counts as one
completed Pomodoro for the new task.

To correct a wrong selection instead, attach a task to a running or paused
focus with `shell-modoro timer assign --task-id 1`, or press `A` or run
`shell-modoro timer assign --clear` to remove the association. Assign
re-attributes the whole interval, including the time already worked, to its
final task. Use it to fix a mistake, and use switch to split the time between
tasks. Reopen a completed task before assigning it to focus or switching to it.

Completing the active task keeps its focus running. The timer panel then shows
`Task #N completed · s: move the rest to another task · v: finish early`.

### Worked time

`shell-modoro task show 1` prints a line such as
`Worked: 1h 35m, 3 pomodoros (3/4 estimated)`. The estimate part appears only
for a task with an estimate. `task show --json` and `task list --json` include
a `focus_seconds` field with the logged focus time, completed and finished
early, plus the focus that is running or paused now. The TUI task details show
the same time, the task list shows it on terminals that are at least 64
columns wide, and reopening a task in the TUI reports how much time is already
logged. Reading the time never advances the timer. A focus that has run past
its duration counts at most its duration, and a running focus is not a
Pomodoro until it completes. Below one minute the text shows seconds, such as
`Worked: 45s`.

Each project and tag is recorded when a focus interval starts. If a task has
multiple tags, its full focus time counts under each tag. Earlier sessions
without recorded tags appear under **No tag**.

Statistics report finished-early intervals as their own outcome,
`finished_early`. Focus time and the totals by task, project and tag include
finished-early time. Completed focus counts do not.

The Estimates report compares the latest estimate to all completed focus for
each estimated task completed during the selected period. A positive
difference means the work took more Pomodoros than planned. Finished-early
time does not change that comparison, and the JSON output reports it as
`worked_seconds`. Projects and tags in this report use the task's current
labels.

### Common flows

- **You finished early.** Press `v`, or run `shell-modoro timer finish`. The
  time stays with the task, and the timer waits on a break.
- **Continue the rest on another task.** Press `s` on the other task, or run
  `shell-modoro timer switch --task-id 2`. The time worked so far stays with the
  first task.
- **You picked the wrong task for the whole focus.** Run
  `shell-modoro timer assign --task-id 2`, or press `A` to remove the task.
  This re-attributes the whole interval.
- **You marked a task done by mistake.** Select it and press `Space` or `x`
  to reopen it, or run `shell-modoro task reopen 1`. Its logged time is kept.

## Settings and desktop integration

```sh
shell-modoro config show
shell-modoro config set focus_minutes 30
shell-modoro config set auto_advance false
```

The timer waits for you to start the next interval by default. In Settings,
turn on **Start next interval automatically** or set `auto_advance` to
`true` to start the next focus or break automatically. A focus interval
started automatically has no associated task. The TUI says when this happens:
`Auto-started break (auto-advance is on)` or
`Auto-started focus: no task, s to assign`. In the TUI, select a setting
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

The profile schema is version 6, which adds an index for worked time.
Read-only commands open an earlier profile without changing it. The first
command that writes upgrades the profile, and after that, v0.2.0 and earlier
cannot open it. Export a backup with `data export` before you upgrade if you
might go back. Backups exported by v0.2.0 restore in the current version.
A v0.2.0 install rejects a backup that contains finished-early intervals.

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
