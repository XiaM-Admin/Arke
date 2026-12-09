# Image Clipboard Formats

How Arke puts a picture on the Windows clipboard so other programs paste it as a picture, not as
a file.

## What the platforms write

- `gpui::ClipboardItem::new_image(&Image)` goes to `gpui-pre-windows`' `clipboard.rs::write_image`.
  It registers the image's own format (`PNG`, `GIF`, `JFIF`) and, for non-PNG, a converted `PNG`
  copy.
- Since the Quick Look copy menu (`12-09-quicklook-image-copy`), `write_image` also writes a
  `CF_DIB` built from the same bytes. `dib_from_image` decodes them with `image`, flattens alpha
  onto white, and writes a packed 40-byte `BITMAPINFOHEADER` + 24-bit, bottom-up, 4-byte-padded
  rows (72 DPI).
- SVG is skipped: the `image` crate cannot rasterize it, and GPUI has no raster copy to reuse.

## Why CF_DIB

Office's Paste is not driven by the registered `PNG` clipboard format (the PNG path was never
observed to work; treat it as unverified). Verified on Office 365 before this change:

- `CF_HDROP` only (Explorer `Ctrl+C` on a file) → `Worksheet.Paste` fails with "cannot paste data".
- `CF_BITMAP`/`CF_DIB` → pastes a picture.
- 24-bit DIB, white flatten → the same shape as the verified helper tool; 32-bit alpha is not
  reliably treated as transparent by Office.

So any new "copy image" entry that should paste into Excel must go through a writer that sets
`CF_DIB`. Keep the DIB in `gpui-pre-windows`' `write_image` rather than in each caller.

## Copying a Quick Look picture

`PreviewBody::Image` holds a `RenderImage` decoded by `arke_core::thumbs::decode_photo` (EXIF
orientation applied) and rotated by the Quick Look rotate key. Its bytes are BGRA (not
premultiplied for photos: `media::to_render_image` only swaps R/B) and already turned, so:

- copy the stage's pixels, do not rotate again;
- `media::bgra_to_png` swaps BGRA back to RGBA and encodes PNG (run it on
  `cx.background_spawn`, then `cx.write_to_clipboard` on the UI thread);
- the PNG is the preview's decoded size (1600 px on the long side, `IMAGE_SIDE`), not the file's
  original resolution — acceptable for pasting into a spreadsheet, and stated in the task PRD.

## Tests and known limits

- App-level: `tests_quick_look.rs::right_click_copies_the_picture` reads the test clipboard's
  `ClipboardEntry::Image`, checks PNG format, size and pixel colour.
- The platform DIB unit test cannot run in this tree: `cargo test -p gpui-pre-windows --lib`
  already fails to compile on unrelated `#[test]` recursion errors in `directx_renderer.rs`.
  The helper test lives in `clipboard.rs` for upstream/CI once that is fixed.
- `cargo clippy -p arke-app --all-targets` currently fails on pre-existing errors in `pdfium.rs`,
  `main.rs` and `pdf_host.rs` (PDF deep-zoom work in progress); check only the files this task
  touched when using it as a gate.
