# Directory Structure

## Overview

`genfiles` is a single-file developer tool that creates large test folders for manual benchmarks; it is not part of the shipped app.

## Layout

```text
tools/genfiles/src/main.rs
```

## Module Organization

- `main.rs` only: argument parsing, generation, cleanup, and reporting.

## Rules

- Create and delete only under `std::env::temp_dir()`.
- Cleanup deletes only directories that contain the `.arke-genfiles-marker` file; never a path without it.
- CLI tools may print and `expect`. The crate-level `#![allow(..., reason = "...")]` documents that exception; do not add more `allow`s without a reason.
- Generated folders are disposable test data; nothing here may touch a user's real profile.

## Reference Files

- `tools/genfiles/src/main.rs` — usage block, marker constant, generation modes.
