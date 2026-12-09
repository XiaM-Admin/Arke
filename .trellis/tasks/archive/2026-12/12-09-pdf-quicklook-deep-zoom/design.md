# Design — PDF Quick Look deep zoom

## Context

- `crates/app/src/explorer_preview.rs`: `Zoom.doc` indexes `DOC_ZOOMS` (ends at 3.0);
  `pdf_target()` / `look_pdf_box()` cap a whole-page render at `PDF_ZOOM_SIDE = 4096`
  device pixels; `sync_preview()` runs on every render and, when the PDF's stored target
  differs from the wanted one, calls `request_pdf_page()`; that is the existing
  "zoom re-renders the page" path, so nothing new is needed there.
- `crates/app/src/win_pdf.rs`: one host session per render (`Session::open`, full file read),
  `MAX_SIDE = 4096` for `fit_page`.
- `crates/app/src/pdf_host.rs` / `pdf_session.rs` / `pdfium.rs`: `Render {width, height,
  rotate}` renders the whole page into a bitmap of that size (PDFium `FPDF_RenderPageBitmap`
  with start 0,0 and size = bitmap size).
- `crates/app/src/shell.rs`: `Shell::render_pdf(path, page, max, rotate)`; implemented by
  `win.rs` (→ `win_pdf`), `remote_shell.rs` (local only), `tests.rs` (`FakeShell`).

## Route

Two layers:

1. **Deeper ladder** for PDFs only. Keep `DOC_ZOOMS` (text/Markdown/Office max 300 %) and add
   `PDF_ZOOMS = [0.75, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4., 5., 6., 8.]`.
   `Zoom.doc` stays one index; `Explorer::doc_zoom()` uses the ladder of the body on screen
   (`PreviewBody::Pdf` → `PDF_ZOOMS`, anything else → `DOC_ZOOMS`) and clamps the index to
   that ladder, so switching from an 800 % PDF to a text file lands on 300 %.

2. **Window render** of the visible part of the page, at device resolution, drawn over the
   whole-page image. The whole-page image remains the base (blurry while the window is on
   its way) so the page never goes blank.

## Data flow

```
Explorer::sync_preview (every render)
  └─ sync_pdf_crop(cx)                     (Quick Look + PDF + zoom > 1 only)
       ├─ want = crop_wanted()             geometry from stage, scroll offset, pdf_target()
       ├─ skip if pending == want, or crop covers the visible rect
       └─ spawn "pdf-crop" thread: shell.render_pdf_window(path, page, box, window, rotate)
             └─ win_pdf::render_page_window → Session::render_window
                   └─ host Request::Render { width, height, window }
                         └─ pdfium::Page::render_window (bitmap = window size,
                            RenderPageBitmap(start = -x, -y, size = page box))
             └─ AppEvent::Preview(PreviewData::PdfCrop { page, box, window, image })
  └─ handle_pdf_crop: accept only if it matches crop_pending; store view.crop
```

## Interfaces

`pdfium.rs`:

```rust
pub(crate) fn render_window(
    &self,
    page: (u32, u32),        // whole page, device px
    window: (u32, u32, u32, u32), // x, y, w, h inside the page
    rotate: i32,
) -> Option<Render>          // bitmap = window size
```

Guards: page sides ≤ 16384, window sides ≤ 8192, window inside page, window pixels ≤ 24 M.
Bitmap filled white, then `render_page_bitmap(bitmap, page, -x, -y, page_w, page_h, rotate,
FPDF_ANNOT | FPDF_LCD_TEXT)`.

`pdf_host.rs`:

```rust
Render { id, doc, page, width, height, rotate, #[serde(default)] window: Option<[u32; 4]> }
```

`width/height` are the whole-page box; `window` (when present) renders only that rectangle,
returned as the frame (frame width/height = window w/h).

`pdf_session.rs`: `render_window(page, page_box, window, rotate) -> Result<Frame, String>`.

`shell.rs`:

```rust
fn render_pdf_window(
    &self,
    path: &Path,
    page: u32,
    page_box: (u32, u32),
    window: (u32, u32, u32, u32),
    rotate: u8,
) -> Result<PdfRender, ShellError> { let _ = ...; Err(ShellError::Unsupported) }
```

- `win.rs` → `win_pdf::render_page_window` (same host session flow, no text extraction:
  the base render already carries the text layer).
- `remote_shell.rs` → `NotOnRemote` for remote paths, else inner.
- `tests.rs` (`FakeShell`) → gray `window`-sized image, records `(path, page, window)` so
  tests can assert the window.

`explorer_preview.rs`:

```rust
pub(crate) struct PdfCrop {
    page: u32,
    rotate: u8,
    zoom: usize,            // Zoom.doc when it was asked for
    box_: (u32, u32),       // whole page device box
    window: [u32; 4],       // x, y, w, h inside box_
    image: Arc<RenderImage>,
}
struct CropRequest { page: u32, rotate: u8, zoom: usize, box_: (u32, u32), window: [u32; 4] }
```

`PdfView { crop: Option<PdfCrop>, crop_pending: Option<CropRequest> }`.
`PreviewData::PdfCrop { page, rotate, zoom, box_, window, image }`.

## Geometry

In `pdf_look`, zoomed (> 1):

- `stage = look_area()`; `area = look_pdf_area()`; `page = fit_rect(area, base render dims)`
  (the same size the sheet is drawn at).
- `content_w = max(page.width + 2*pdf_pad(), stage.width)`;
  `page_left = (content_w - page.width) / 2`; `page_top = pdf_pad()`.
- Scroll offset `o = look_scroll.offset()` (negative when scrolled); the visible rectangle in
  page coordinates is `(-o.x - page_left, -o.y - page_top, stage.width, stage.height)`,
  intersected with the page.
- Margin: 25 % of the viewport each side, clamped to the page; convert to device px with the
  window's scale factor and round up. Shrink the margin if the window would exceed the caps
  (8192 side, 24 M px); the visible part always wins over the margin.
- `box_ = pdf_target()` at the same moment (the capped whole-page device box).
- Coverage test: a stored crop covers the request when `page`, `rotate`, `zoom` match,
  `box_` is within `close_enough`, and the stored window (inset by 10 % of the viewport each
  side) still contains the visible device rectangle. Otherwise ask again; never ask while a
  matching request is pending.

## Drawing

`pdf_page_sheet(view, size, raised, crop, cx)` draws the base image full-size, then, when
`crop.page`/`rotate`/`zoom` match the view, an absolutely positioned `img(crop.image)` whose
`left/top/width/height` map `crop.window` through `crop.box_` onto the sheet's `size`
(ratios, so rounding differences between box and sheet do not matter). No crop above 1×
or at exactly 1×.

## Invalidation

Clear `crop` + `crop_pending` when: `request_pdf_page` runs (page turn, rotation, resize
target change), the page render arrives, the preview closes/clears, a new item starts, or
zoom returns to ≤ 1. Late crop replies match `crop_pending` (page/rotate/zoom/box/window) or
are dropped, so a rotation/page turn can never draw an old region.

## Tradeoffs

- Each window render opens a PDF host session and re-reads the file — the same cost as the
  existing whole-page renders on zoom/page turn. Crops are small (viewport + margin, ~4–6 M
  px), so raster time stays low; the no-per-frame coverage slack keeps requests rare during
  panning. A persistent session (planned for a later task) would remove the re-read.
- No cache for crops: panning back re-renders. Acceptable for the first cut; the base image
  covers the wait.
- Memory: base render ≤ 4096 long side (~95 MB worst case) + crop ≤ 24 M px (~96 MB worst
  case, usually ~12 MB).

## Compatibility / rollback

- Rendered frames without `window` behave exactly as today (`#[serde(default)]`), so host,
  session and shell stay backward compatible; the app feature is inert until
  `sync_pdf_crop` runs.
- Revert: remove `PDF_ZOOMS` and the crop call sites; the rest is additive.
