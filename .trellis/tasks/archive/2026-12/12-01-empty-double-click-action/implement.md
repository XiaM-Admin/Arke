# Implementation Plan: Customizable Empty-Space Double-Click Action

## Ordered Checklist

1. **Pre-dev check**:
   - Load `trellis-before-dev` and review the registered `.trellis/spec/` guides (`arke-app/backend`, shared guides).
2. **Settings model & migration (`crates/app/src/settings.rs`)**:
   - Define `EmptyDoubleClickAction` with `#[serde(rename_all = "snake_case")]`; **`None` must be the LAST variant** with `#[default] #[serde(other)]` (serde requires `other` on the last unit variant; UI order is set by the `choice` array, not enum order).
   - Replace `Settings.double_click_up: bool` with `pub(crate) empty_double_click: EmptyDoubleClickAction`.
   - Implement `Settings::migrate_empty_double_click(&mut self, bytes: &[u8])` (fast `windows` byte pre-check + raw JSON read, like `migrate_single_window`) and call it in `parse_settings_with` and in `parse_export` (pass the BOM-stripped bytes; `parse_export` currently runs no migrations — add a brief comment).
   - Add unit tests in `settings::tests`: default; all 8 variants round-trip; unknown string falls back to `None`; legacy `double_click_up: true` → `GoUp` and `false`/absent → `None` (both `parse_settings` and `parse_export`); explicit `empty_double_click` wins over legacy key; `double_click_up` absent from re-serialized JSON.
3. **Localization (`crates/app/locales/app.yml`)**:
   - Remove `settings.double_click_up`; add `settings.empty_double_click`, `settings.empty_double_click_desc`, and the 8 option keys (`settings.empty_double_click_none`, `..._up`, `..._new_folder`, `..._new_text`, `..._refresh`, `..._paste`, `..._terminal`, `..._select_all`) with all 7 languages (`en`, `zh-TW`, `zh-CN`, `de`, `es`, `pt-BR`, `ja`).
4. **Settings UI (`crates/app/src/workspace_settings.rs`)**:
   - Import `EmptyDoubleClickAction`; replace the `switch("double-click-up", ...)` card with `card(Icon::Bolt, t!("settings.empty_double_click"), Some(t!("settings.empty_double_click_desc")), choice("empty-double-click", ...))` listing all 8 options in PRD order.
5. **Explorer double-click dispatch & guards**:
   - `explorer_menu.rs`: `open_terminal` → `pub(super)`.
   - `explorer_columns.rs`: add left `on_mouse_down` on the `parent-column` div setting `this.row_pressed = true`.
   - `explorer_view.rs`: add `can_create_in_current_view()` (`model.is_some() && !search_mode && !lists_shares(current_path())`), reuse it in `render_folder_buttons`; implement `handle_empty_double_click` with the finalized semantics (action `None` → `false`; otherwise clear marquee, run guarded action, return `true` even when the guard blocks); wire it into `render_list` with the outer guard `is_double_click && !row_pressed && renaming.is_none() && model.is_some()`.
6. **Tests (`crates/app/src/tests.rs`)**:
   - `FakeShell`: add an `open_terminal` override recording directories (`Mutex<Vec<PathBuf>>`, assert off the UI thread like the other methods).
   - Port `double_click_on_empty_space_goes_up_when_enabled` to the enum.
   - Add GPUI tests (group them, 2-3 functions are fine): `None` no-op + `GoUp`; `NewFolder` (incl. empty folder + inline rename starts) and `NewTextFile` (+ blocked in `search_mode`); `Refresh`, `Paste`, `OpenTerminal` (via FakeShell recording + `wait_until`), `SelectAll` (selection intact after mouse-up); guards: Column View `parent-column` double-click does not trigger, scrollbar-track double-click does not trigger, failed view does not trigger.
   - Add Settings UI test: the dropdown changes `empty_double_click` (and Settings search finds the card via its title/desc if cheap to do with the existing `tests_settings_search` helpers).
7. **Verification**:
   - Run targeted tests first, then full `crates/app` tests (including `ui_text_comes_from_locales`, `ui_code_uses_theme_tokens`, `settings::tests`, `tests_column_view`, `tests_settings_search`), `cargo clippy`, and `cargo fmt --check`.

## Validation Commands

- `cargo test -p arke-app settings::tests`
- `cargo test -p arke-app double_click`
- `cargo test -p arke-app ui_text_comes_from_locales`
- `cargo test -p arke-app ui_code_uses_theme_tokens`
- `cargo test -p arke-app`
- `cargo clippy -p arke-app --all-targets -- -D warnings`
- `cargo fmt --check`

## Risky Files & Rollback Points

- `crates/app/src/settings.rs`: breaking JSON deserialization or failing to migrate `double_click_up: true` would silently reset user settings. Mitigated via container `#[serde(default)]`, `#[serde(other)]` (last variant!), and unit tests.
- `crates/app/locales/app.yml`: missing any of the 7 languages breaks `ui_text_comes_from_locales`. Mitigated by running that test directly.
- `crates/app/src/explorer_columns.rs`: touching mouse-down on `parent-column` must not break row click navigation or drag/drop. Mitigated by running `tests_column_view`.
- `crates/app/src/tests.rs` `FakeShell`: the new `open_terminal` override must keep the off-UI-thread assertion pattern of the other methods, or tests fail intermittently.
