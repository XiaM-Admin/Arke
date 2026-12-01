# Customizable empty-space double-click action

## Goal

Replace the boolean "Double-click empty space to go up" setting (`double_click_up`) with a configurable empty-space double-click action dropdown in Settings → Files, allowing users to pick None (default), Go up, New folder, or other common folder-background actions while preserving existing settings.

## Confirmed Facts

- **Settings (`crates/app/src/settings.rs`)**:
  - `Settings::double_click_up: bool` (`settings.rs:682`, default `false` at `settings.rs:876`) is the only current setting for empty-space double-click.
  - Existing enum settings (`NewTabAction`, `LastTabAction`, `NavScope`, `Density`) use `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]` with `#[serde(rename_all = "snake_case")]`.
  - Legacy settings migrations inspect raw JSON bytes in `parse_settings_with` (`settings.rs:1443-1460`) via helpers like `migrate_single_window` (`settings.rs:1498-1511`).
  - Export/import uses `export_json` and `parse_export` (`settings.rs:1759-1777`).
- **Settings UI & Search (`crates/app/src/workspace_settings.rs`, `workspace_settings_search.rs`)**:
  - The current card (`workspace_settings.rs:1574-1581`) renders `switch("double-click-up", ...)` under the Files page.
  - Enum dropdowns use `choice(id, &[(T, Cow<'static, str>), ...], current, apply, ui)` (`workspace_settings.rs:2594-2612`), which handles popup placement, keyboard navigation, scroll overflow, and accessibility.
  - Settings search indexes every `card` title and description (`workspace_settings_search.rs:3-7`).
- **Explorer Event Handling & Actions (`crates/app/src/explorer_view.rs`, `explorer.rs`, `explorer_ops.rs`, `explorer_menu.rs`, `explorer_columns.rs`)**:
  - `Explorer::render_list` (`explorer_view.rs:2081-2111`) handles `MouseButton::Left` on `div().id("file-list")` when `is_double_click(e.click_count) && !this.row_pressed`, clears `this.marquee`, and invokes `go_up`.
  - `render_parent_column` (`explorer_columns.rs:493-548`) renders inside `div().id("file-list")` when Column View is active and does not currently set `this.row_pressed` on left mouse down.
  - Background toolbar buttons (`render_folder_buttons` at `explorer_view.rs:275-309`) define a writable folder listing as `self.model.is_some() && !lists_shares(self.current_path()) && !self.search_mode`.
  - Existing target actions on `Explorer`: `go_up` (`explorer.rs:2128`), `new_folder` (`explorer_ops.rs:1476`), `new_text_file` (`explorer_ops.rs:1696`), `refresh` (`explorer.rs:2139`), `paste_files` (`explorer_ops.rs:843`), `open_terminal(&[])` (`explorer_menu.rs:3080`), `select_all` (`explorer.rs:3773`).
- **Localization & Tests (`crates/app/locales/app.yml`, `crates/app/src/tests.rs`)**:
  - `ui_text_comes_from_locales` (`tests.rs:6252-6373`) enforces that all `t!("...")` keys exist for all 7 languages (`en`, `zh-TW`, `zh-CN`, `ja`, `de`, `es`, `pt-BR`) and no non-test string literals contain CJK characters.
  - `double_click_on_empty_space_goes_up_when_enabled` (`tests.rs:4670-4709`) tests the current boolean setting.

## Requirements

- **R1 — Settings Schema & Migration**:
  - Replace `Settings.double_click_up: bool` with an enum setting (default: `None` / disabled).
  - Support 8 preset actions:
    1. `None` — Off / Do nothing (default)
    2. `GoUp` — Go up one level
    3. `NewFolder` — New folder
    4. `NewTextFile` — New text document
    5. `Refresh` — Refresh
    6. `Paste` — Paste
    7. `OpenTerminal` — Open in Terminal
    8. `SelectAll` — Select all
  - Unknown enum values in JSON deserialize safely to `None` rather than invalidating `settings.json`.
  - Backward compatibility: existing `settings.json` (and imported backups accepted by `parse_export`) containing `"double_click_up": true` without the new setting key must migrate to `GoUp`; `"double_click_up": false` or absent must stay `None`; `"double_click_up"` must not remain on subsequent saves.
- **R2 — Settings UI & Localization**:
  - Replace the boolean switch on the Files settings page (`workspace_settings.rs:1574-1581`) with a `choice` dropdown offering all 8 actions in the order above.
  - Provide complete translations across all 7 languages in `crates/app/locales/app.yml` (card title, optional description for discoverability in Settings search, and all 8 option labels).
- **R3 — Explorer Empty-Space Double-Click Dispatch & Guards**:
  - Double-clicking empty space in the active file list (Details, Icons/Grid, empty-folder state, current column of Column View, and search results where applicable) clears any pending marquee and dispatches the configured action.
  - Clicking/double-clicking item rows, group headers, similar-result rows, column resize splitters, scrollbars, failed-view/error-card controls, or Column View's left parent column (`parent-column`) must NOT trigger the empty-space double-click action.
  - Double-clicking while renaming (`self.renaming.is_some()`) or when no folder model is loaded (`self.model.is_none()`) must NOT trigger the action.
  - Action-specific scope guards:
    - `NewFolder`, `NewTextFile`, `Paste`: only execute in normal writable folder listings (`self.model.is_some() && !self.search_mode && !lists_shares(self.current_path())`), matching `render_folder_buttons`.
    - `OpenTerminal`: only execute when `self.current_path().is_some() && !self.search_global && !lists_shares(self.current_path())` (remote paths delegate error reporting to `Shell::open_terminal` via `AppEvent::Notice`).
    - `GoUp`: invokes `go_up` (note: navigates up from `display_path()` if it has a parent).
    - `Refresh` / `SelectAll`: execute when `self.model.is_some() && !self.search_global`.

## Acceptance Criteria

- [ ] `Settings` stores an enum action (default `None`) with all 8 variants serializing/deserializing cleanly in snake_case, and unknown strings falling back to `None`.
- [ ] Loading `settings.json` (or parsing an export backup) with `"double_click_up": true` and no new key yields `GoUp`; `"double_click_up": false` yields `None`; explicit new key takes precedence over legacy `"double_click_up"`; re-saving omits `"double_click_up"`.
- [ ] Settings → Files displays a dropdown control with all 8 options, updates the setting on selection, and is searchable via Settings search.
- [ ] All 7 languages (`en`, `zh-TW`, `zh-CN`, `ja`, `de`, `es`, `pt-BR`) exist in `crates/app/locales/app.yml` and pass `ui_text_comes_from_locales`.
- [ ] GPUI tests verify empty-space double-click behavior for `None` (no-op), `GoUp`, `NewFolder`, `NewTextFile`, `Refresh`, `Paste`, `OpenTerminal`, and `SelectAll`, including empty-folder state and Column View parent-column exclusion.
- [ ] Existing `crates/app` test suite, `cargo clippy`, and formatting checks pass after final changes.

## Out of Scope

- Arbitrary command-palette binding / custom script execution on empty-space double-click.
- Right-click, middle-click, or single-click empty-space customization.
- Adding empty-space double-click actions to Home page, Recycle Bin page, or Column View's parent column.
