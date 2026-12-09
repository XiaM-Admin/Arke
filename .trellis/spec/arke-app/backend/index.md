# Backend Development Guidelines

> Best practices for backend development in this project.

---

## Overview

This directory contains guidelines for backend development. Fill in each file with your project's specific conventions.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Startup & Relaunch Ordering](./startup-relaunch.md) | Relaunch ordering in `app_main`, internal flag placement/detection, warm-launch and listener rules, PPID reparent gate | Filled |
| [Folder Open Routing](./folder-open-routing.md) | Outside folder opens: dedupe-focus funnel (`open_target_in` → `focus_folder_showing`), flash rule, bypasses, takeover marks | Filled |
| [Media Hosts & Player Contracts](./media-hosts.md) | Out-of-process media hosts (thumb/video), Shell traits, frame ring, timeouts | Filled |
| [Image Clipboard Formats](./image-clipboard.md) | GPUI PNG/GIF formats vs Office's required CF_DIB, DIB shape, copying Quick Look pictures | Filled |
| [Settings JSON & Migrations](./settings-json.md) | Evolving settings.json: serde(other) enums, legacy-key migrations in both parse paths | Filled |
| [Everything as the Whole-PC Search Backend](./everything-search.md) | Everything IPC2 client (WM_COPYDATA wire, message pump, UIPI), GlobalSearch state machine/fallback, dm: local-ISO caveat, FakeEverything test pattern; computer search tab contract (computer_page flag, ExplorerEvent::ComputerSearch / LeaveComputerSearch, request_scope vs set_scope, singleton tab reuse, the scope-cycle round trip, cross-window move rules) | Filled |
| [Workspace Modals Tied to a Tab](./modal-dialogs.md) | Tab-scoped dialog lifetime (source release observer), submitting close gate, paste hook | Filled |
| [File-Op Results & Batch Undo](./file-ops-results.md) | RenameMany phases, failure surfacing, row accounting, split order, undo and search refresh | Filled |
| [Key Bindings & Windows Shifted Keys](./key-bindings.md) | `KeyBinding::new` vs `load`: Ctrl+Shift+digit/punctuation shortcuts only match through the platform mapper | Filled |
| [Directory Structure](./directory-structure.md) | Module organization and file layout | To fill |
| [Database Guidelines](./database-guidelines.md) | ORM patterns, queries, migrations | To fill |
| [Error Handling](./error-handling.md) | Error types, handling strategies | To fill |
| [Quality Guidelines](./quality-guidelines.md) | Deferred type-to-select, cache freshness, cancellation and isolated validation | Filled (directory browsing scope) |
| [Logging Guidelines](./logging-guidelines.md) | Structured logging, log levels | To fill |

---

## How to Fill These Guidelines

For each guideline file:

1. Document your project's **actual conventions** (not ideals)
2. Include **code examples** from your codebase
3. List **forbidden patterns** and why
4. Add **common mistakes** your team has made

The goal is to help AI assistants and new team members understand how YOUR project works.

---

**Language**: All documentation should be written in **English**.
