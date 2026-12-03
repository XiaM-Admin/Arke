# Reuse the window already showing an opened folder

## Goal

Opening the same folder again from outside — the shell (`start <folder>` / the folder handler),
the command line (`arke.exe <folder>`), or "Open folders in Arke" taking a folder over — never
shows it twice. The first request opens it; later requests bring the Arke window and tab already
showing that folder to the front (restoring it if minimized) and open nothing. When that window
and tab are in front already, the tab flashes so the repeated request is noticeable.

## Background — current behavior (details in research/current-flow.md)

- A second `arke.exe <folder>` is handed to the resident Arke over the named pipe
  (`crates/app/src/instance.rs`); repeated launches never start a second app instance.
- Plain folder opens go `handle_open` → `open_target_in` (`crates/app/src/main.rs:1240-1355`).
- Single window mode (setting, on by default) reuses a tab already showing the folder **only in
  the last-used window** (`Workspace::open_external`, `crates/app/src/workspace.rs:1864-1891`).
- Single window mode off: every outside request opens a new window.
- Takeover requests (`open_taken_over`) and "Show in folder" also go through `open_target_in`.
- #285's early-launch race tests deliberately allow an already-shown folder to open a second
  window once the one-shot marks are used (`crates/app/src/tests_windows.rs:299-400`).

## Requirements

- R1 — Dedupe before opening: a plain folder open request first looks for a window already
  showing that folder (any tab, either side of a split view, no page over it), in **every**
  window, regardless of the single window setting.
- R2 — When found: bring that window to the front, activate its tab and side showing the folder,
  restore it if minimized; when the request carries items to select, select them there. Open no
  tab and no window.
- R3 — When the window is in the foreground already with that tab and side active, flash the tab
  (the existing tab-flash animation) so the repeated request is visible.
- R4 — When not found, behavior is unchanged: a tab in the last-used window in single window
  mode, a new window otherwise.
- R5 — Scope of requests: every plain folder open from outside — `arke.exe <folder>`, the shell
  folder handler/COM activation, "Show in folder" selection requests, and the "Open folders in
  Arke" takeover (early path and late Explorer windows). Same-folder matching follows
  `explorer::same_folder` (local paths ignore case, separators and trailing slashes; remote URLs
  compare exactly).
- R6 — Explicit requests keep opening on their own and are not deduplicated: `--new-window`
  (Arke's "Open in new window", jump list), `--bench`, the integration API's `open` command, and
  in-app navigation ("Open in new tab", Duplicate tab).

## Acceptance criteria

- [ ] A folder already shown in any window: re-running the open (`start`, `arke.exe`, takeover)
      opens no new tab (single window mode) and no new window (multi-window mode); that window
      comes forward with the folder's tab and side active.
- [ ] Re-running while that window and tab are already in front: the tab flashes once more,
      nothing else changes.
- [ ] The found window was minimized: it is restored and activated.
- [ ] The folder sits in a background window or background tab: that one is focused; the
      last-used window gains no duplicate tab.
- [ ] Requests with items to select ("Show in folder", takeover selection) select those items
      in the found tab, also while it is still loading.
- [ ] Paths naming the same folder with different case, separators or a trailing slash match.
- [ ] `--new-window`, `--bench`, API `open`, and in-app tab actions behave exactly as before.
- [ ] The #285 race tests now assert the new contract: a late Explorer window on an
      already-shown folder focuses the existing window instead of opening another.
- [ ] New gpui tests in `tests_windows.rs` cover: dedupe in single window mode (folder in another
      window), dedupe with single window mode off, the flash when already in front, and the
      takeover path; the routing suite passes.
- [ ] A `minor` changeset with zh-TW/zh-CN text is recorded (`cargo xtask change`).

## Out of scope

- Files: opening a file path (a `.TXT` file rather than a folder) behaves as today.
- The cold-start edge: the very first request when no resident Arke is running may still restore
  a session that already holds the asked folder (documented in research/current-flow.md §6).
- API `open` (`new_tab` semantics for scripts).
- Home / Recycle Bin pages and searches.

## Key decisions (user, 2026-12-03)

- Dedupe globally across all windows, in both single-window and multi-window modes.
- Bring to front; flash the tab only when the window and that tab are in front already.
- Folders only (files unchanged).

## Open questions

None.
