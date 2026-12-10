# Quality Guidelines

## 1. Scope

`genicon` renders brand SVGs into committed icon assets. The crate-level `#![allow(clippy::print_stdout, clippy::expect_used, clippy::unwrap_used, reason = "command-line tool: prints progress and stops on errors")]` is the documented exception to the workspace lints.

## 2. Required Patterns

- Inputs are the two SVGs in `crates/app/assets/brand/`; the output list is exactly the one in the `//!` block (ico, 32 px, 96 px, installer bitmaps).
- Rendering is deterministic: fixed sizes, scale factors and transparency; no fonts or system text.
- Outputs are committed; a change to an SVG or to this tool must regenerate and commit them together.

## 3. Error and Output Conventions

- A missing input or a failed render prints the path and exits non-zero; do not write a partial asset.
- Progress goes to stdout; there is no `log` facade in this tool.

## 4. Review Checklist

- `git status` shows the regenerated binaries next to the source change.
- The 40 px-and-below design comes from `arke-small.svg`, not the detailed SVG.
- `cargo run -p genicon` from a clean checkout reproduces the same files.

## Reference Files

- `tools/genicon/src/main.rs` — input/output mapping and render parameters.
