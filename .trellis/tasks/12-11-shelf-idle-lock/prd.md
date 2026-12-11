# Shelf idle auto-lock setting

## Goal

An optional setting locks an unlocked shelf again after a chosen idle period
(3, 7, 10, or 30 minutes; off by default). Idle means no keyboard, mouse or
wheel input in any Arke window; operating other applications does not count as
activity.

## Background / Confirmed Facts

- Shelf lock lives in `crates/app/src/shelf.rs` (`ShelfStore`: `lock`,
  `locked`, `unlock`, `lock`, `set_lock`, `remove_lock`, `reset`); session
  state, global across windows, observed by every `Workspace`
  (`workspace.rs`, `cx.observe(&shelf_store, …)` in `Workspace::new`).
- The unlock success path is `workspace.rs::on_shelf_lock` (`store.unlock`),
  manual lock is the `SidebarAction::ShelfLock` arm in `workspace_shelf.rs`.
- Settings precedent: `ShelfUnlockGesture` (settings.rs: enum with
  `snake_case` + `#[serde(other)]` fallback on the last variant, Settings
  field with default, unit tests) and its Settings-page row built with the
  `choice(...)` dropdown helper in `workspace_settings.rs` (Shelf group,
  “Files” category). `settings-json.md` is the serde contract.
- Workspace root already listens to input: `.on_mouse_move`, `.on_key_down`
  handlers in the root render chain (`workspace.rs` ~3810–3845); adding
  `on_mouse_down`/`on_mouse_up`/`on_scroll_wheel` hooks there is possible.
- Timer pattern: `cx.background_executor().timer(…).await` inside
  `cx.spawn` (shelf save debounce, explorer delays). GPUI `Task` cancels when
  dropped, so “re-arm” = replace the stored task.
- Settings changes notify observers of `SettingsStore`.

## Decisions (user-confirmed)

- **D1**: Trellis lightweight task (PRD only).
- **D2**: Idle = no keyboard/mouse/wheel input in any Arke window. Input in
  other applications does not reset the timer. One app-wide timer (the shelf
  is global); the lock applies to every window.
- **D3**: Setting is a dropdown in Settings › Files › Shelf (next to the
  unlock-gesture row): Off (default) / 3 minutes / 7 minutes / 10 minutes /
  30 minutes.

## Requirements

1. **Setting model**: `ShelfIdleLock { Min3, Min7, Min10, Min30, Off }`
   (serde `snake_case`, `Off` last with `#[serde(other)]` + `#[default]`),
   Settings field with serde default; persisted in settings.json and carried
   by backup export/import; unknown stored values fall back to Off;
   `duration() -> Option<Duration>` maps to 3/7/10/30 minutes.
2. **Settings UI**: a second row in the existing Shelf group with the
   `choice` dropdown (Off / 3 minutes / 7 minutes / 10 minutes / 30 minutes);
   takes effect immediately (re-arm or stop the timer); 7 locales per new
   key; no raw CJK in sources; theme tokens only.
3. **Timer semantics** (app-wide, only while unlocked with a password set
   and duration != Off):
   - Unlock starts the timer; every keyboard/mouse/wheel input in any Arke
     window updates “last input” (the armed timer keeps running; on fire it
     re-checks elapsed time and re-arms the remainder instead of locking
     early).
   - When elapsed >= duration with no input, the shelf locks itself exactly
     like “Lock now” (all windows sealed, placeholder shown).
   - Manual lock, removing the password, reset, or setting Off stop the
     timer. Changing the setting re-arms with the new duration.
   - Lock state changes never start a timer themselves beyond the unlock
     case; a locked shelf does nothing when the timer would fire.
4. **Activity hooks**: Workspace root input handlers report activity to the
   store (mouse move/down/up, wheel, key down); non-consuming, must not
   interfere with existing input behavior.
5. **Unchanged paths**: all shelf-lock and gesture contracts from
   `shelf-lock.md` stay as they are; the auto-lock is just another caller of
   `ShelfStore::lock`.

## Acceptance Criteria

- [ ] Default Off: no behavior change; no timer runs.
- [ ] With a duration chosen: unlocking arms the timer; an idle shelf locks
      itself after the chosen period in every window (observable in tests
      with injected short durations at the store level).
- [ ] Input in any Arke window (key, mouse, wheel) resets the idle period;
      the shelf does not lock early. Input after a near-expiry instant keeps
      it unlocked for another full period.
- [ ] Manual lock, unlock cycles, password removal, reset, and switching the
      setting to Off leave no armed timer that locks later.
- [ ] Settings round-trip: default Off, all four durations, unknown value →
      Off, export/import keeps it.
- [ ] Settings page shows the row and the five choices; picking one changes
      the setting.
- [ ] 7 locales complete for the new keys; fmt/clippy clean for touched
      files; targeted shelf/settings tests green.

## Out of Scope

- System-wide idle detection (`GetLastInputInfo`) or counting activity in
  other applications.
- Locking on minimize/blur, or per-window timers.
- A countdown UI in the sidebar or a “locked because idle” notice.
- Idle auto-lock when no password is set.