# Contributing to Shell Modoro

## Make a change

Fork [Shell Modoro on GitHub](https://github.com/crisak/shell-modoro), clone
your fork, and create a branch from `main`. Keep each pull request focused on
one change. Describe what changed and include the checks you ran. For TUI or
desktop changes, include screenshots when they help illustrate the behavior.
For bug reports, include your Linux distribution, the output of
`shell-modoro --version`, and steps to reproduce with a disposable profile.

Record every change a user can notice in [CHANGELOG.md](CHANGELOG.md) under
`## [Unreleased]`, in the same pull request. Group entries as **Added**,
**Changed**, **Deprecated**, **Removed**, **Fixed** or **Security**, and write
them for people who use the app, not for people who read the code. Call out
anything that breaks existing usage, such as a renamed command or a profile
migration. To release, move the entries under a new `## [x.y.z] - YYYY-MM-DD`
heading and update the links at the end of the file.

## Development setup

Install Rust through [rustup](https://rustup.rs/) and a C toolchain on Linux.
The repository pins Rust and requests rustfmt and Clippy in
[`rust-toolchain.toml`](rust-toolchain.toml). On a host that uses mise, prefix
the commands below with `mise exec rust@1.100.1 --`.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Use disposable directories for every profile exercised in development.

```sh
profile="$(mktemp -d)"
cargo run --locked -- --data-dir "$profile" doctor
rm -rf -- "$profile"
```

## Working with agents

Codex reads [`AGENTS.md`](AGENTS.md). Claude Code imports it through
[`CLAUDE.md`](CLAUDE.md). Resolve the Orca executable for your session as
described by the installed Orca skills, then read its version-matched
`orca-cli` and `orchestration` guides. Verify the agent, model and effort in
Orca's catalog before dispatch.

The coordinator assigns a starting commit on `main`, owned files, acceptance
criteria and a verification command. Use separate Orca worktrees for
independent changes. Bring contract and dependency decisions to the coordinator
through Orca. Report a result with commit IDs, checks and unresolved issues.
The coordinator verifies reports before starting dependent work.

## Git

Use a short-lived branch for each assignment and keep `main` as the integration
branch. The coordinator integrates reviewed commits in order, using a
fast-forward when appropriate. Preserve other work and leave unintegrated
worktrees in place.

Make each commit a small, focused, buildable unit for one specific task; split
unrelated changes into separate commits. Use title-only Conventional Commits
in English, such as `feat(timer): add pause transition`. Write an imperative
subject of up to 72 characters. Omit the body, footers and trailers. Cover the
change with the smallest relevant checks.

## Release bundle

On Linux, install `musl-tools` (or a compatible musl C compiler), the
`x86_64-unknown-linux-musl` Rust target, Python 3, binutils (`readelf`), GNU tar and gzip. Build the
same bundle as the release workflow from the repository root:

```sh
rustup target add x86_64-unknown-linux-musl
./scripts/package-release.sh v0.1.0
(cd dist && sha256sum -c SHA256SUMS)
```

The tag argument must exactly match the Cargo package version with a `v`
prefix. The script builds with the lockfile, checks the packaged CLI using a
disposable profile, and writes the archive and checksum to `dist/`. Publishing
is performed by the tag-triggered workflow after the build job succeeds.
