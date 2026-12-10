# Backend Development Guidelines

> Conventions `arke-remote` actually follows, written from the current code.

## Overview

`arke-remote` implements SFTP, WebDAV and phone locations behind `arke_core::Fs`. Database guidance does not apply: connection and credential state lives in memory and the Windows Credential Manager.

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | `RoutingFs` split, transports, hub ownership | Filled |
| [Error Handling](./error-handling.md) | `RemoteError` taxonomy, localized text, auth vs offline | Filled |
| [Quality Guidelines](./quality-guidelines.md) | Blocking-only calls, timeouts, secrets, fake tests | Filled |
| [Logging Guidelines](./logging-guidelines.md) | `log` facade levels, no credentials or URLs with secrets | Filled |

## Maintenance

- Update a guide when the code changes the convention it states; do not describe aspirational patterns.
- Keep the guide list equal to the files in this directory; delete a guide that no longer applies instead of leaving it as a template.
- Keep the **Status** column honest: `Filled` only for text backed by real paths or tests.

**Language**: All documentation is written in **English**.
