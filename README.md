# Shell Modoro

A Pomodoro timer for Linux with a keyboard-driven terminal interface and a CLI
for scripts and AI agents. Organize tasks into projects and tags, run focus and
break intervals in the background, and review your history and statistics. Your
profile is stored locally in SQLite.

![Shell Modoro terminal interface showing an active focus interval, tasks, and today's statistics](docs/images/shell-modoro-tui.png)

## Install

You need Linux, Git, [Rust installed through rustup](https://rustup.rs/), and a
C compiler and linker. On Debian or Ubuntu, the `build-essential` package
provides the C tools. The repository pins the Rust toolchain and builds SQLite
with the application.

```sh
git clone https://github.com/crisak/shell-modoro.git
cd shell-modoro
cargo install --locked --path .
shell-modoro --version
```

If the command is missing after installation, add Cargo's binary directory
(`$HOME/.cargo/bin` by default) to your `PATH`. To upgrade, run
`git pull --ff-only` in the checkout, then repeat the install command.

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
| `s` / `n` | Start focus on the selected task / start the next interval |
| `p` / `r` | Pause / resume on the Tasks tab |
| `S` / `c` | Skip / cancel on the Tasks tab |
| `?` / `q` | Show help / quit |

You can also run a focus session entirely from the command line.

```sh
shell-modoro task add "Review pull requests"
shell-modoro task list
# Replace 1 with the ID printed by task add.
shell-modoro timer start --task-id 1
shell-modoro timer status
shell-modoro stats day
```

Omit `--task-id` to start focus without a task. By default, focus lasts 25
minutes, a short break lasts 5 minutes, and every fourth completed focus earns
a 15-minute break. Start the pending interval with `shell-modoro timer start`,
or enable automatic advance. A skipped interval queues the next phase. A
canceled interval returns the timer to idle. Only completed focus intervals
count toward the long break.

## Settings and desktop integration

```sh
shell-modoro config show
shell-modoro config set focus_minutes 30
shell-modoro config set auto_advance true
```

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

Copy the [Shell Modoro skill](skills/shell-modoro/) to an agent's skills
directory to teach it this workflow. Codex can load it from
`~/.agents/skills/` and Claude Code from `~/.claude/skills/`.

## Compatibility and contributing

Shell Modoro targets Linux. The terminal workflow and Omarchy widget have been
tested on Linux. The Waybar assets were tested with command output fixtures.
Cross-device sync, phone alerts, and support for macOS and Windows are future work.

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup, checks, and commit
conventions.

## License

Shell Modoro is available under the [MIT License](LICENSE).
