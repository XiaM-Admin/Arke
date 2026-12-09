# Design — Quick Look image copy

## Boundaries

Change lives in three places:

1. `crates/app/src/explorer_preview.rs` — the menu, its state, the copy action, and the right-click
   hook on the `ql-image` stage. `crates/app/src/explorer.rs` — one field for the menu state and its
   initial value. `crates/app/src/explorer_view.rs` — add the menu to the floating layers.
2. `third_party/gpui-pre-windows/src/clipboard.rs` — `write_image` also writes `CF_DIB`. This is
   where all Arke clipboard image writes go, so the Excel-compatible bitmap is available to any
   present or future "copy image" entry, not only Quick Look.
3. `crates/app/locales/app.yml` — `preview.copy_image` in the seven shipped languages.

No shell extension, no external process, no file-drop change, no new crate.

## Why CF_DIB, and where

Earlier in this task the user verified on Office 365: a clipboard with only `CF_HDROP` fails in
Excel ("cannot paste data"); a clipboard with a bitmap pastes as a picture. GPUI's
`ClipboardItem::new_image` currently writes only registered `PNG`/`GIF`/`JFIF` formats — formats
Excel's Paste does not turn into a picture. So the app's image clipboard write must also put a
`CF_DIB` (and the platform writer is the single place that owns the clipboard).

`write_image` already decodes the image once for the PNG copy; the DIB is built from the same
decoded pixels. 24-bit BI_RGB, bottom-up, rows padded to 4 bytes, alpha flattened onto white —
the same shape as the verified helper tool (`ClipImagePaste.cs`). Header DPI 2835 (72 DPI) as in
that tool; Excel sizes the pasted shape by pixels.

Tradeoff: decoding a PNG again for the DIB costs a few ms on the UI thread for a 1600 px picture.
Accepted: copy is a one-off click, and keeping the clipboard write synchronous keeps the action and
its tests simple. SVG is skipped (the `image` crate cannot rasterize it).

## Data flow

```
right-click on ql-image stage
  → open_image_copy_menu(position)
      focus a fresh handle, store { position, popup::Single, focus, owner }
  → menu panel (one row "复制") → copy_look_image(cx)
      take PreviewBody::Image's Arc<RenderImage>
      pixels = image.as_bytes(0)  (BGRA, already rotated by EXIF/manual rotate)
      (w, h) = image.size(0)
      cx.spawn: background_spawn encode PNG (BGRA→RGBA, image::Frame write_to PNG)
                 then on the UI thread cx.write_to_clipboard(ClipboardItem::new_image(Image::from_bytes(Png, png)))
  → gpui-pre-windows write_image: set "PNG" + CF_DIB (decoded from those bytes) + close
```

`PreviewBody::Image` holds the pixels already rotated to `rotation` (rotate_image_look replaces the
image and swaps width/height), so the copy needs no rotation math and copies what the stage shows.

Encoding runs on the background executor so a large preview cannot stall the frame; the clipboard
write happens in `this.update` on the UI thread.

## Menu state and lifecycle

```rust
pub(crate) struct ImageCopyMenu {
    position: Point<Pixels>,
    popup: crate::popup::Single,
    focus: gpui::FocusHandle,
    owner: gpui::AnyWindowHandle,
}
```

Stored on `Explorer` as `pub(crate) image_menu: Option<ImageCopyMenu>`; one at a time.
`render_image_copy_menu` mirrors `render_video_rate_menu`:

- `popup.ensure(Anchor::At(to_screen(position)), …)` draws the panel in its own window.
- A full-viewport scrim under the panel closes it on left/right press without touching the card.
- Scrim carries `key_context("ContextMenu")`, `track_focus(focus)`, and actions:
  `MenuConfirm` → copy, `MenuDismiss` → close. Up/Down are not needed with one row; Enter is.
- Priority 10, the same layer as the speed menu (the two never coexist: one preview body at a
  time).

The row itself copies the edit-menu row look: `Icon::Copy` glyph, label, rounded hover wash,
`a11y_menu_item`, `aria_keyshortcuts` omitted (no shortcut), height `h_ctl_sm + s_4`, min width
160 px.

Close paths: click-away (scrim); Esc (`Explorer::escape` checks `close_image_copy_menu` before
`close_video_rate_menu`); Quick Look closing (`toggle_quick_look` when turning off); preview item
changing (`set_preview`); `popup.ensure`'s own dismiss callback (window closed).

`close_image_copy_menu` restores focus to `list_focus` if the menu had it, like
`close_video_rate_menu`, and returns whether it was open.

## Right-click hook

`.on_mouse_down(MouseButton::Right, …)` on the `ql-image` stage (next to the existing left-press
zoom handler):

- only when the preview body is `Image` (the stage is only built for images anyway);
- `open_image_copy_menu(e.position, window, cx)`; `cx.stop_propagation()`.

Right-click on the video stage is unchanged (its own handler opens the speed menu); PDF/text
stages have no handler.

## Tests

- `tests_quick_look.rs` (GPUI): open a PNG preview, right-click the stage, assert
  `image_menu_open()`; Esc closes the menu and leaves `quick_look == true`; a second Esc closes
  Quick Look; choose Copy → `cx.read_from_clipboard()` has an `Image` entry whose format is PNG
  and whose decoded size equals the preview's image size.
- `gpui-pre-windows/src/clipboard.rs`: unit test for the DIB builder — 24 bpp, bottom-up rows,
  4-byte stride, white flatten of a transparent pixel.
- Existing video-menu tests must keep passing (right-click on video still opens the speed menu).

## Risks

- Excel might choose the registered `PNG` format over `CF_DIB` and fail; both are present, so it
  falls back. Verified by hand after implementation.
- Copying the preview means 1600 px max, not the file's original resolution. Stated in the PRD;
  the alternative (decode the file again at full size) costs a second decode per copy and is not
  needed for pasting into a spreadsheet.
- Touching `third_party/gpui-pre-windows` adds a local patch to a vendored crate; the change is
  small, Windows-specific, and covered by a unit test.
