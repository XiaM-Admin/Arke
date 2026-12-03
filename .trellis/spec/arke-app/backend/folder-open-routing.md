# Folder Open Routing (outside → window/tab)

Sources: `crates/app/src/main.rs` (`handle_open`, `open_target_in`, `focus_folder_showing`,
`open_taken_over`, `open_explorer_window`), `crates/app/src/workspace.rs`
(`open_external`, `focus_external`, `tab_showing`, `flash_tab`).

## 1. Scope / Trigger

Read before changing how a folder opened from **outside** Arke is routed to a window or tab:
the resident pipe (`Request::Open`), the shell folder handler/COM, "Open folders in Arke"
takeover, or "Show in folder" selection requests.

## 2. Contract: one funnel, dedupe first

Every plain folder open from outside funnels through `open_target_in`:

```
handle_open ─────────────┐
open_taken_over ─────────┤   open_target_in
select_items fallback ───┤   1. Target::Folder → focus_folder_showing (dedupe)
open_unchecked ──────────┘   2. else tab_host/show_in_tab (single window mode)
                             3. else open_explorer_window (new window)
```

- Step 1 (`focus_folder_showing` + `Workspace::focus_external`): if **any** window shows the
  folder (any tab, either split side, no page over it, `tab_showing` + `same_folder` rules),
  that window comes to the front on the folder's tab/side and nothing opens. Window preference:
  the last-used window when it shows the folder, else newest-first. The window is activated with
  `window.activate_window()` (restores minimized) plus `bring_to_front(window, explorer_thread)`
  and `cx.activate(true)`. `select` is applied there via `select_in_folder` (works for loading
  panes; empty `select` keeps the selection).
- Flash rule: the tab flashes **only** when the window is active and that tab+side is already
  the active one (`window.is_window_active()`); a request that merely switches a background tab
  or window does not flash.
- Dedupe does **not** apply to: `--new-window` (jump list, "Open in new window"), `--bench`,
  the integration API `open` (`api.rs` `apply_api` → `api_open`; the `open_target` fallback there
  is only reachable with zero windows), and in-app tab actions (`open_folder_tab`, Duplicate tab,
  sidebar "Open in new tab"). They keep their old semantics on purpose.
- Files: a file path argument never matches `tab_showing`; file opens are unchanged.

## 3. Takeover interplay (`win_takeover.rs`, #285)

- The early path opens (or now brings forward) a window/tab and `mark_early`s the active pane
  showing the folder; a late Explorer window on the same folder merges into that mark **once**
  (`merge_into_early_tab`). After the mark is used, further requests for the folder focus the
  existing window instead of opening another — the deliberate contract (2026-12,
  task `12-03-reuse-opened-folder`).
- The resident reply stays "handled" (`open_target_timed` returns `true` also on focus):
  the sending `arke.exe` exits as before; the 2 s ack timeout in `instance.rs` is untouched.

## 4. Validation & error matrix

| Condition | Result |
|---|---|
| Folder shown in any window | Focus that window/tab, flash if already in front, open nothing |
| Folder shown, window minimized | Restored and activated |
| Folder not shown anywhere | Old routing (tab in last window in single window mode, else new window) |
| Path differs only by case/separators/trailing slash | Treated as the same folder (local); remote URLs compare exactly |
| Window closes while being examined (`update` error) | Skipped; the search goes on |
| `--new-window` / `--bench` / API `open` / in-app actions | Dedupe bypassed, old behavior |

## 5. Tests (with assertion points)

`crates/app/src/tests_windows.rs` (run:
`cargo test -p arke-app --bin arke -- --test-threads=1 <filter>`):

- `opening_a_folder_shown_in_another_window_focuses_it` — window count, per-window tabs,
  `last_active(cx)`, active tab.
- `opening_a_folder_shown_already_with_single_window_off_focuses_it` — no third window with
  `single_window = false`.
- `asking_again_in_front_flashes_tab` — `tab_flash_for_test(ix)` is `Some` when in front,
  `None` when the request switched a background tab.
- `two_quick_launches_focus_the_first_window`, `a_late_explorer_window_uses_the_early_tab_once` —
  takeover marks merge once, then focus; no duplicate windows/tabs.
- The gpui test platform performs real activation switches on `window.activate_window()`
  (`third_party/gpui-pre/src/platform/test/platform.rs`), so `is_window_active()` and
  `LastActiveWindow` are assertable after `run_until_parked()`.

## 6. Wrong vs Correct

#### Wrong

```rust
// Checking only the window this request would otherwise land in:
if let Some(host) = tab_host(cx) && show_in_tab(cx, host, target, ..) { return ..; }
// → a folder open in another window gets a duplicate tab or a duplicate window.
```

#### Correct

```rust
// Dedupe across every window first; only then route as usual:
if let Target::Folder(path) = &target
    && let Some(window) = focus_folder_showing(cx, path, select, explorer_thread)
{
    return Some(window);
}
```

Also wrong: adding a second tab-reuse implementation. Reuse `tab_showing` (matching),
`activate_pane` (focus), `flash_tab` (reminder) and `select_in_folder` (selection) instead.
