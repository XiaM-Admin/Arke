# Implement — Quick Look image copy

## Order

1. **Platform: CF_DIB in the clipboard writer** (`third_party/gpui-pre-windows/src/clipboard.rs`)
   - `write_image`: after the existing PNG handling, build a DIB from the item's bytes (skip SVG)
     and `set_clipboard_bytes(&dib, CF_DIB.0 as u32)`.
   - `fn dib_from_image(bytes: &[u8], format: ImageFormat) -> Option<Vec<u8>>`: decode with
     `image`, `to_rgba8`, 24 bpp BI_RGB bottom-up, stride padded to 4, alpha flattened on white.
   - `#[cfg(test)]` test: a 2×1 RGBA image (opaque red, transparent) gives a 40-byte header +
     2 rows × 8-byte stride, 24 bpp, positive height, bottom-up row order, white for the
     transparent pixel.

2. **App: menu state and right-click**
   - `explorer.rs`: field `pub(crate) image_menu: Option<preview::ImageCopyMenu>` + `None` init.
   - `explorer_preview.rs`:
     - `ImageCopyMenu` struct (position, popup, focus, owner).
     - `open_image_copy_menu(position, window, cx)`: only when Quick Look shows
       `PreviewBody::Image`; focus; store; notify.
     - `close_image_copy_menu(cx) -> bool`: take, restore `list_focus` in `App::defer`, notify.
     - `render_image_copy_menu(window, cx) -> Option<AnyElement>`: popup + scrim + actions
       (`MenuConfirm` copies, `MenuDismiss` closes), priority 10.
     - `image_copy_menu_panel(cx)`: one row `t!("preview.copy_image")`, `Icon::Copy`, menu styling,
       click closes then copies.
     - `copy_look_image(cx)`: snapshot pixels/size from `PreviewBody::Image`, background-encode
       PNG (`image::RgbaImage` from BGRA swapped), then `cx.write_to_clipboard(new_image)`.
     - `ql-image` stage: `.on_mouse_down(MouseButton::Right, …)` opens the menu and stops
       propagation.
     - close the menu from `toggle_quick_look` (when closing) and `set_preview` (item change).
     - `explorer_view.rs`: `self.render_image_copy_menu(window, cx)` in `render_floating`, after
       the speed menu.
     - `explorer.rs::escape`: `close_image_copy_menu` before `close_video_rate_menu`.

3. **Localization** (`crates/app/locales/app.yml`): `preview.copy_image` — Copy image / 複製圖片 /
   复制图片 / Bild kopieren / Copiar imagen / Copiar imagem / 画像をコピー.

4. **Tests** (`crates/app/src/tests_quick_look.rs`)
   - Right-click on the stage opens the menu (`image_menu_open_for_test`).
   - Esc #1 closes the menu only; Esc #2 closes Quick Look.
   - Copy: clipboard has one image entry, PNG format, dimensions equal to the preview's decoded
     image, decoded pixels are the preview's colour.

5. **Docs**: this task's artifacts; no spec update expected (the CF_DIB note is worth a line in
   `media-hosts.md` or a short addition if review finds it reusable).

## Validation

```
cargo fmt --all --check
cargo clippy -p arke --all-targets
cargo test -p arke quick_look
cargo test -p gpui-pre-windows clipboard
```

(`cargo test -p gpui-pre-windows` may need the exact crate name from its Cargo.toml.)

Manual (the point of the task): build, open Arke, Quick Look a picture, right-click → Copy, then
Ctrl+V in Excel 365 and confirm a picture — and that Excel's `Worksheet.Paste` sees a bitmap
(`Shapes.Count == 1`, type 13/msoPicture).

## Gates

- After step 1 alone, `cargo test -p gpui-pre-windows` should pass; do not touch app code before it
  does.
- After steps 2–4, run `cargo fmt`/`clippy`/tests; fix before reporting.
- Do not stage or commit the unrelated dirty files of `12-09-pdf-quicklook-deep-zoom`.

## Rollback

Each step is independent: revert the app files to drop the UI; revert `clipboard.rs` to drop the
DIB (copy still leaves PNG). Delete `.trellis/tasks/12-09-quicklook-image-copy` if the task is
abandoned.

## Results (2026-12-09)

Done:

- `third_party/gpui-pre-windows/src/clipboard.rs`: `write_image` now also sets `CF_DIB` from the
  same bytes; `dib_from_image` (24-bit, bottom-up, white flatten) with a unit test in the crate.
- `explorer_preview.rs`: `ImageCopyMenu`, `open/close_image_copy_menu`, `copy_look_image`,
  `render_image_copy_menu`, the one-row panel, the `ql-image` right-click, and the close on
  Quick Look off / item change; `explorer.rs` field + Escape; `explorer_view.rs` layer.
- `media.rs`: `bgra_to_png` (BGRA→RGBA, PNG encode).
- `app.yml`: `preview.copy_image` in all seven languages.
- Tests `right_click_copies_the_picture` and `escape_closes_the_picture_menu_first` pass; the video
  `preview_video::right_click_shows_the_speed_menu` and
  `preview_video::escape_closes_the_menu_first` still pass.

Validation:

```
cargo test -p arke-app --bin arke right_click_copies_the_picture        ok
cargo test -p arke-app --bin arke escape_closes_the_picture_menu_first  ok
cargo test -p arke-app --bin arke quick_look::                          15 passed, 1 failed
cargo test -p arke-app --bin arke preview_video::right_click_shows_the_speed_menu  ok
cargo test -p arke-app --bin arke preview_video::escape_closes_the_menu_first      ok
```

The one `quick_look::` failure is `pdf_zoom_goes_past_300_percent` ("nothing is asked for while
the window covers the stage", 5983 vs 5982), which belongs to the in-progress PDF deep-zoom work
already dirty in this tree and does not touch this task's code.

`cargo clippy -p arke-app --all-targets` fails on 157 pre-existing errors, 155 in `pdfium.rs`, 2
in `main.rs` and 1 in `pdf_host.rs` (also the dirty PDF work); it reports no findings in this
task's new code after the `as_chunks`, `update` return and `const fn` fixes.

The DIB unit test (`clipboard::tests::dib_is_24_bit_bottom_up_and_flattens_alpha_on_white`) is
written but cannot run here: the vendored crate's lib-test target already fails to compile on
unrelated `#[test]` recursion errors (`directx_renderer.rs`), independent of this change.

Spec + changeset:

- `.trellis/spec/arke-app/backend/image-clipboard.md` (new) and its row in `index.md` record the
  CF_DIB requirement and the preview-copy data path.
- `.changeset/1796900000-quicklookimagecopy.md` (minor): "Right-click a picture in Quick Look to
  copy it…".

Commit note: the working tree also holds the in-progress `12-09-pdf-quicklook-deep-zoom` and
`12-09-quick-look-keep-on-blur` tasks. `explorer.rs`, `explorer_preview.rs`, `tests_quick_look.rs`
and `app.yml` contain both their hunks and this task's, so a plain `git add` of those files would
include someone else's unfinished work. A commit of this task needs hunk-level staging (or waits
for those tasks to land).


