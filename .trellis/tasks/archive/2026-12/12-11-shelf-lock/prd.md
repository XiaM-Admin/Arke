# Shelf lock with password

## Goal

Users can lock the shelf (暂存架) behind a password; while locked, the shelf's
contents cannot be viewed — or operated on — without entering the password.

## Background / Confirmed Facts

- Shelf items are path-only entries persisted in `%APPDATA%\Arke\shelf.json`
  (`crates/app/src/shelf.rs`: `ShelfStore`, `StoredFile { version, items }`).
- Sidebar UI: `crates/app/src/workspace_shelf.rs` renders the Shelf row + item
  list; header click toggles open/closed; right-click menu has Copy here /
  Move here / Clear; each item row has reveal, remove, drag-out; the whole row
  drags out too. Buttons under the list repeat Copy/Move/Clear.
- Compact rail (`workspace_rail.rs::rail_shelf`) shows the shelf icon and item
  count, accepts drops, and opens the sidebar on click.
- Add paths: Ctrl+Shift+A / context menu "Add to shelf" → `explorer_shelf.rs::
  add_paths_to_shelf`; drops on the sidebar row / rail. All routes end in
  `add_paths_to_shelf`.
- "Copy here/Move here" → `explorer_shelf.rs::shelf_to_here`.
- Existing password dialog to reuse as template:
  `crates/app/src/archive_password.rs` (masked `TextInput`, Enter/Esc, wrong
  password feedback, modal veil). Workspace modals follow
  `.trellis/spec/arke-app/backend/modal-dialogs.md`; each workspace window
  `observe`s the shelf store (`workspace.rs:960`) so all windows refresh.
- Hashing: `sha2` is already a direct dependency of `arke-app`; `getrandom`
  0.4 is already in `Cargo.lock` (transitive) for salt bytes.
- i18n: all UI strings in `crates/app/locales/app.yml`, 7 locales per key
  (en, zh-TW, zh-CN, de, es, pt-BR, ja). Raw CJK literals banned in sources;
  theme tokens only for styling.

## Decisions (user-confirmed)

- **D1 Protection level**: UI gate only. `shelf.json` keeps item paths in
  plaintext; the password hash (salted, iterated SHA-256) is stored there.
- **D2 Lock timing**: if a password is set, the shelf starts locked on every
  app start. A manual "Lock" is also available mid-session. Unlock lasts for
  the session (all windows) until locked again or the app exits.
- **D3 Locked behavior (fully sealed)**: item rows, item count (header + rail
  badge), Copy/Move/Clear/remove/reveal and drag-out are all hidden/blocked;
  drops onto the sidebar row or rail are rejected; "Add to shelf" (keyboard
  and context menu) is refused with a notice. Clicking the locked row expands
  a placeholder with an Unlock button and a "Forgot password?" link.
- **D4 Password management**: first lock sets a password (enter + confirm);
  menu offers Lock now, Change password…, Remove password…; locked placeholder
  offers Unlock… and Forgot password? → confirm → clears the shelf's item
  list (files on disk untouched) and removes the password. No other reset.

## Requirements

1. **Password-protected lock**: setting a password (two matching entries)
   locks the shelf immediately and persists the salted hash in `shelf.json`.
2. **Startup lock**: loading a shelf file that holds a lock config starts the
   storage session locked.
3. **Sealed while locked**: per D3, no item names, counts, menu actions
   (Copy/Move/Clear/remove/reveal), drag-out, or drops are available; adding
   via keyboard/context menu shows a localized "shelf is locked" notice.
4. **Unlock**: the locked placeholder's Unlock button (or the right-click
   menu) opens a masked password dialog; correct password unlocks the session
   (all windows); wrong password shows an inline error and keeps the dialog.
5. **Changes**: Change password replaces the stored hash (session stays
   unlocked). Remove password deletes it (shelf stays unlocked, no lock on
   next start).
6. **Forgot password**: confirmation dialog warns, then clears all shelf
   items and the password (disk files untouched), leaving an empty unlocked
   shelf.
7. **Persistence/compat**: `lock` is an optional field in `shelf.json`
   (`FILE_VERSION` → 2); files without it load untouched; old builds reading
   a locked file simply ignore the field. Password changes save like item
   changes (debounced background writer).
8. **i18n/theming**: every new string lives in `app.yml` in all 7 locales;
   styling uses theme tokens; a new padlock SVG icon joins `assets/icons`
   (single-color, 16×16, stroke 1.3, same style as `shelf.svg`).

## Acceptance Criteria

- [ ] Menu "Set password and lock…" → dialog with Password + Confirm
      (masked). Mismatch shows an inline error; matching non-empty entries
      lock the shelf at once; `shelf.json` contains a `lock` object with
      salt/hash/iterations (never the password).
- [ ] After restart, the shelf renders locked (placeholder only): no item
      names/counts anywhere, including the rail badge; collapsing and opening
      again still shows the placeholder.
- [ ] While locked: header/rail drops show no drop highlight and are not
      accepted; Ctrl+Shift+A and the row context menu "Add to shelf" leave the
      store unchanged and show the locked notice; no Copy here/Move here/
      Clear entries or buttons are reachable.
- [ ] Unlock via placeholder button; wrong password → inline "incorrect"
      error, dialog stays; correct password → items appear in every window;
      right-click menu on the locked row also offers Unlock.
- [ ] While unlocked with a password set: "Lock now" seals the shelf again;
      "Change password…" (new + confirm) persists a new hash and the next
      app start accepts only the new one; "Remove password…" confirms,
      removes the lock, and the next start is unlocked.
- [ ] "Forgot password?" → confirm → shelf items cleared, password removed,
      shelf unlocked and empty; the shelf's target files on disk are
      untouched.
- [ ] An old `shelf.json` without `lock` loads as before (unlocked, no
      password).
- [ ] `cargo test -p arke-app` (per repo workflow, `--test-threads=1`) passes:
      new unit tests cover hash round-trip/wrong password, file round-trip
      with lock, and reset; new GPUI tests cover the locked start, sealed
      UI/actions, unlock (wrong/right), and forgot-password reset.
- [ ] `cargo clippy` (repo root, default features) and the i18n source
      guards report no new warnings.

## Out of Scope

- Encrypting `shelf.json` contents or the shelf's target files at rest
  (explicitly D1: UI gate only).
- Idle auto-lock timers, per-window locks, or auto-lock on minimize.
- Password recovery other than the in-app reset in D4 (no security questions,
  no recovery codes).
- Brute-force throttling of the unlock dialog (the file is plaintext anyway).
- Locking other app surfaces (tabs, recycle bin, etc.).