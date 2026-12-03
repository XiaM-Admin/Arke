# Current flow: a folder opened from outside

Code evidence gathered 2026-12-03. Anchors are `file:line` in the working tree.

## 1. Entry points that open a folder from outside

- A second `arke.exe <folder>` launch hands the path to the resident Arke over the named pipe
  (`crates/app/src/instance.rs:1-13`, `main.rs:566-621`); the resident answers through
  `serve` (`main.rs:1904-1912`) → `handle_open`.
- `handle_open` (`main.rs:1333-1355`): a plain folder request goes to
  `open_target_timed(Target::Folder(path), ...)`. `bench` / `--new-window` requests go to
  `open_in_front` (a window of its own) and must stay that way (`main.rs:1340-1341`).
- "Open folders in Arke" takeover (a folder launched through File Explorer's replaced launcher or
  a real Explorer window): `open_taken_over` (`main.rs:1151-1173`) → `open_target_in`.
  The early path marks the tab it opened (`Workspace::mark_early`,
  `workspace.rs:1893-1926`); a late Explorer window on it merges once
  (`merge_into_early_tab`, `main.rs:1180-1211`).
- "Show in folder": `Request::Select` → `select_items` (`main.rs:1516-1551`) searches the
  *active views* of all windows, else `open_target`.
- API `open` (`api.rs`, `--api '{"cmd":"open",...}'`): answered on the pipe thread, applied by
  `apply_api` (`main.rs:1955-1977`) → `Workspace::api_open` on a chosen window, else
  `open_target`. Scripted interface with its own `new_tab` flag; unchanged by this task.

## 2. Where the window/tab is chosen today

`open_target_in` (`main.rs:1240-1266`):

1. `tab_host(cx)` (`main.rs:1271-1280`) returns the last-used window only when the setting
   `single_window` is on (default on: `settings.rs:695-696`, `908`; label
   `locales/app.yml:3575-3586`).
2. `show_in_tab` → `Workspace::open_external` (`workspace.rs:1864-1891`) reuses a tab already
   showing the folder **in that one window** (`tab_showing`, `workspace.rs:1845-1862`), else
   opens a new tab there.
3. With `single_window` off (or no tab host) a new window opens
   (`open_explorer_window`, `main.rs:2247-2364`; front-window path 2312-2334).

`tab_showing` matches by `display_path` with `explorer::same_folder` (`workspace.rs:1852-1859`,
`explorer.rs:4700-4709`; local paths ignore case/separators, remote URLs compare exactly) and
skips panes under a page (Home/Settings/search) or the computer-search page.

## 3. Gaps this task closes

- Single window mode: the folder open in **another** window gets a duplicate tab in the last
  window (only the host window's tabs are checked).
- Multi-window mode (`single_window` off): every outside request opens a **new window**
  (`tests_windows.rs:214-233` pins this for a *new* folder).
- Takeover after the one-shot marks are used: a late Explorer window on an already-shown folder
  opens another window — `a_late_explorer_window_uses_the_early_tab_once`
  (`tests_windows.rs:299-348`, line 324-327 "opens as usual") and
  `two_quick_launches_each_get_their_own_merge` (`tests_windows.rs:353-400`) assert this on
  purpose (#285). Under the new contract these become: focus the window already showing it.

## 4. Existing pieces to reuse (do not reinvent)

- `tab_showing` — the per-window "already shows this folder" predicate.
- `Workspace::activate_pane` (`workspace.rs:2045-2061`) — brings tab + side forward and focuses.
- `Workspace::flash_tab` (`workspace.rs:1818-1825`; rendered as a fading accent overlay,
  `workspace_sidebar.rs:4731-4744`) — used when an outside open lands in a background tab.
- `open_external`'s select handling: `Explorer::select_in_folder` handles loaded *and* loading
  panes (`explorer.rs:2194-2226`).
- `window.activate_window()` (gpui-pre `window.rs:6891-6894`; restores minimized windows,
  precedent for focusing an existing window: `properties.rs:1395-1419`).
- `bring_to_front(hwnd, explorer_thread)` (`main.rs:1483-1487`, `win.rs:1965-1980`) — the
  Explorer-replacement foreground helper; takes the replaced Explorer thread as `also`.
- `window.is_window_active()` (gpui-pre `window.rs:3193-3196`) — foreground check.
- Window ordering: `last_window` / `pick_tab_host` (`main.rs:1461-1479`) —
  `LastActiveWindow` (`workspace.rs:96-98`, set from `session::activated`, `workspace.rs:890-895`,
  `session.rs:54-67`) else the newest window.

## 5. Test evidence and harness

- `tests_windows.rs` is the routing suite ("single window mode routing what other programs and a
  second `arke.exe` ask for"); helpers: `request()` (74-83), `taken_over()` (237-247),
  `workspaces()` (59-64), `tabs_of()` (67-72), `last_active()` (124-129),
  `opened_window()` (262-273), `until()` (249-259).
- `tab_flash_for_test` (`workspace.rs:1827-1830`) exposes the flash serial.
- In the gpui test platform `window.activate_window()` really activates: `set_active_window`
  deactivates the previous one and activates the new one on the foreground executor
  (`third_party/gpui-pre/src/platform/test/platform.rs:388-408`), so
  `is_window_active()` and `LastActiveWindow` are assertable after `run_until_parked`.
- `bring_to_front` is a no-op under test (no Win32 handle: `Explorer::owner_from`,
  `explorer_ops.rs:799-805`), so tests assert activation through `activate_window()` effects,
  not the Win32 call.
- Run tests with `cargo test -p arke-app --bin arke -- --test-threads=1 <filter>` (bin crate,
  no `--lib`; do not pipe through `tail`, it masks the exit status).

## 6. Cold-start edge (out of scope, recorded)

When no resident is running, the first request makes this process the resident and opens through
`open_explorer_window`, which may restore the last session around the asked folder
(`main.rs:2247-2364`; `open_session_windows`, `main.rs:1391-1444`). A session that already holds
the asked folder can still show it twice on that first request. Subsequent requests hit the
resident and are deduplicated. Left as a follow-up.
