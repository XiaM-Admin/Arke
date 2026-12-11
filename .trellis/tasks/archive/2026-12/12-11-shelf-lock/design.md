# Shelf lock — technical design

## Architecture & Boundaries

- **Data + session state** stay in `crates/app/src/shelf.rs` (`ShelfStore` is the app-wide
  global observed by every `Workspace`; unlock/lock propagates to all windows via the existing
  `cx.observe` at `workspace.rs:960`).
  - New `LockConfig { salt: String /*b64 16B*/, hash: String /*b64 32B*/, iterations: u32 }`.
  - `StoredFile` gains `#[serde(default, skip_serializing_if = "Option::is_none")] lock:
    Option<LockConfig>`; `FILE_VERSION` → 2. `parse()` reads `lock` when present; unknown keys in
    old/new files stay ignored (no version gate), so old files load unlocked.
  - `ShelfStore` gains `lock: Option<LockConfig>` and session-only `locked: bool` (never stored —
    D2: presence of a config means "locked on load"). `finish_loading()` sets
    `locked = lock.is_some()`.
  - Writer payload becomes items + lock together (`send_to_writer` clones both) so a password
    change and item edits can never interleave on disk.
- **Verification/hashing (pure, unit-testable)** in `shelf.rs`:
  - `const ITERATIONS: u32 = 100_000` (`#[cfg(test)]` lower, e.g. 1_000; stored in the config so
    production reads are self-describing).
  - `make_lock_config(password)` → random 16-byte salt (`getrandom`), hash =
    `SHA256^N(salt ‖ password)`; `verify_lock(config, password)` recomputes and compares in
    constant time (XOR fold; no new crypto crate).
  - Runs on background threads (`crate::explorer::spawn_thread` + flume, like shelf load/save) —
    never on the UI thread.
- **Dialog** (new `crates/app/src/shelf_lock.rs`, modeled on `archive_password.rs`):
  - `ShelfLockDialog::new(mode, window, cx)` with
    `ShelfLockMode::{Unlock { wrong, busy }, Set, Change, Remove, Reset}`.
  - Masked `TextInput`s: password (+ confirm for Set/Change). Inline errors: mismatch, wrong
    password. Remove/Reset show a warning body and no fields.
  - Events: `ShelfLockEvent::{Unlock(String), Set(String), Change(String), Remove, Reset,
    Closed}`; Esc/veil cancel; Enter submits when valid; `set_wrong/set_busy` called by the
    workspace after the background verify. Test hooks mirror archive_password (`type_for_test`,
    `submit_for_test`, `wrong_for_test`).
- **Workspace slot**: `shelf_lock: Option<(Entity<ShelfLockDialog>, Subscription)>`; rendered in
  the modal children stack (next to `archive_password`, `workspace.rs` ~3822). Event handling:
  - Unlock → snapshot `LockConfig` from the store, verify off-thread; ok →
    `store.unlock()`, close + focus active pane; wrong → `dialog.set_wrong(true)`.
  - Set → `make_lock_config` off-thread → `store.set_lock(config, true)` (locks now), close.
  - Change → `make_lock_config` off-thread → `store.set_lock(config, false)`, close.
  - Remove → `store.remove_lock()`; Reset → `store.remove_lock()` + `store.clear()` (reuse the
    existing `edited` guard so a pre-load reset wins over the file), close.
- **Gating (sealed while locked)**:
  - `workspace_shelf.rs::render_shelf`: `locked` hides the count, item rows, action row and the
    header drag-out; header drops' `can_drop` refuses; expanded content is a placeholder row
    (padlock icon + locked text + Unlock button + "Forgot password?" link).
  - `shelf_menu`: locked → only "Unlock…"; unlocked → existing entries + "Lock now" + ("Set
    password and lock…" when no password, else "Change password…" / "Remove password…").
  - `workspace_rail.rs::rail_shelf`: hide count badge when locked; `can_drop` refuses.
  - `explorer_shelf.rs::add_paths_to_shelf`: early return + notice `shelf.locked_notice` when
    locked (covers Ctrl+Shift+A, context menu, and as a backstop every drop route); same guard
    in `shelf_to_here`.
  - `run_shelf_action` gains `ShelfLock | ShelfSetPassword | ShelfChangePassword |
    ShelfRemovePassword | ShelfUnlock` → open the dialog in the matching mode.
- **Assets/i18n**: new `assets/icons/lock.svg` (16×16, stroke 1.3, single color — same shape
  language as `shelf.svg`), registered in `assets.rs::icons!`. New `shelf.lock*` and
  `shelf_lock.*` keys in all 7 locales of `app.yml` (reuse `net.password`, `confirm.cancel`).

## Data Flow

1. Set/Change: dialog → workspace → `spawn_thread` hash → store.update(config) →
   `schedule_save` → writer thread rewrites `shelf.json` atomically (`replace_file`).
2. Startup: `ShelfStore::init` loads file off-thread → `finish_loading` sets `locked =
   lock.is_some()` → observers notify all windows.
3. Unlock: dialog → workspace snapshots config → thread verifies → success → `store.locked =
   false`, notify. Failure keeps the dialog with `wrong = true`, input cleared.

## Compatibility & Migration

- Old `shelf.json` (no `lock`) loads exactly as today; first password write bumps `version` to 2.
- Downgrade: older builds ignore `lock` and show items unlocked — accepted (D1 chose UI gate;
  document in changelog-level release notes only if asked).
- Forgot-password reset and Remove password are the only ways to drop a lock; both keep the
  items' target files untouched.

## Trade-offs

- Salted iterated SHA-256 (no PBKDF2/Argon2 crate) — proportionate to a UI gate whose file is
  plaintext; keeps the dependency set unchanged except a direct `getrandom` entry already in the
  lock file.
- Lock state is not persisted (always locked on start when a password exists) — simplest match
  for D2; no "remember unlock" option.
- One dialog with five modes rather than three dialogs — shared layout/keys/tests; mode-specific
  bodies are a match in `render`.

## Operational / Rollback

- Any change is local to the app; deleting `shelf.json` (or the in-app reset) restores an empty
  unlocked shelf, so rollback of the feature is inherently safe.
- Risky edit points: `StoredFile`/parse (must keep skipping bad items), `add_paths_to_shelf`
  notice (user-visible string), `can_drop` closures (drops must not silently vanish — show the
  locked notice where a notice surface exists; drops get the OS no-drop cursor).