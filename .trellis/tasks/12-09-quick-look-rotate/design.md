# Design — Quick Look rotation

## State

- `PreviewBody::Image { image, width, height, info, rotation }`: `rotation` is 0–3 quarter
  turns clockwise. `image` and `width/height` always describe the **rotated** picture, so all
  existing fit/zoom geometry keeps working unchanged. `look_meta` un-swaps the dimensions when
  `rotation` is odd, so the details line still reports the file's size.
- `PdfView { rotate: u8 }`: 0–3 quarter turns clockwise on top of each page's own `/Rotate`.
  Rotation belongs to the view, not the page, so turning pages keeps it for the document.

## Images

`media::rotate_quarter(&RenderImage, clockwise)` returns a new `RenderImage` whose pixels are
rotated 90° (image crate `rotate90` / `rotate270`; lossless for quarter turns). It returns
`None` when the image has no frame or no data, and the caller leaves the body alone.

`Explorer::rotate_look(clockwise, window, cx)`:

1. Rotate `image`; swap `width`/`height`; step `rotation`.
2. Rotate `zoom.full` by the same direction when it is loaded, so the high-resolution image
   matches the body.
3. If zoomed, recentre and clamp the pan for the new content size.
4. `cx.notify()`.

`handle_zoom_image` applies the body's current rotation to the newly loaded full image, so a
rotation made while the full image is still loading cannot land unrotated. `load_full_image`
always decodes the file unrotated (EXIF only), hence this conversion is idempotent.

Rotation is dropped with the body when another item is previewed (`set_preview`), so R5 holds.

## PDF

- `PdfKey` gains `rotate: u8`; the cache therefore keeps each page in each rotation.
- `PreviewData::Pdf { rotate, .. }` and `PdfView.pending: Option<(page, target, rotate)>` guard
  stale renders, exactly as the page/target pair does today.
- `PdfView::request_pdf_page` reads `view.rotate`, keys the cache and calls
  `load_pdf(..., rotate)`; page turns, fit changes and rotation all go through it.
- `Shell::render_pdf(path, page, max, rotate)` forwards the quarter turns to
  `win_pdf::render_page`; all other callers (pane, thumbnails) pass 0.
- `win_pdf::render_page`:
  1. `page_size` (PDFium width/height already include the page's `/Rotate`).
  2. For odd user rotation, swap width/height before `fit_page`, so the fitted box follows the
     rotated page.
  3. `session.render(page, width, height, rotate)` — PDFium's `FPDF_RenderPageBitmap` accepts
     quarter turns and renders the page rotated into that box.
  4. Add `rotate * 90` to `PageText.page.rotation` (mod 360). `PdfGeometry` already maps text,
     selection and find through that value, so the overlay follows the picture without new
     mapping code. This requires `PageSize.rotation` to be **degrees**, so `pdf_host` converts
     PDFium's raw 0–3 quarter turns (`rotation() * 90`) in its `Size` and `Text` replies. That
     also fixes text/selection on pages that carry their own `/Rotate`, which `PdfGeometry`
     already expected in degrees.
- `Explorer::rotate_pdf(clockwise, cx)` steps `view.rotate`, then requests the page being shown
  (or the page a turn is already heading to) at the new rotation. The old picture stays until
  the host returns, so there is no blank frame.

## Keys and hints

- Actions `LookRotateRight` / `LookRotateLeft`, bound in the `FileList` context to
  `ctrl-shift-=` and `ctrl-shift--` (the physical `+` and `-` keys). `ctrl-=`, `ctrl--` and
  `ctrl-0` keep their zoom actions.
- Handlers call `rotate_look`; it returns `false` unless Quick Look is open on an image or PDF.
- `LookHint::RotateRight` / `RotateLeft` render as `ql-hint-rotate-right` /
  `ql-hint-rotate-left`, keys `Ctrl+Shift` + `+` / `-`, and call the same `rotate_look`.
  The footer's `rotate` flag is true only for `PreviewBody::Image` and `PreviewBody::Pdf`. Both
  render as **compact glyph buttons** (`↻`/`↺`, `h_ctl_sm`) with the key chord in the tooltip,
  so they fit beside the page hints on a 1200 px card; the preview's hints follow the base ones
  in the order play, seek, pages, rotate.
- New locale keys `preview.ql_hint_rotate_right` / `_left` in all seven languages.

## Risks

- PDFium `size_x`/`size_y` are the **rotated** box (pypdfium2 swaps them the same way);
  `win_pdf`'s unit test pins this by asserting the fitted dimensions of a 200×100 page rotated
  once.
- Image rotation is a UI-thread memory copy: a 1600 px preview is a few milliseconds; the 4096 px
  zoom image is rotated only when it is already loaded. No decode is repeated.
- `PreviewBody::Image` remains one body for Quick Look and the side pane; a rotation made in
  Quick Look is therefore also what the pane shows afterwards. That is view state, not a file
  change, and it resets on the next item.
