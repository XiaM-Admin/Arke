# Shelf lock — implementation plan

Context order: `implement.jsonl` → `prd.md` → `design.md` → this file.
Specs to read before coding: `.trellis/spec/arke-app/backend/modal-dialogs.md`,
`key-bindings.md`, `error-handling.md`, `settings-json.md`, `directory-structure.md`.

## Checklist (ordered)

1. **Pre-flight baseline**
   - `cargo test -p arke-app shelf -- --test-threads=1` and
     `cargo test -p arke-app tests_preview_shelf -- --test-threads=1` on a clean tree; record the
     pass/fail counts (memory: app baseline 1896/12/47 — compare by name set if flaky).
2. **Asset**
   - Add `crates/app/assets/icons/lock.svg` (16×16, `stroke="black"`, width 1.3, round caps —
     match `shelf.svg`), register `Lock => "lock"` in `assets.rs::icons!`.
3. **Data layer (`crates/app/src/shelf.rs`)**
   - Add `getrandom.workspace = true` to `crates/app/Cargo.toml` + workspace dep entry
     (`getrandom = "0.4"`; already in Cargo.lock at 0.4.3).
   - `LockConfig { salt, hash, iterations }` (serde `Serialize/Deserialize`, `Clone`, `PartialEq`;
     base64 via existing `base64` dep — check its workspace wiring in app).
   - `FILE_VERSION` → 2; `StoredFile.lock: Option<LockConfig>` (`#[serde(default,
     skip_serializing_if = "Option::is_none")]`); `parse()` returns `(Shelf, Option<LockConfig>)`
     or extend to a small `Loaded` struct; `load()`/`save()` carry it. Keep the existing
     bad-item skipping.
   - Pure helpers: `make_lock_config(password) -> LockConfig` (random 16-byte salt,
     `SHA256^N(salt‖password)`, `ITERATIONS` = 100_000 prod / small under `#[cfg(test)]`),
     `verify_lock(&LockConfig, &str) -> bool` (constant-time XOR compare).
   - `ShelfStore`: fields `lock: Option<LockConfig>`, `locked: bool`; getters `locked()`,
     `lock_config()`; methods `set_lock(config, lock_now, cx)`, `remove_lock(cx)`,
     `unlock(cx)`; `finish_loading` sets `locked = lock.is_some()`; writer payload becomes
     `(Vec<ShelfItem>, Option<LockConfig>)` (one atomic save).
   - Reset: `remove_lock` + `clear` reuse the existing `edited` flag so a pre-load reset wins.
   - Unit tests in `shelf.rs`: hash round-trip + wrong password; config survives
     save/load (plaintext password absent from JSON); missing `lock` loads unlocked; reset
     clears items and lock; `finish_loading` starts locked when a config is present.
4. **Dialog (`crates/app/src/shelf_lock.rs`)** — modeled on `archive_password.rs`
   - `ShelfLockMode::{Unlock { wrong, busy }, Set, Change, Remove, Reset}`; masked password +
     confirm `TextInput`s (reuse `net_dialog::{button, field, label}`); inline errors
     (mismatch / wrong); Remove/Reset warning bodies, no fields.
   - `ShelfLockEvent::{Unlock(String), Set(String), Change(String), Remove, Reset, Closed}`;
     Enter submits, Esc/veil cancels via `actions!` + `bind_keys(cx)` registered next to
     `archive_password::bind_keys` in `workspace.rs`.
   - `set_wrong`, `set_busy`; `#[cfg(test)]` hooks (`type_for_test`, `submit_for_test`,
     `wrong_for_test`) mirroring the archive dialog.
5. **Workspace slot (`crates/app/src/workspace.rs`)**
   - `shelf_lock: Option<(Entity<ShelfLockDialog>, Subscription)>`; `open_shelf_lock(mode,
     window, cx)` (no-op while a slot is occupied); render child beside `archive_password`
     (~line 3822); `shelf_lock_for_test` accessor.
   - Event handling on background threads (`spawn_thread` + flume + `cx.spawn`):
     Unlock verifies, wrong → `dialog.set_wrong(true)`, right → `store.unlock` + close + focus
     active pane; Set/Change hash then `store.set_lock(config, lock_now)`; Remove/Reset call the
     store directly. A result arriving after Esc must be dropped (compare the slot's entity id
     before applying).
6. **Gating (sealed UI)**
   - `workspace_shelf.rs`: `render_shelf` reads `locked` — hide count, rows, actions and the
     header drag-out; header `can_drop` refuses; expanded content = placeholder (Lock icon,
     locked text, Unlock button, Forgot-password link); `shelf_menu` per mode (locked: Unlock;
     unlocked: existing + Lock now + Set/Change/Remove entry); add `SidebarAction` variants
     (`ShelfUnlock`, `ShelfLock`, `ShelfSetPassword`, `ShelfChangePassword`,
     `ShelfRemovePassword`) routed in `run_shelf_action`; guard `shelf_to_here`.
   - `workspace_rail.rs::rail_shelf`: hide badge and refuse drops when locked.
   - `explorer_shelf.rs::add_paths_to_shelf`: locked → notice `shelf.locked_notice`, no store
     change (covers Ctrl+Shift+A and the item context menu; drops are refused at `can_drop`).
7. **Locales (`crates/app/locales/app.yml`)** — all 7 locales per key:
   `shelf.locked`, `shelf.locked_tip`, `shelf.locked_notice`, `shelf.lock`, `shelf.lock_setup`,
   `shelf.unlock`, `shelf.change_password`, `shelf.remove_password`, `shelf.forgot_password`,
   `shelf_lock.title_unlock/set/change/remove/reset`, `shelf_lock.intro_set`,
   `shelf_lock.confirm_label`, `shelf_lock.mismatch`, `shelf_lock.wrong`,
   `shelf_lock.remove_body`, `shelf_lock.reset_body`, `shelf_lock.remove_ok`,
   `shelf_lock.reset_ok`. Reuse `net.password`, `confirm.cancel`; source strings use `t!` only
   (no raw CJK).
8. **Tests (GPUI)**
   - New module block (e.g. `tests_shelf_lock.rs`, `mod` in `main.rs` test list): locked start
     from a stored config; sealed menu/actions and rail badge; add blocked with notice; unlock
     wrong (dialog stays, `wrong_for_test`) then right (items visible, all windows); lock now;
     change password (new accepted, old rejected after reload); remove password; forgot-password
     reset empties the shelf and leaves disk files.
   - Drive dialogs through `type_for_test`/`submit_for_test` and workspace/menu methods like the
     archive-password and batch-rename tests; wait with the existing `run_until_parked` +
     deadline pattern (hashing is threaded).
9. **Validation / gate**
   - `cargo test -p arke-app shelf -- --test-threads=1`
   - `cargo test -p arke-app tests_preview_shelf -- --test-threads=1`
   - `cargo test -p arke-app ui_text_comes_from_locales -- --test-threads=1`
   - Full: `cargo test -p arke-app -- --test-threads=1` (compare against step-1 baseline).
   - `cargo clippy -p arke-app` at repo root, default features; `cargo fmt`.
   - Manual smoke (optional, native): isolated APPDATA, set password, restart, locked start,
     unlock, reset.

## Risky files / rollback points

- `shelf.rs` file format (step 3): old files must still load; never touch the user's real
  `shelf.json` in tests (memory-only stores or tempdirs).
- `workspace_shelf.rs` menu/render (step 6): existing shelf UI tests
  (`tests_preview_shelf`, `tests_views::tree_rows_feed_the_shelf_drags_and_redo`,
  `tests_sidebar_sections`) must stay green.
- Threaded verify/hash (step 5): Esc-then-late-result must not unlock; guard duplicate dialogs.

## Review gates

- After step 3 (data layer) before UI: unit tests green.
- After step 6 (gating): existing shelf/preview tests green + new locked-state tests.
- Before commit (phase 3): full suite + clippy + locale guard; update
  `.trellis/spec/arke-app/backend/modal-dialogs.md` conventions only if a new modal rule
  emerges (e.g. threaded-verify late-result guard).