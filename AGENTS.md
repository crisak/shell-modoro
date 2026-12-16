# Shell Modoro development

Shell Modoro is a Linux terminal Pomodoro app. Maintain one Rust package and one
executable, with shared application logic for the CLI, TUI and background
worker. Write code, product text, public documentation and commits in English.

## Start here

- Read [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks and the Orca workflow.
- `PLAN.md` is the coordinator's local implementation plan. Keep it outside the
  Git index, branches and pull requests. In an Orca worktree, use the assigned
  brief and the tracked contracts in [docs/development.md](docs/development.md).
  Ask the coordinator for missing requirements before making a contract change.
- Trace the entry point, rule owner, transaction and external effects before
  changing a product behavior. Add dependencies and modules when a real use
  case needs them.

## Product invariants

- Put application rules in the shared library. CLI, TUI and desktop integrations
  adapt inputs and outputs through the same use cases.
- SQLite is the source of truth. Enforce at most one active interval per profile
  and record each completion once. Derive counts from history. Reads must not
  cause timer transitions or create product records.
- Closing the UI must leave the timer running. Commit state before announcing
  success, and keep desktop effects outside the database transaction.
- Use an isolated data directory for tests. Keep personal data, backups,
  credentials and runtime artifacts out of Git.

## Worker boundaries

Work on the assigned files in an Orca-managed worktree. Ask the coordinator
before changing shared contracts, migrations you do not own, Cargo manifests,
lockfiles or crate entry points. The coordinator reviews and integrates into
`main`. Keep commits local and report their IDs, verification and open issues
through Orca.
