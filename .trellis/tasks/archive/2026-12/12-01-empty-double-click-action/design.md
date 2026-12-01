# Technical Design: Customizable Empty-Space Double-Click Action

## Architecture & Boundaries

This change spans four cohesive points inside `crates/app`:
1. **Settings schema & migration (`crates/app/src/settings.rs`)**: Data model and backward-compatible JSON migration.
2. **Settings UI & localization (`crates/app/src/workspace_settings.rs`, `crates/app/locales/app.yml`)**: Dropdown selector and 7-language strings.
3. **Explorer input dispatch (`crates/app/src/explorer_view.rs`, `explorer_columns.rs`, `explorer_menu.rs`)**: Guarded action execution on empty-space double-click.
4. **Tests (`crates/app/src/tests.rs`)**: Unit tests for migration/deserialization and GPUI integration tests for UI + explorer behavior.

No changes are needed in `arke-core`, `arke-indexd`, `arke-remote`, or shell host binaries.

## Data Model & Serialization (`settings.rs`)

Add enum `EmptyDoubleClickAction` (`EmptyDoubleClickAction` is explicit alongside `NewTabAction` / `LastTabAction`):

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EmptyDoubleClickAction {
    GoUp,
    NewFolder,
    NewTextFile,
    Refresh,
    Paste,
    OpenTerminal,
    SelectAll,
    #[default]
    #[serde(other)]
    None,
}
```

- **`#[serde(other)]` constraints (verified against serde_derive 1.0.228 source; lockfile pins serde 1.0.229 with the same rules)**:
  - The variant must be a **unit variant** and **the last variant** in the enum (`internals/check.rs`: "must be on the last variant" / "must be on a unit variant"). Putting `None` first would fail to compile.
  - Externally tagged enums (the default, no `tag`/`untagged`) **do support** the unknown-tag fallback (`de/enum_externally.rs` → `prepare_enum_variant_enum`).
  - Serialization emits `"none"` for the fallback variant and round-trips back to `None` correctly.
  - A non-string JSON value (e.g. `"empty_double_click": true`) still fails the whole file's deserialization (defaults on next load). Accepted: the PRD only requires unknown *enum values* to fall back.
- Field on `Settings`: replace `pub(crate) double_click_up: bool` with:
  `pub(crate) empty_double_click: EmptyDoubleClickAction` (default `EmptyDoubleClickAction::None`).
- `Settings` has container-level `#[serde(default)]`, so old files without the key get the enum default; unknown strings decode as `None`; `Eq` on the enum keeps `Settings: PartialEq` working.
- Migration helper `Settings::migrate_empty_double_click(&mut self, bytes: &[u8])`:
  - Fast pre-check `bytes.windows(OLD.len()).any(|w| w == OLD.as_bytes())` where `OLD = "double_click_up"`, matching `migrate_single_window` (`settings.rs:1498-1511`).
  - Parse `serde_json::Value::Object(map)`; if `!map.contains_key("empty_double_click")` and `map.get("double_click_up").and_then(Value::as_bool) == Some(true)`, set `self.empty_double_click = EmptyDoubleClickAction::GoUp`.
  - Call in `parse_settings_with` (`settings.rs:1449-1460`, alongside the other migrations).
  - Call in `parse_export` (`settings.rs:1768-1777`): note `parse_export` currently runs **no** migrations (verified); add `migrate_empty_double_click` after `serde_json::from_value` succeeds, passing the BOM-stripped `bytes`, so imported legacy backups keep `double_click_up: true` → `GoUp`. Add a short comment explaining why migration runs here (settings.json files are accepted by `parse_export` too).
  - The old key is dropped on the next `save` because the field no longer exists (same as earlier migrations).

## Settings UI (`workspace_settings.rs` & `app.yml`)

- In `workspace_settings.rs` (`FILES` page, lines ~1574-1581):
  - Replace `card(Icon::ArrowUp, t!("settings.double_click_up"), None, switch("double-click-up", ...))` with:
    `card(Icon::Bolt, t!("settings.empty_double_click"), Some(t!("settings.empty_double_click_desc")), choice("empty-double-click", &[...], s.empty_double_click, |st, v| st.empty_double_click = v, ui))`
  - `Icon::Bolt` exists in `assets.rs` and fits a "quick action" setting; the `desc` also feeds Settings search (`row_with` → `search::note`).
  - `card(icon, title, desc: Option<Cow<'static, str>>, control)` and `choice(id, options: &[(T, Cow<'static, str>)], current, apply, ui)` signatures verified; the enum derives `Copy + PartialEq`, satisfying `choice`'s bounds.
- Option order in `choice` (UI order is independent of enum declaration order):
  1. `(EmptyDoubleClickAction::None, t!("settings.empty_double_click_none"))`
  2. `(EmptyDoubleClickAction::GoUp, t!("settings.empty_double_click_up"))`
  3. `(EmptyDoubleClickAction::NewFolder, t!("settings.empty_double_click_new_folder"))`
  4. `(EmptyDoubleClickAction::NewTextFile, t!("settings.empty_double_click_new_text"))`
  5. `(EmptyDoubleClickAction::Refresh, t!("settings.empty_double_click_refresh"))`
  6. `(EmptyDoubleClickAction::Paste, t!("settings.empty_double_click_paste"))`
  7. `(EmptyDoubleClickAction::OpenTerminal, t!("settings.empty_double_click_terminal"))`
  8. `(EmptyDoubleClickAction::SelectAll, t!("settings.empty_double_click_select_all"))`
- All new locale keys in `crates/app/locales/app.yml` must define all 7 languages (`en`, `zh-TW`, `zh-CN`, `de`, `es`, `pt-BR`, `ja`), and remove the now-unused `settings.double_click_up` key. `ui_text_comes_from_locales` requires every `t!` key to exist in all 7 languages; it does not flag orphans, so removal is hygiene, not a test requirement.

## Explorer Dispatch & Guard Boundaries

In `crates/app/src/explorer_view.rs` (`render_list`, lines 2092-2111), replace the inline `double_click_up` read with a dedicated helper:

```rust
.on_mouse_down(
    MouseButton::Left,
    cx.listener(|this, e: &MouseDownEvent, window, cx| {
        window.focus(&this.list_focus, cx);
        // Double click on empty space runs the configured action (off by default);
        // presses on items are handled by the row.
        if is_double_click(e.click_count)
            && !this.row_pressed
            && this.renaming.is_none()
            && this.model.is_some()
            && this.handle_empty_double_click(window, cx)
        {
            return;
        }
        this.on_list_left_down(e, cx);
    }),
)
```

**`Explorer::handle_empty_double_click(&mut self, window, cx) -> bool` — finalized semantics:**
- Read `action = SettingsStore::global(cx).read(cx).settings.empty_double_click`. If `None`, return `false` (fall through to `on_list_left_down`, preserving today's behavior when the setting is off).
- Otherwise: clear `self.marquee = None`, run the guarded action below, and return **`true` — even when the action's precondition fails** (consumes the second press; no marquee restart, no `on_list_left_down`).
- Guarded dispatch:
  - `GoUp`: always `self.go_up(&GoUp, window, cx);` (`go_up` uses `display_path()` and no-ops without a parent).
  - `NewFolder`: if `self.can_create_in_current_view()` → `self.new_folder(&NewFolder, window, cx);`
  - `NewTextFile`: if `self.can_create_in_current_view()` → `self.new_text_file(cx);`
  - `Paste`: if `self.can_create_in_current_view()` → `self.paste_files(&PasteFiles, window, cx);`
  - `Refresh`: if `!self.search_global` → `self.refresh(&Refresh, window, cx);` (`refresh` already re-walks the search in search mode).
  - `SelectAll`: if `!self.search_global` → `self.select_all(&SelectAll, window, cx);` (`select_all` handles search mode via `search_select_all`).
  - `OpenTerminal`: if `self.current_path().is_some() && !self.search_global && !lists_shares(self.current_path())` → `self.open_terminal(&[]);` (empty slice = current folder; `Shell::open_terminal` errors surface via `AppEvent::Notice`).
- New helper `Explorer::can_create_in_current_view(&self) -> bool`:
  `self.model.is_some() && !self.search_mode && !lists_shares(self.current_path())` — reuse it in `render_folder_buttons` (`explorer_view.rs:275-309`) so the writable-folder guard lives in one place (`can_paste` additionally needs `clipboard_has_files()`).

**Parent column isolation (`explorer_columns.rs:493-548`):**
- `render_parent_column` is rendered inside `div().id("file-list")` (it is a child of `list_body`, verified at `explorer_view.rs:2038-2060`, `2148`), so its left presses bubble to the list's double-click listener today.
- Add `.on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, _| { this.row_pressed = true; }))` on the `parent-column` div. The file-list listener then skips the double-click branch (`!this.row_pressed` fails) and `on_list_left_down` consumes the flag via `std::mem::take` (`explorer_marquee.rs:60`) on every press, so no stale state remains. Parent-column rows keep their `.on_click` navigation (mouse-up click events are unaffected); `parent_failed` / `parent_empty` / drive-list states become inert for double-click too, as intended.
- Presses over the divider are already isolated: `Splitter::render` calls `cx.stop_propagation()` on left mouse-down (`splitter.rs:190-205`).

**Visibility:**
- `open_terminal` (`explorer_menu.rs:3080`) → `pub(super)` (needed from `explorer_view`; sibling module). Change it in place.
- `select_all` (`explorer.rs:3773`) needs **no** visibility change: `explorer_view` is a submodule of `explorer` (`#[path]` declarations at `explorer.rs:29-97`), so the parent module's private method is accessible. Same for `go_up`/`refresh` (`pub(crate)` already).

**Existing mechanisms that already satisfy PRD exclusions (verify with tests, no new code):**
- Item rows / grid tiles set `row_pressed` in `on_row_mouse_down` (`explorer.rs:3909-3920`); group headers (`explorer_groups.rs:843`) and similar-result rows (`explorer_similar.rs:308`) do the same.
- Details-tree expand arrows stop propagation (`explorer_tree.rs:197-200`).
- The scrollbar's press handling is a paint-time `window.on_mouse_event` bubble listener (`scrollbar.rs:279-298`) registered after the element listeners; GPUI runs bubble listeners last-registered-first, so its `stop_propagation` runs before the file-list listener. This is ordering-dependent — cover it with a GPUI test (double-click on the scrollbar track must not run the action).
- Failed/error states have `self.model == None`, so the outer guard already excludes their controls; buttons inside them never see the action fire.

## Compatibility, Trade-offs & Risks

- **`SelectAll` on double-click**: click 1's `on_list_left_down` clears the selection; click 2's handler runs `SelectAll`; mouse-up (`marquee_up`) only takes the marquee and leaves selection intact. Verify the sequence in a GPUI test (`MouseDown(1) -> MouseUp(1) -> MouseDown(2) -> MouseUp(2)`).
- **`NewFolder` / `NewTextFile` inline rename**: `create_new` sets `rename_when_appears` and focuses the rename input on a later frame; double-click must create the folder and enter rename without the click-2 mouse-up interfering. Verify in a GPUI test.
- **Behavior change while renaming**: today a double-click on empty space with the setting on goes up even while renaming; the new guard blocks all actions during rename (PRD R3). The click still focuses the list first (outside the branch), so rename blur/commit behavior is unchanged.
- **4th click repeats the action**: `is_double_click` counts even click counts (2nd, 4th, ...), so a quadruple-click runs the action twice — same as today's go-up. Known/accepted.
- **Search-mode "widen" buttons** (`widen-subfolders`/`widen-computer`, `explorer_scope.rs:758+`): plain `on_click` divs that do not set `row_pressed`; in search mode `model` is `Some`, so a double-click on them can bubble to the file-list listener and fire the action. Edge case; verify and accept, or set `row_pressed` in their `on_mouse_down` if the test shows interference.
- **`render_parent_column` `on_mouse_down` side effects**: none expected — `on_list_left_down` already early-returns in column view (`!marquee_allowed`), the flag is consumed on every press, and row `.on_click` navigation / drop handling are unaffected. Run `tests_column_view` to confirm zero regressions.
- **Test infrastructure**: `FakeShell` does not override `Shell::open_terminal` (trait default returns `Err(Unsupported)`, `shell.rs:1281`). The `OpenTerminal` test needs a recording override (store attempted dirs in a `Mutex<Vec<PathBuf>>`; the call runs on a `spawn_thread`, so assert via `wait_until`). `SettingsStore::global(cx).update(...)` is the established test hook (`tests.rs:4703-4706`).
- **Risk: `ui_code_uses_theme_tokens` & `ui_text_comes_from_locales`**: keep zero hardcoded colors/pixel literals and all 7 languages for every new locale key; new `t!` keys must be referenced from code so the locale test's `used` set covers them.
