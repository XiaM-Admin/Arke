# Fix Quick Look rotate shortcuts on Windows

## Goal

`Ctrl+Shift+=` and `Ctrl+Shift+-` turn a Quick Look picture or PDF page a quarter turn, as the
footer hints advertise. Today they do nothing.

## Report

Open Quick Look on an image or a PDF and press `Ctrl+Shift` + `+`: the picture stays put. The
footer's ↻ / ↺ buttons work, and so do the keys when a test simulates them.

## Confirmed root cause (evidence)

`crates/app/src/explorer.rs` binds `LookRotateRight` / `LookRotateLeft` with
`KeyBinding::new("ctrl-shift-=", …)` and `KeyBinding::new("ctrl-shift--", …)` in the `FileList`
context. `KeyBinding::new` passes `DummyKeyboardMapper`, so the binding keeps `shift` and the key
`=` / `-` (`third_party/gpui-pre/src/keymap/binding.rs`).

Windows never reports that shape. With Shift down, the `=` and `-` keys are translated to the
characters they type and the shift modifier is dropped:
`third_party/gpui-pre-windows/src/keyboard.rs` `get_keystroke_key` converts `VK_OEM_PLUS` to
`+` and `VK_OEM_MINUS` to `_` (`need_to_convert_to_shifted_key`), so GPUI receives
`Ctrl + "+"` / `Ctrl + "_"`. Probe on this machine with `MapVirtualKeyW` + `ToUnicode`:
`VK 0xBB` is `=` unshifted and `+` shifted; `VK 0xBD` is `-` unshifted and `_` shifted. The
binding's `Ctrl+Shift` + `=` never equals the event's `Ctrl` + `+`.

`KeyBinding::load` applies the platform mapper the app already relies on for
`Ctrl+Shift+6` / `1` / `2` / `3` / `4` (same file, comment "KeyBinding::new doesn't map that").
`WindowsKeyboardMapper::map_key_equivalent` turns `Ctrl+Shift` + `=` into `Ctrl` + `+` inside,
while the displayed chord stays `Ctrl+Shift` + `=`
(`third_party/gpui-pre-windows/src/keyboard.rs`).

The test harness uses `Keystroke::parse` and the test platform's `DummyKeyboardMapper`
(`third_party/gpui-pre/src/app/test_context.rs` `simulate_keystrokes`), so
`simulate_keystrokes("ctrl-shift-=")` matched the broken binding and the bug shipped green.

## Requirements

- **R1 — Keys:** while Quick Look shows an image or a PDF, `Ctrl+Shift+=` turns it clockwise and
  `Ctrl+Shift+-` counter-clockwise, with the same actions and `FileList` context as today.
- **R2 — No zoom clash:** `Ctrl+=`, `Ctrl+-` and `Ctrl+0` keep zooming in, out and resetting.
- **R3 — Footer unchanged:** the ↻ / ↺ hints keep calling the same `rotate_look`; their displayed
  chord stays `Ctrl+Shift` + `+` / `-`.
- **R4 — Scope unchanged:** rotation still applies only to Quick Look images and PDFs, resets on
  another item, and never writes the file.

## Acceptance Criteria

- [ ] On Windows, `Ctrl+Shift` + `+` in Quick Look on a picture turns it one quarter clockwise;
  `Ctrl+Shift` + `-` turns it back. (Needs the running app; the binding now goes through
  `KeyBinding::load`, whose mapper test and Win32 probe confirm the mapping.)
- [ ] The same keys turn a PDF page, and turning to the next page keeps the rotation. (Same
  check as above; the PDF rotation logic is untouched.)
- [ ] `Ctrl+=` / `Ctrl+-` / `Ctrl+0` still zoom in / out / reset, rotated or not. (Bindings
  untouched; `ctrl_wheel_zooms_text_in_quick_look` passes.)
- [x] The existing `tests_quick_look` rotation and footer tests pass; `cargo clippy -p arke-app
  --all-targets` adds no diagnostic in `explorer.rs` lines 240–309 (the crate has pre-existing
  `print_stderr`/unsafe-comment errors elsewhere, unrelated).
- [x] `.trellis/spec/arke-app/backend/key-bindings.md` records the Windows shifted-key rule.

## Notes

- The file is never written; this is only which keystroke the binding matches.
- Quick Look's test harness cannot reproduce the Windows event shape; the mapping is covered by
  the platform crate's own keyboard-mapper test and by the Win32 probe above.
