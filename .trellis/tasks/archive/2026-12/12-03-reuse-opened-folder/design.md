# Design — reuse the window already showing an opened folder

## 1. Boundaries

One new decision point, two small additions, no protocol or settings changes:

- `crates/app/src/main.rs` — `open_target_in` (the single funnel for outside folder opens)
  gains a cross-window dedupe step before its current "tab host / new window" logic. A new
  helper `focus_folder_showing` walks the workspace windows and focuses the one already showing
  the folder.
- `crates/app/src/workspace.rs` — a new `Workspace::focus_external(path, select, window, cx)`
  that reuses `tab_showing` / `activate_pane` / `flash_tab` / `select_in_folder` and reports
  whether this window shows the folder. All four exist; no new indexing or state.
- `crates/app/src/tests_windows.rs` — new tests; two #285 tests updated to the new contract.

Nothing changes in `instance.rs` (the resident pipe), `api.rs`, `settings.rs`, `win_takeover.rs`
or locales.

## 2. Data flow (after the change)

```
arke.exe <folder> / shell handler / takeover
        │  (resident pipe, unchanged)
        ▼
handle_open / open_taken_over / select_items fallback
        ▼
open_target_in(target, select, explorer_thread)
        │
        ├─ target is Folder and focus_folder_showing(cx, path, select, explorer_thread)
        │        │  true → done: that window is in front on the folder (flashed if it was
        │        │         in front already); nothing opened; resident replies "handled"
        │        ▼
        └─ else: current routing (tab_host/show_in_tab in single window mode, new window
                 otherwise)
```

`focus_folder_showing` (main.rs):

1. Collect `cx.windows()` downcast to `Workspace`.
2. Try the window used last (`LastActiveWindow`, as `last_window` does) first when it is among
   them, then the remaining windows newest-first (`pick_tab_host` ordering; `cx.windows()` is in
   creation order, `.rev()` is newest-first). First window whose `focus_external` returns true
   wins.
3. On success: `window.activate_window()` (restores a minimized window, gpui-level activation),
   `bring_to_front(window, explorer_thread)` (the existing Explorer-replacement foreground
   helper; `explorer_thread` is `None` for plain requests), `cx.activate(true)`, and
   `log::info!` the target and window. Return `Some(handle)`.
4. A window that fails to update (closing) is skipped and the search continues.

`Workspace::focus_external` (workspace.rs), mirroring `open_external`'s found-tab branch:

```rust
pub(crate) fn focus_external(
    &mut self, path: &Path, select: Vec<Arc<str>>, window: &mut Window, cx: &mut Context<Self>,
) -> bool {
    let Some((tab, pane)) = self.tab_showing(path, cx) else { return false };
    let in_front = self.active == tab
        && self.tabs[tab].active_pane == pane
        && window.is_window_active();
    self.activate_pane(tab, pane, window, cx);
    if !select.is_empty() {
        self.active_view().update(cx, |e, cx| e.select_in_folder(path, select, cx));
    }
    if in_front { self.flash_tab(tab, cx); }
    true
}
```

## 3. Contracts and edge cases

- Matching: `tab_showing` — pages over a pane and the computer-search page do not count; local
  paths match case/separator/trailing-slash-insensitively (`same_folder`), remote URLs exactly.
  A loading tab counts (its `display_path` is known while listing).
- Selection: `select_in_folder` already handles loaded *and* loading panes
  (`explorer.rs:2194-2226`); empty `select` leaves the tab's selection alone.
- Flash rule: only when the window is active **and** that tab/side is the active one; activating
  a background tab/window is the visible feedback otherwise. The flash serial restarts the
  existing animation (`workspace_sidebar.rs:4731-4744`).
- Several windows showing the folder (only possible from before this change): the last-used one
  wins, else the newest — same preference as `last_window`.
- Explicit requests bypass: `handle_open` routes `bench`/`new_window` to `open_in_front` before
  `open_target_in`; API `open` uses `api_open`; in-app actions never reach `open_target_in`.
- Takeover: `open_taken_over`'s early path still marks the returned window's active pane
  (`mark_early`); the found pane is the one we just activated, so a late Explorer window still
  merges once there. After the mark is used the next request now focuses the existing window
  instead of opening another — the deliberate contract change behind PRD R5.

## 4. Tests to change / add (`tests_windows.rs`)

- Update `a_late_explorer_window_uses_the_early_tab_once` (line 324-327): the next late window
  on C:\b now focuses the existing window — still 2 windows, active tab on C:\b.
- Update `two_quick_launches_each_get_their_own_merge`: the second early launch of C:\b now
  focuses the first launch's window (one C:\b window); the late Explorer window merges once
  there. Rewrite to assert the new contract, keeping the "mark is used up" half meaningful
  (a second late window after the merge focuses too, no third window).
- New: `opening_a_folder_shown_in_another_window_focuses_it` (single window mode on, folder in a
  non-last window → no duplicate tab, `last_active(cx)` moves, active tab is the folder).
- New: `opening_a_folder_shown_already_with_single_window_off_focuses_it` (single window off:
  second request does not add a window; minimized-restore not simulatable — assert activation).
- New: `asking_again_in_front_flashes_the_tab` (window active and tab active →
  `tab_flash_for_test` returns `Some`; a request that just switches a background tab does not
  flash).
- Assertions use `last_active(cx)` / `is_window_active()` — in the gpui test platform
  `activate_window()` performs a real activation switch (`platform/test/platform.rs:388-408`).

## 5. Trade-offs and compatibility

- No new setting: the behavior is unconditional (user decision). "Open in new window" remains
  the explicit way to get a second view of the same folder.
- Because dedupe runs before the single-window routing, single-window mode changes only where
  it duplicated (folder in another window); everything else is byte-for-byte the old path.
- `bring_to_front` spawns its helper thread as before; `activate_window()` additionally covers
  restore-from-minimized and gives the tests a real activation signal. Calling both matches how
  `properties.rs` focuses an existing window plus the takeover foreground helper.
- The pipe protocol, reply semantics (`true` = "handled") and the 2 s ack timeout are untouched;
  the focus path is synchronous and fast.

## 6. Rollback

Single commit; reverting `focus_folder_showing` + `Workspace::focus_external` + their calls in
`open_target_in` restores the old routing. Test updates revert with it (#285 expectations come
back unchanged).
