# Changelog

All notable changes to Shell Modoro are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While the version is below 1.0.0, a minor release can include breaking changes;
they are listed under **Changed** or **Removed** and called out in the entry.

## [Unreleased]

## [0.3.1] - 2026-12-16

### Fixed

- Worked time includes the focus that is running or paused. `task show`,
  `task list --json` (`focus_seconds`) and the TUI task list and details no
  longer stay at the previous total until the interval ends. Reading it does
  not advance the timer, a focus that has run past its duration counts at most
  its duration, and a running focus is not a completed Pomodoro. Below one
  minute the text shows seconds, for example `45s`. The JSON keys are
  unchanged.

### Changed

- With `auto_advance` on, the TUI says when the next interval started by itself:
  `Auto-started break (auto-advance is on)` or
  `Auto-started focus: no task, s to assign`. Settings explains the effect when
  you toggle **Start next interval automatically**. At narrow widths the long
  line is shortened and `i` shows the full text. `auto_advance` itself works as
  before, and an automatic focus still has no task.
- The TUI uses color from the theme palette. Overdue dates are marked as an
  alert and dates due today as a warning, and the task details add the words
  `overdue` and `due today`. A task past its estimate shows `1 over` in the
  details. Focus, break and paused intervals have their own colors, projects and
  tags are colored, and the Stats and Settings values are colored, with on and
  off also shown as `[x] on` and `[ ] off`. Every color has a word or symbol
  that says the same thing.

## [0.3.0] - 2026-12-16

### Added

- Finish a focus early with `shell-modoro timer finish` or `v` in the TUI. The
  elapsed time is kept for the task as worked time, but it is not a completed
  Pomodoro and does not change the long break cadence.
- Move the rest of a running or paused focus to another task with
  `shell-modoro timer switch --task-id N` or `s` in the TUI. The time already
  worked stays with the previous task.
- Worked time per task. `task show` prints a `Worked:` line, `task show --json`
  and `task list --json` include `focus_seconds`, and the TUI shows it in the
  task details and, on terminals of 64 or more columns, in the task list.
- Statistics report a `finished_early` outcome, and the Estimates report
  includes `worked_seconds`.

### Changed

- Focus time and the totals by task, project and tag include finished-early
  time. Completed focus counts do not.
- The TUI asks before skipping a focus that has worked time. Skip and cancel
  confirmations say how much time would not count and point to `v`.
- Reopening a task in the TUI reports the time already logged. The timer panel
  explains how to move the rest of the focus after you complete the active task.
- Starting a timer while another interval is active explains whether to switch,
  finish, resume, skip or cancel.
- The profile schema is now 6. The first write upgrades a profile, and v0.2.0
  and earlier cannot open it afterwards. Backups exported by v0.2.0 restore in
  this version, but v0.2.0 cannot restore a backup with finished-early history.

## [0.2.0] - 2026-12-16

### Added

- A curl installer that verifies the release checksum and installs the Linux
  x86-64 executable in `~/.local/bin` by default. Run it again to upgrade.
- Optional Pomodoro estimates per task and reports comparing planned and
  completed focus intervals by task, project, and tag.
- Assign, reassign, or remove a task from a running or paused focus interval.
- Create projects and tags inside the task form. New names are saved with the task.
- Due date choices for today, tomorrow, a week, a month, a custom date, or no date.

### Changed

- New tasks in the TUI default to today. CLI tasks without `--due` have no date.
- The TUI groups pending and completed tasks, confirms completion of an active task,
  and describes each tab's shortcuts in its own help panel.
- Read-only commands can open earlier profiles. The first write records schema 5.

## [0.1.0] - 2026-12-16

First public release, for x86-64 Linux.

### Added

- Focus, short break and long break intervals that keep running when you close
  the terminal interface. A background worker owns the timer, and your
  profile is stored locally in SQLite.
- Tasks with a description, due date and priority, organized into projects and
  tags.
- Keyboard-driven terminal interface (`shell-modoro tui`) with tabs for tasks,
  projects, tags, statistics and settings. It includes a focus progress gauge
  whose color shifts as the interval nears its end, a marker on the task being
  worked on, and contextual help in settings.
- Statistics by day, week and month, with focus time broken down by project
  and by tag.
- Preferences for interval lengths, long break cadence, automatic advance to
  the next interval, notifications, sound, theme and start on login.
- Command-line interface for scripts and AI agents, with structured JSON output
  (`--json`) on every command and an isolated profile via `--data-dir`.
- History of past intervals (`shell-modoro history`) and portable JSON backup
  and restore (`shell-modoro data export` and `import`).
- Optional desktop integrations: a systemd user service, an Omarchy timer
  plugin and a Waybar module (`shell-modoro integration`).
- An agent skill that documents the CLI for AI assistants.
- Release bundle with a statically linked x86-64 Linux binary and a
  `SHA256SUMS` file. It needs no Rust or Git installation.

[Unreleased]: https://github.com/crisak/shell-modoro/compare/v0.3.1...HEAD
[0.3.1]: https://github.com/crisak/shell-modoro/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/crisak/shell-modoro/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/crisak/shell-modoro/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/crisak/shell-modoro/releases/tag/v0.1.0
