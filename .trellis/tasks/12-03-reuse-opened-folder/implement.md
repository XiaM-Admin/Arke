# Implement — reuse the window already showing an opened folder

Ordered checklist. Each step builds on the previous; run the validations before moving on.

## 1. Workspace side (`crates/app/src/workspace.rs`)

- [ ] Add `pub(crate) fn focus_external(&mut self, path: &Path, select: Vec<Arc<str>>, window:
      &mut Window, cx: &mut Context<Self>) -> bool` next to `open_external` (workspace.rs:1867),
      as in design.md §2: `tab_showing` → `in_front` check (`window.is_window_active()`) →
      `activate_pane` → `select_in_folder` when `select` is not empty → `flash_tab` when
      `in_front`. Doc comment states the outside-open contract (reuses the tab, flashes when in
      front already).

## 2. Main side (`crates/app/src/main.rs`)

- [ ] Add `fn focus_folder_showing(cx: &mut App, path: &Path, select: &[String],
      explorer_thread: Option<u32>) -> Option<gpui::WindowHandle<Workspace>>`:
      last-used window first (`workspace::LastActiveWindow`), then `cx.windows().rev()`;
      `handle.update(... focus_external ...)`; on success `window.activate_window()`,
      `bring_to_front(window, explorer_thread)`, `cx.activate(true)`, `log::info!`.
- [ ] In `open_target_in` (main.rs:1240), before the `tab_host` branch:
      `if let Target::Folder(path) = &target && let Some(window) =
      focus_folder_showing(cx, path, select, explorer_thread) { return Some(window); }`
      Update the function's doc comment (it now reuses any window showing the folder).
- [ ] Check `handle_open`/`open_taken_over`/`select_items` need no edits (they funnel through
      `open_target_in`); confirm `bench`/`new_window` still route to `open_in_front` first.

## 3. Tests (`crates/app/src/tests_windows.rs`)

- [ ] Update `a_late_explorer_window_uses_the_early_tab_once` — after the mark is used, the next
      `taken_over(r"C:\b", ..)` focuses the existing window: 2 windows, no second tab.
- [ ] Update `two_quick_launches_each_get_their_own_merge` to the new contract: second early
      launch focuses the first window (one C:\b window); late Explorer window merges once; one
      more late window focuses again (still no third window).
- [ ] Add `opening_a_folder_shown_in_another_window_focuses_it` (single window mode on; make the
      second window last-used first — e.g. `cx.update(|cx| ...)` activation — then
      `handle_open(C:\a)`; expect no new tab anywhere, `last_active` is the window on C:\a,
      its active tab shows C:\a).
- [ ] Add `opening_a_folder_shown_already_with_single_window_off_focuses_it` (single window off;
      open C:\b, activate the C:\a window, `handle_open(C:\b)`; expect 2 windows still,
      C:\b window active, C:\a window unchanged).
- [ ] Add `asking_again_in_front_flashes_the_tab` (single window mode on; folder's window and
      tab active → `tab_flash_for_test` is `Some`; request for a folder in a background tab
      activates it without flashing).
- [ ] Reuse helpers: `request`, `taken_over`, `workspaces`, `tabs_of`, `last_active`,
      `opened_window`, `until`, `settings`.

## 4. Changeset

- [ ] `cargo xtask change minor "Opening a folder that is already shown brings that window forward instead of opening it again" --zh-TW "開啟已開啟的資料夾時會帶到該視窗，不再重複開啟" --zh-CN "打开已打开的文件夹时会切换到该窗口，不再重复打开"`
      (adjust wording; check `cargo xtask status`).

## 5. Validation

- [ ] `cargo fmt --all`
- [ ] Run each new/updated test by name filter:
      `cargo test -p arke-app --bin arke -- --test-threads=1 opening_a_folder_shown`
      `cargo test -p arke-app --bin arke -- --test-threads=1 two_quick_launches`
      `cargo test -p arke-app --bin arke -- --test-threads=1 a_late_explorer_window`
      `cargo test -p arke-app --bin arke -- --test-threads=1 asking_again_in_front`
      `cargo test -p arke-app --bin arke -- --test-threads=1 single_window`
      `cargo test -p arke-app --bin arke -- --test-threads=1 with_single_window_off`
- [ ] Full bin suite best-effort:
      `cargo test -p arke-app --bin arke -- --test-threads=1` (known environment-only failures
      exist; compare against the pre-change baseline if anything fails).
- [ ] `cargo clippy -p arke-app --all-targets` (known baseline warnings in `tests_tabs.rs` —
      no new ones).
- [ ] Never pipe test output through `tail` / append `; echo EXIT` (masks exit codes). Do not
      use `--lib` or nextest.

## 6. Review gates

- [ ] No UI strings added, so no locale changes; confirm no raw CJK literals in code.
- [ ] Dedupe does not run for `--new-window`, `--bench`, API `open`, in-app tab actions.
- [ ] `open_external` unchanged (still the per-window reuse for properties etc.).
- [ ] Log line present for the focus path; no logging of folder contents.
- [ ] Rollback point: the single commit touching workspace.rs, main.rs, tests_windows.rs, plus
      the changeset.
