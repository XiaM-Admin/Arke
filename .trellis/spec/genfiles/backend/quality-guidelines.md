# Quality Guidelines

## 1. Scope

`genfiles` is a single-file developer tool for manual benchmarks; it never ships and never touches user data. The crate-level `#![allow(clippy::print_stdout, clippy::print_stderr, clippy::expect_used, reason = "CLI tool: printing to the console and aborting on errors is intended")]` is the documented exception to the workspace lints.

## 2. Safety Rules

- Create and delete only under `std::env::temp_dir()`.
- Cleanup may delete only a directory containing `.arke-genfiles-marker`; check the marker before any removal.
- Do not follow links out of the generated folder; do not remove a name supplied on the command line directly.

## 3. Error and Output Conventions

- Errors print a short reason to stderr and exit non-zero; no `Result` plumbing is required for a tool this small.
- Progress and the final count go to stdout.
- No `log` facade: this tool is not part of the app's support log.

## 4. Review Checklist

- The marker check is still the only path to deletion.
- No absolute user path is hard-coded.
- Default count and `--images`/`--clean` behavior still match the `//!` usage block.
- `cargo lint` accepts the crate with its documented allow.

## Reference Files

- `tools/genfiles/src/main.rs` — usage, marker constant, generation and cleanup.
