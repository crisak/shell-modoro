# Changelog

All notable changes to Shell Modoro are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While the version is below 1.0.0, a minor release can include breaking changes;
they are listed under **Changed** or **Removed** and called out in the entry.

## [Unreleased]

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

[Unreleased]: https://github.com/crisak/shell-modoro/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/crisak/shell-modoro/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/crisak/shell-modoro/releases/tag/v0.1.0
