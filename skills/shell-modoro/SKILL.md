---
name: shell-modoro
description: Manage tasks, projects, tags, focus timers, local history and preferences using the Shell Modoro command-line application. Use for Pomodoro workflows or structured reading and mutation of an existing Shell Modoro profile.
---

# Shell Modoro

Check `shell-modoro --version` and `shell-modoro --help`. Use the help for
the relevant command group when working with a different installed version.
Pass `--data-dir <path>` consistently when the user selects a profile.

Use `--json` and parse stdout. A successful response has `data` and a null
`error`. Check the exit status and `error.code` before using the result.
Capture newly created IDs from responses.

```sh
shell-modoro project add Work --json
shell-modoro tag add review --json
shell-modoro task add "Review the changes" --project 1 --tag 1 --json
shell-modoro task list --status pending --json
```

The example IDs are placeholders. Use the actual project and tag IDs from the
creation commands. Avoid repeating an add after a lost response. Query first
and check whether the original mutation succeeded.

Use the timer help to discover controls, query status before starting or
changing a timer, and use the returned task ID to attach a focus session.
For example, with an existing pending task:

```sh
shell-modoro timer status --json
shell-modoro timer start --task-id 1 --json
shell-modoro timer pause --json
shell-modoro timer resume --json
shell-modoro stats day --json
shell-modoro stats week --by tag --json
shell-modoro config set focus_minutes 30 --json
```

The duration change applies to the next interval.
Metrics JSON includes both `by_project` and `by_tag`. A focus interval with
multiple tags contributes its full focus time to each of them.
When a state conflict occurs, get the latest state and decide from that
response. Cancel stops the current interval. Skip marks it omitted and
proposes the next phase. Neither action counts as a completed focus.

Check configuration, history and statistics with their command group help.
Request user authorization before replacing a profile, deleting data or
changing desktop integrations. Import replaces profile data and emits the
path of a recovery backup.
