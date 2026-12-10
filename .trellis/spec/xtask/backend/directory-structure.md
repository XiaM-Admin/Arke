# Directory Structure

## Overview

`xtask` is the release tool behind `cargo xtask`: changesets, version bump and changelogs, license regeneration, signing, packaging and publishing, plus locale-file helpers.

## Layout

```text
tools/xtask/src/
├── main.rs   # subcommand dispatch, build/publish/sign flows
├── notes.rs  # changeset records and the three CHANGELOG files
└── i18n.rs   # locale status / missing / merge
```

## Module Organization

- `main.rs` owns the CLI surface; its `//!` block is the authoritative command list.
- `notes.rs` owns `.changeset/*.md`, version calculation and changelog rendering.
- `i18n.rs` owns locale-file comparison and merge; it never edits the app's runtime behavior.
- Packaging writes only into `dist/`; publishing reads the repository from `release.toml`.

## Rules

- Subcommand functions return `anyhow::Result`; `main` maps them to `ExitCode` (failure is non-zero).
- Signing and publishing secrets come from the environment (`MINISIGN_SECRET_KEY`, `GITHUB_TOKEN`); never print them, never write them to files.
- Destructive steps (delete `dist/`, upload releases) run only in their explicit subcommands.
- A new subcommand is added to the `//!` command list and to `CONTRIBUTING.md` in the same change.

## Reference Files

- `tools/xtask/src/main.rs` — command list and the build/publish split.
- `tools/xtask/src/notes.rs` — changeset format and changelog generation.
- `.changeset/README.md` — the on-disk changeset format.
