# Tool Guidelines

> Conventions `xtask` actually follows, written from the current code.

## Overview

The release tool behind `cargo xtask`: changesets, versioning, changelogs, licenses, packaging and publishing. It uses `anyhow` and prints progress to stdout; it has no database or logging framework.

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | Command dispatch, changesets, locale helpers | Filled |
| [Quality Guidelines](./quality-guidelines.md) | `anyhow`/`ExitCode`, secrets, destructive-step rules, tests | Filled |

## Maintenance

- Update a guide when the code changes the convention it states; do not describe aspirational patterns.
- Keep the guide list equal to the files in this directory; delete a guide that no longer applies instead of leaving it as a template.

**Language**: All documentation is written in **English**.
