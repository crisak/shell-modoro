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
proposes the next phase. Neither action counts as a completed focus, and
neither counts the time worked in statistics.

Choose the command that matches what happened to a running or paused focus:

```sh
shell-modoro timer finish --json
shell-modoro timer switch --task-id 2 --json
shell-modoro timer assign --task-id 2 --json
shell-modoro timer assign --clear --json
```

- `timer finish` ends the focus early and keeps its real elapsed time as
  worked time for its task (outcome `finished_early`). It is not a completed
  pomodoro: it does not raise the pomodoro count, the estimate progress or the
  long break cadence. The timer then waits on the next break. It fails when no
  time has elapsed; use `timer cancel` to discard that focus.
- `timer switch --task-id N` moves the rest of the focus to another pending
  task. The time already worked stays with the previous task as finished-early
  time, and the same clock continues for the new task. A paused focus stays
  paused. With no time elapsed it behaves like `timer assign`. If the
  continuation runs out, it counts as one completed pomodoro for the new task.
- `timer assign` and `timer assign --clear` correct the whole interval:
  they re-attribute all of it to one task or remove the task. Use them to fix
  a wrong selection, not to split time between tasks.
- Use `timer cancel` or `timer skip` only when the time should not count.
  Completing the active task does not stop its focus. Finish it, or switch the
  rest to another task.

Starting a timer while one is active fails with `timer_error` and a message that
names the options: switch, finish or cancel a running or paused focus (resume
a paused one), or skip or cancel a break. Query `timer status` first.

Task JSON includes `focus_seconds`, the logged focus time in seconds, completed
and finished early, plus the focus that is running or paused. Reading it never
advances the timer, it is capped at the interval duration, and a running focus
is not a completed pomodoro. `task show` prints
`Worked: 1h 35m, 3 pomodoros (3/4 estimated)`, with seconds such as `45s` below
one minute, and the estimate part appears only for a task with an estimate. In
stats JSON, `outcomes` includes `finished_early`. `focus_seconds` and the totals
in `by_task`, `by_project` and `by_tag` include finished-early time, while
`completed_focus` counts do not.
`stats --by estimate --json` reports `worked_seconds` next to `actual`, which
still counts completed pomodoros only.
Reopening a completed task keeps its logged time.
With `auto_advance` on, the next focus or break starts by itself, and an
automatic focus has no task. Use `timer assign --task-id N` to attach one.

Check configuration, history and statistics with their command group help.
Request user authorization before replacing a profile, deleting data or
changing desktop integrations. Import replaces profile data and emits the
path of a recovery backup.
