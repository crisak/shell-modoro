# Shell Modoro

An agent-first Pomodoro timer for Linux with a keyboard-driven TUI and a
structured CLI, built in Rust. Tasks, timer history and preferences are stored
locally in SQLite. The background worker keeps time and delivers completion
alerts after the interface closes.

## Install

Install [rustup](https://rustup.rs/) and a C toolchain, then run from the
repository root.

```sh
cargo install --locked --path .
shell-modoro --help
shell-modoro doctor
```

The profile uses `$XDG_DATA_HOME/shell-modoro` or
`~/.local/share/shell-modoro`. Pass `--data-dir <path>` to use another
profile. Build and test instructions are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Focus workflow

Run `shell-modoro tui` in a terminal or control a session through the CLI.
Query the current state before starting a timer. `skip` records a skipped
interval and advances to the next phase. `cancel` ends the current interval
and returns to idle. Completed focus counts come from completed intervals.

```sh
shell-modoro task add "Review pull requests"
shell-modoro task list
shell-modoro timer start --task-id 1
shell-modoro timer status
shell-modoro timer pause
shell-modoro timer resume
shell-modoro stats day
```

The task ID above is an example. Use the ID returned by `task add` or
`task list`. Run `shell-modoro config show` to view preferences. Focus lasts
25 minutes by default, short breaks last 5 minutes, and every fourth completed
focus earns a 15-minute break. With manual advance, start the next phase
explicitly. A completion is attributed to its local end date. Focus time is
split across the local periods it spans.

The default interruption policy counts time during suspend and power-off.
The worker processes any completed interval when it next runs. The pause
policy excludes suspension and recovers the last durable remaining time as
paused after a reboot. A sudden power loss can lose part of the final
checkpoint interval.

## Agents and backups

`--json` returns a versioned envelope on stdout with `data` and `error`.
Check the exit status and read `error.code` on a failed operation. Pass the
same `--data-dir` to all commands for the selected profile.

```sh
shell-modoro task add "Draft release notes" --json
shell-modoro task list --status pending --json
shell-modoro timer status --json
shell-modoro data export shell-modoro.json
shell-modoro --data-dir ./recovered data import shell-modoro.json --replace
```

Import replaces the selected profile after writing a recovery backup. Pause
or cancel a running timer first. Active timers imported from a backup are
paused. Use `--overwrite` to overwrite an existing export.

For agents that support skills, copy the complete
[`skills/shell-modoro`](skills/shell-modoro) directory to the agent's skill
directory. For example, Codex can load it from `~/.agents/skills/` and Claude
Code can load it from `~/.claude/skills/`.

## Linux desktop

The worker can run detached or as a systemd user service. The default profile
can install the unit with `shell-modoro integration install systemd` and
enable start-on-login with `shell-modoro config set autostart true`. Use
`shell-modoro daemon status` to check the current worker and
`shell-modoro daemon stop` to stop alerts until a worker starts again.

Install the Omarchy widget with `shell-modoro integration install omarchy`,
then enable `shellmodoro.timer` through the Omarchy plugin controls. For a
Waybar session, use `shell-modoro integration install waybar` and follow the
comments in the generated `config.jsonc` and `style.css`. These commands
install assets in user directories. `shell-modoro integration status` reports
what the application detected and installed. Set `bar` to `false` to hide the
indicator without removing its files.

Desktop alerts use `notify-send`; sound uses an available PipeWire,
PulseAudio or ALSA player. Delivery is retried a bounded number of times
after failures. A process crash between delivery and confirmation can
repeat an external alert. History records the interval once.

The application's timer and backup tests use disposable profiles. Test
desktop alerts and audio with your desktop session when installing the app.

Device sync, phone notifications, a desktop GUI and official macOS or
Windows support are future work.
