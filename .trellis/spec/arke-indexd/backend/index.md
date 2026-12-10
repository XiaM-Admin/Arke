# Backend Development Guidelines

> Conventions `arke-indexd` actually follows, written from the current code.

## Overview

`arke-indexd` is the optional NTFS index service plus the client the app links. Database guidance does not apply: the index is held in memory and rebuilt from the MFT and USN journal.

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | Service/client module split, wire protocol ownership | Filled |
| [Error Handling](./error-handling.md) | Per-request failure isolation, typed replies, SCM state | Filled |
| [Quality Guidelines](./quality-guidelines.md) | Total service loop, cancellable rebuilds, test safety | Filled |
| [Logging Guidelines](./logging-guidelines.md) | Service file log, level ceiling, no volume names | Filled |

## Maintenance

- Update a guide when the code changes the convention it states; do not describe aspirational patterns.
- Keep the guide list equal to the files in this directory; delete a guide that no longer applies instead of leaving it as a template.
- Keep the **Status** column honest: `Filled` only for text backed by real paths or tests.

**Language**: All documentation is written in **English**.
