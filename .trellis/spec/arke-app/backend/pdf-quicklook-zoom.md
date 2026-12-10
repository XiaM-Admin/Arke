# PDF Quick Look Deep Zoom

## 1. Scope / Trigger

Quick Look's PDF zoom past 300 %, the `Shell::render_pdf_window` contract and the PDF host's
window render. Touches `explorer_preview.rs` (crop state), `shell.rs`, `win.rs`, `remote_shell.rs`,
`win_pdf.rs`, `pdf_session.rs`, `pdf_host.rs`, `pdfium.rs`, `tests.rs`.

## 2. Signatures

```rust
// shell.rs — background thread only, no text layer (the whole-page render carries it)
fn render_pdf_window(&self, path: &Path, page: u32, page_box: (u32, u32),
                     window: [u32; 4], rotate: u8) -> Result<PdfRender, ShellError>;
// Default: Err(ShellError::Unsupported)

// pdf_session.rs
Session::render_window(page, page_box, window, rotate) -> Result<Frame, String>

// pdf_host.rs — Render {width, height} is the whole-page box; `window` = [x, y, w, h]
// inside it, and the frame is the window. Absent window = the old whole-page render.
```

## 3. Contracts

- Two ladders: `DOC_ZOOMS` (text/Markdown/Office) still ends at 3.0; `PDF_ZOOMS` ends at 8.0.
  One `Zoom.doc` index, clamped by the ladder of the body on screen.
- Past 100 % the whole-page render stays capped at `PDF_ZOOM_SIDE` (4096 device px) and acts as
  the base picture. `sync_pdf_crop` (from `sync_same_item`, every render) asks for a window
  render covering the viewport plus `PDF_WINDOW_MARGIN` (25 %) per side, clamped to the page,
  8192 per side and 24 M px. The window is drawn over the base at its page position.
- The window's `page_box` is the **page's own box at the current zoom** (`pdf_page_box`: the
  sheet size, rounded), never the zoomed stage box. The stage is usually a different shape from
  the page; PDFium stretches a page to fill its box, and a window laid out in the stage's shape
  would meet a page-shaped sheet with a different aspect — GPUI then letterboxes the image
  (default `ObjectFit::Contain`), drawing a smaller page inside the sheet. The drawing image
  also sets `ObjectFit::Fill` so rounding can never reintroduce the letterbox.
- Coverage: a window is reused while page, rotation, zoom step and box (the page box) match and
  the window holds the visible rectangle. `PDF_WINDOW_SLACK` (10 % of the viewport) applies only
  on sides where the page leaves room: a window clamped to a page edge (`x == 0`, `x + w == bw`,
  ...) still covers, so being at an edge never triggers a render per frame. One request in
  flight; a refused request (`crop_denied`) is never repeated identically.
- Invalidation: page turn (any `request_pdf_page`), a new whole-page render, rotation, closing
  Quick Look, a new item, `set_preview(None)`, or zoom back to ≤ 1 clears the window and the
  pending request. A late reply is taken only if it equals `crop_pending` and the generation.
- PDFium: `FPDF_RenderPageBitmap(bitmap = window, start = -x, -y, size = page box)`, so the
  window holds the page's own pixels at that scale. Rotation follows the caller's swapped box.
- FakeShell records window calls in `pdf_windows` and returns a window-sized gray picture;
  it asserts the call is off the UI thread like `render_pdf` does.

## 4. Validation & Error Matrix

| Condition | Result |
| --- | --- |
| Window outside the page box, > 8192 per side, > 24 M px, page box > 16384 | host answers an error, the base picture stays |
| Engine refused / file changed | `crop_denied` set; no identical retry, the whole-page image stays |
| Page turn or rotation before the reply | reply dropped (`crop_pending` no longer matches) |
| Zoom back to 100 % | crop and pending request cleared, GPU image dropped via `drop_image_later` |
| Remote path | `NotOnRemote`, local paths delegate to the inner shell |

## 5. Tests

- `win_pdf::tests::a_window_render_matches_the_whole_page` / `..._follows_the_quarter_turn`:
  a window's pixels equal the corresponding crop of the whole render (channel diff ≤ 2).
- `tests::quick_look::pdf_zoom_goes_past_300_percent`: 800 %, one window request, window inside
  the page box and smaller than it, `box_` equals the page's own box, no repeat while covered.
- `tests::quick_look::turning_a_page_drops_the_zoomed_window`: old page's window gone, next
  request is the new page.
- `tests::quick_look::text_zoom_stops_at_300_percent`: text keeps the old ladder.
- `tests::quick_look::wheel_turns_pdf_pages_after_scrolling_them` still passes (base render and
  scrolling unchanged).

## 6. Wrong vs Correct

Wrong: raise `PDF_ZOOM_SIDE` to reach 800 % (a 8192-long A4 page is ~380 MB, and a 600 % page
already exceeds it), or draw the base bitmap larger and call it zoom. Also wrong: lay the
window out in the zoomed **stage** box (`pdf_target()`); on a stage wider than the page it
stretches the page sideways and the image, contained in a differently shaped div, shrinks and
floats inside the sheet (a second smaller page).

Correct: keep the base capped, render the visible window at device scale in the **page's own
box**, reuse it while the viewport stays inside (edge-clamped windows count as covering), and
let a stale or refused window fall back to the base picture.
