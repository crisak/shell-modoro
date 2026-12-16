# Shell Modoro

An agent-first Pomodoro timer for Linux, built in Rust. The project is in early
development. The current executable exposes environment diagnostics.

## Build and run

With [rustup](https://rustup.rs/) and a C toolchain installed, run from the
repository root.

```sh
cargo build --locked
cargo run --locked -- --help
cargo run --locked -- doctor --json
```

Use `--data-dir <path>` to select an isolated profile. See
[CONTRIBUTING.md](CONTRIBUTING.md) for local checks and the development workflow.
