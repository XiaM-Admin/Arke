# Directory Structure

## Overview

`arke-app` is the GPUI binary (`crates/app/src/main.rs`), the Windows integration layer and every screen. There is no `lib.rs`: `main.rs` declares all modules.

UI code runs on the GPUI main thread and must not perform file-system, Shell, network or blocking work; background services report through `flume` channels handled in `handle_event` (`crates/app/src/explorer.rs`, module comment).

## Layout

```text
crates/app/
├── src/main.rs              # CLI entry, window creation, all `mod` declarations
├── src/explorer.rs          # one pane: toolbar, file list, status bar
├── src/explorer_*.rs        # Explorer inherent-impl split by topic, mounted with #[path]
├── src/workspace.rs         # window root: frame, sidebar, tabs, panes
├── src/workspace_*.rs       # Workspace inherent-impl split by topic, mounted with #[path]
├── src/win.rs, win_*.rs     # Windows integration
├── src/shell_host.rs, thumb_host.rs, video_host.rs, pdf_host.rs  # separate-process hosts
├── src/tests_*.rs, tests.rs # headless GPUI tests, one file per feature
├── locales/app.yml          # all UI strings (en, zh-CN, zh-TW)
└── assets/                  # brand SVGs, icons, fonts
```

## Module Organization

- **Entry and process lifecycle**: `main.rs`, `instance.rs`, `resident.rs`, `session.rs`, `tray.rs`, `update*.rs`, `uninstall.rs`, `elevation.rs`, `paths.rs`, `build_info.rs`, `crashlog.rs`.
- **Window root**: `workspace.rs` + `workspace_*.rs` (sidebar, tabs, tab drag/move, home, navigation, settings, backup, report, saved workspaces, welcome, what's new).
- **One pane**: `explorer.rs` + `explorer_*.rs` (view, menu, preview, ops, path bar, toolbar, top bar, tree, columns, details, dnd, drag-hold, filters, groups, icons, layout, marquee, scope, search-select, sizes, sort options, op center, shelf, similar, cloud, compare, confirm, checks, markdown, office, localized names).
- **Windows platform**: `win.rs` + `win_*.rs` (Shell file operations, Recycle Bin, context menu, drag image, virtual drop, registry/folder handler, jump list, icons, cloud placeholders, dev notify, power, PPID, HTTP, PDF, picker, purge, in-use detection, bin usage/evict).
- **Settings and persisted state**: `settings.rs`, `prefs.rs`, `saved_workspaces.rs`, `workspace_settings*.rs`, `search_history.rs`, `video_positions.rs`, `quick_access.rs`.
- **Media and previews**: `media.rs`, `media_budget.rs`, `thumb_host.rs`, `video_host.rs`, `vlc.rs`, `vlc_runtime.rs`, `pdf_host.rs`, `pdf_runtime.rs`, `pdf_session.rs`, `pdfium.rs`.
- **External interfaces**: `api.rs` (`WM_COPYDATA` and `--api` JSON), `external.rs`, `external_pipe.rs`, `shell_host.rs`.
- **Shared UI toolkit**: `text_input.rs`, `popup.rs`, `palette.rs`, `scrollbar.rs`, `splitter.rs`, `slider.rs`, `spring.rs`, `motion.rs`, `press_guard.rs`, `theme.rs`, `a11y.rs`, `keynav.rs`, `commands.rs`.

## Where New Code Goes

- A new Explorer feature adds a method to the matching `explorer_<topic>.rs`, mounted in `explorer.rs` as `#[path = "explorer_<topic>.rs"] mod <topic>;`. Do not keep growing `explorer.rs`.
- A window-level feature (tab, sidebar, settings page) goes in the matching `workspace_<topic>.rs`.
- Direct Win32 calls go in `win_*.rs`; `explorer_*` / `workspace_*` call a safe wrapper.
- A feature that needs its own process gets a `*_host.rs` entry (`--shell-host`, `--thumb-host`); third-party DLLs never load into the app process.
- A user-visible string is added to `locales/app.yml` for all three locales; no literals in widgets.
- Tests go in `tests_<feature>.rs` next to the feature, headless GPUI, named after the behaviour.

## Naming Conventions

- Files stay flat in `src/`; the prefix is the ownership boundary: `explorer_`, `workspace_`, `win_`, `tests_`, `*_host`.
- `#[path]`-mounted modules keep the parent file readable; a topic file never declares unrelated modules.
- Windows-only code lives in `win_*`; keep `#[cfg(windows)]` at the boundary so the rest stays readable.

## Reference Files

- `crates/app/src/explorer.rs` — pane ownership and the no-I/O-on-UI-thread rule.
- `crates/app/src/workspace.rs` — window, tabs, dual panes.
- `crates/app/src/main.rs` — every command-line mode, including the hidden hosts.
- `crates/app/src/api.rs` — the out-of-band JSON API that must not touch GPUI.
