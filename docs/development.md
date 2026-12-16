# Development contracts

These contracts cover the first application slices. Ask the coordinator to
review changes that affect more than one owner.

## Entry points and profiles

The binary owns argument parsing and presentation. The library owns profile
selection and shared use cases. Commands accept a
global `--data-dir <path>`. Otherwise use the absolute `XDG_DATA_HOME` path or
fall back to `$HOME/.local/share`, under a `shell-modoro` subdirectory. Store the
profile database as `shell-modoro.sqlite3`. Resolving a profile does not touch the
filesystem. `doctor` inspects an existing database in read-only mode.

The JSON envelope has three keys. `version` is the response schema version,
`data` holds the command payload on success, and `error` is null on success
or contains a machine-readable `code` and human-readable `message` on failure.
On failure `data` is null and the process exits nonzero. Syntax errors use
status 2. Print exactly one JSON document to stdout in JSON mode, and preserve
the standard text for `--help` and `--version`.

## Storage ownership

Storage owns SQLite opening and migrations. Use SQLite's `user_version` for
schema versioning, a single transaction to check and migrate the schema, foreign
keys on every connection, WAL for writable databases, and a bounded busy
timeout. Open a missing database only on an explicit write path. Read-only
opening must never initialize the schema. Reject unsupported schema versions
without changing them. Create new profile directories and database files with
private permissions on Linux and preserve permissions on existing paths.

The first migration creates `projects` with a positive SQLite integer ID and
a unique name. Automatically assigned IDs are never reused after deletion. An
application write trims surrounding whitespace and rejects an empty name.
Name comparisons are case-sensitive. Later migrations add task relationships,
preferences, timer state and history. Storage runs all pending migrations in
one transaction. Older binaries reject a newer schema.

## Timer ownership

The timer domain is a pure state machine. It owns phases `focus`,
`short_break` and `long_break`, states `idle`, `running`, `paused` and
`waiting`, and results `completed`, `canceled`, `skipped` and `finished_early`. The session
module owns task eligibility, the time source, persistence and the notification queue. Use
`Duration` for lengths and caller-supplied elapsed time for transitions.

Start from idle with focus or from waiting with its pending phase. Snapshot the
duration and long-break cadence for the interval. Pause preserves the remaining
time, resume continues it, and running or paused state blocks another start.
Cancel returns to idle. Skip from an active focus proposes a short break, and
skip from a break proposes focus. Skip and cancel produce their respective
results without counting a completed focus. Only an elapsed interval produces a
completed result. A finished or skipped break proposes focus. A completed focus
proposes a long break at the snapshotted cadence, using the committed count of
completed foci plus this completion. Otherwise it proposes a short break.
The session module starts the pending phase explicitly or automatically after
recording completion. A durable checkpoint lets the worker restore a paused
interval when a boot has ended.

A running or paused focus with elapsed time can finish early. The result
`finished_early` keeps the elapsed time as worked focus on the interval's task
but is not a completed focus, so counts, the long-break cadence and estimate
progress read only `completed`. Finishing early proposes a short break and
queues no notification. Zero elapsed time is rejected in favor of cancel, and a
break, idle or waiting state is rejected.

Switching moves the rest of a running or paused focus to another task. With
nothing elapsed it only replaces the task, like assign. Otherwise one
transaction closes the interval as `finished_early` for its current task and
continues the remaining time as a new focus for the target task with the same
status, cadence and clock, zero accumulated time and fresh segments. When the
continuation runs out it completes normally for the target task. Assign keeps
replacing the task of the whole interval. Statistics add `finished_early` time
to focus time and report the outcome additively. Schema version 6 adds an index
for worked focus time, and older binaries reject it.

A task's `focus_seconds` adds the focus that is running or paused to its closed
worked time: the accumulated time plus, while running, the open segment, capped
at the interval duration. Breaks, waiting, idle and a focus without a task add
nothing, and `completed_focus_count` stays completed-only. The addition is a
pure read of `timer_state` in the same read snapshot as the history, so it never
completes or advances the timer, and a closing focus is counted once from
history. `catalog::show_task_at` and `catalog::list_tasks_at` take an explicit
clock; `show_task` and `list_tasks` use the system clock. Text output prints
worked time below one minute in seconds, such as `45s`.

Use defaults of 25, 5 and 15 minutes with a long break every four completed foci.
Reject zero durations and zero cadence. Invalid transitions leave the prior
state unchanged. The session module commits the transition and its history
record together.
