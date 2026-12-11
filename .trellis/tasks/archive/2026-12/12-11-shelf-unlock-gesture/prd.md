# Shelf unlock gesture setting

## Goal

An optional setting makes a locked shelf start unlocking only on a double or
triple click: with it on, single clicks on the locked shelf do nothing, and
reaching the chosen click count opens the password dialog directly. Default is
off (today's single-click behavior).

## Background / Confirmed Facts

- The locked shelf row is rendered in `crates/app/src/workspace_shelf.rs`
  (`render_shelf`); its `.on_click` currently toggles open/closed
  (`workspace_shelf.rs:320`). The sealed placeholder carries an explicit
  Unlock button and Forgot-password link; the row's right-click menu offers
  "Unlock…" (`shelf_menu`).
- GPUI `ClickEvent` carries `click_count`; Explorer tests already drive
  multi-clicks (`tests.rs:4885` simulates counts [1, 2] through
  `simulate_mouse_down/up`).
- A sibling setting already exists with the exact shape needed:
  `Settings::empty_double_click` (`EmptyDoubleClickAction` enum,
  `settings-json.md` contract: snake_case, `#[serde(other)]` on the last
  default variant); its Settings-page control and behavioral test are a
  template (`tests.rs:4875`).
- The Settings page renders rows with switches or dropdowns
  (`workspace_settings.rs`, dropdown helpers around line 261/4173).
- The shelf password dialog's veil cancels on any left mouse-down
  (`shelf_lock.rs` render); a multi-click tail (the 3rd click after a
  double-click threshold) must not instantly close the just-opened dialog.
- Shelf-lock contracts: `.trellis/spec/arke-app/backend/shelf-lock.md`.

## Decisions (user-confirmed)

- **D1**: Trellis lightweight task (PRD only).
- **D2**: When the gesture setting is on, a single click on the locked shelf
  is inert (no expand, no hint); a click reaching the configured count opens
  the unlock password dialog directly (it does not expand the placeholder).
- **D3**: The setting lives in the Settings page as a dropdown in a new
  "Shelf" section: Off (single click; default) / Double-click / Triple-click.
- The locked row's right-click "Unlock…" menu entry and the sealed
  placeholder's explicit Unlock button stay as they are (explicit actions,
  single click works). Keyboard/screen-reader activation of the shelf row
  keeps toggling regardless of the setting.

## Requirements

1. **Setting model**: new enum `ShelfUnlockGesture { Double, Triple, Off }`
   (serde `snake_case`, `Off` last + `#[serde(other)]` + `#[default]`), a
   `Settings` field with serde default (off), persisted in settings.json and
   carried by backup export/import like every other setting.
2. **Settings UI**: a "Shelf" row (icon, title, description) in the Settings
   page with a three-option dropdown; changing it takes effect immediately;
   all strings in `app.yml` in 7 locales.
3. **Locked row clicks** (only while locked and gesture != Off):
   - `click_count` below the threshold: nothing happens (no toggle, no
     dialog, no notice).
   - `click_count >= threshold` (2 for Double, 3 for Triple): open the unlock
     password dialog directly.
   - Gesture Off or shelf unlocked: the row toggles open/closed as today.
4. **Dialog robustness**: the shelf password dialog's veil ignores
   cancellation mouse-downs with `click_count > 1`, so the tail click of the
   opening gesture cannot close the dialog; a normal single outside click
   still cancels.
5. **Unchanged paths**: menu "Unlock…", placeholder Unlock button, rail
   click, a11y toggle, all other sealed-state gates from `shelf-lock.md`.

## Acceptance Criteria

- [ ] Default (no settings.json key, or `off`) behaves exactly as today:
      one click on the locked row toggles the locked placeholder.
- [ ] Settings page shows the Shelf row with Off/Double-click/Triple-click;
      the choice persists across restarts and through backup
      export/import; unknown stored values fall back to Off.
- [ ] With Double: single clicks on the locked row do nothing (state, notice
      and drawn UI unchanged); the second click of a double click opens the
      unlock dialog without expanding the placeholder; Esc closes it.
- [ ] With Triple: counts 1 and 2 do nothing; the 3rd click opens the dialog.
- [ ] Opening the dialog from a gesture does not immediately cancel it (veil
      ignores the multi-click tail); clicking outside once afterwards still
      cancels.
- [ ] Unlocked clicks and the explicit unlock entries (menu, placeholder
      button) are unaffected by the setting.
- [ ] New strings in all 7 locales; no raw CJK in sources; theme tokens only.
- [ ] Unit test for settings serde (default, round-trip, unknown → Off);
      GPUI tests for Off/Double/Triple row behavior and the veil guard;
      targeted shelf + settings tests green; clippy/fmt clean for touched
      files.

## Out of Scope

- Gating the menu/placeholder/rail unlock entries by the gesture.
- Per-window gestures, triple-click handled by the OS via mouse settings.
- Hiding the existence of the shelf or the password feature.
- Changing the archive password dialog's veil behavior.