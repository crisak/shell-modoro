# Development contracts

These contracts cover the first application slices. Ask the coordinator to
review changes that affect more than one owner.

## Entry points and profiles

The binary owns argument parsing and presentation. The library owns profile
selection and will expose shared use cases as they land. Commands accept a
global `--data-dir <path>`. Otherwise use the absolute `XDG_DATA_HOME` path or
fall back to `$HOME/.local/share`, under a `shell-modoro` subdirectory. Store the
profile database as `shell-modoro.sqlite3`. Resolving a profile or running
`doctor` does not create directories or open SQLite.

The JSON envelope has three keys. `version` is the response schema version,
`data` holds the command payload on success, and `error` is null on success
or contains a machine-readable `code` and human-readable `message` on failure.
On failure `data` is null and the process exits nonzero. Syntax errors use
status 2. Print exactly one JSON document to stdout in JSON mode, and preserve
the standard text for `--help` and `--version`.

## First storage migration

Storage owns SQLite opening and migrations. Use SQLite's `user_version` for
schema versioning, a single transaction to check and migrate the schema, foreign
keys on every connection, WAL for writable databases, and a bounded busy
timeout. Open a missing database only on an explicit write path. Read-only
opening must never initialize the schema. Reject unsupported schema versions
without changing them. Create new profile directories and database files with
private permissions on Linux and preserve permissions on existing paths.

The first migration creates `projects` with a positive SQLite integer ID and
a unique name. An application write trims surrounding whitespace and rejects an
empty name. Name comparisons are case-sensitive. The storage slice owns the
migration. Task relationships and project commands will extend it in subsequent
slices.

## First timer slice

The timer domain is a pure state machine. It owns phases `focus`,
`short_break` and `long_break`, states `idle`, `running`, `paused` and
`waiting`, and results `completed`, `canceled` and `skipped`. The app will
own task eligibility, the time source, persistence and notifications. Use
`Duration` for lengths and caller-supplied elapsed time for transitions.

Start from idle with focus or from waiting with its pending phase. Snapshot the
duration for a running interval. Pause preserves the remaining time, resume
continues it, and running or paused state blocks another start. Cancel returns
to idle. Skip from an active focus proposes a short break, and skip from a
break proposes focus. Skip and cancel produce their respective result without
counting a completed focus. Only an elapsed running interval produces a
completed result. A finished or skipped break proposes focus. A completed focus
proposes a long break at the configured cadence, using the committed count of
completed foci including this completion. Otherwise it proposes a short break.
Start the pending phase explicitly in this slice. Automatic advance and clock
recovery will use this contract when persistence is in place.

Use defaults of 25, 5 and 15 minutes with a long break every four completed foci.
Reject zero durations and zero cadence. Invalid transitions leave the prior
state unchanged. Returning a result from the domain does not write history;
the future shared case of use must commit the transition and result together.
