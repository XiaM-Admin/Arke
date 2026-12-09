# Implement — PDF Quick Look deep zoom

Order: engine window render → host/session → shell → preview state → drawing → triggers →
tests → docs/changeset. Validate after each layer; the app must keep compiling between
layers (each lower layer is additive and has a default/unused path).

## 1. Engine window render (`pdfium.rs`)

1. Add `Page::render_window(page, window, rotate)` next to `render`: same bitmap/flags, but
   bitmap = window `w × h`, `FPDF_RenderPageBitmap(bitmap, page, -x, -y, page_w, page_h,
   rotate, FLAGS)`. Guards: page sides ≤ 16384, window sides ≤ 8192, window inside the page,
   window pixels ≤ 24 M.
2. Keep `render()` unchanged (whole page, 8192 guard) for existing callers.

## 2. Host + session (`pdf_host.rs`, `pdf_session.rs`)

1. `Request::Render` gains `#[serde(default)] window: Option<[u32; 4]>`; `handle` passes it to
   `render_window` when present, `render` otherwise. Frame size = the rendered bitmap.
2. `Session::render_window(page, page_box, window, rotate) -> Result<Frame, String>` mirrors
   `render`, filling `width/height = page_box`, `window = Some(...)`.
3. Host test: add a case to `pdf_host`'s tests (or `win_pdf`'s) that renders a tiny PDF's page
   whole and then a window of it at the same scale, and asserts the window's pixels equal the
   corresponding crop of the whole render (allowing no difference: same matrix and scale).

## 3. Shell (`shell.rs`, `win.rs`, `remote_shell.rs`, `tests.rs`, `win_pdf.rs`)

1. `Shell::render_pdf_window(path, page, page_box, window, rotate)` default `Unsupported`.
2. `win_pdf::render_page_window`: open session, `page_size`, swap for odd rotation, clamp
   `page_box`/`window`, call `Session::render_window`, return `PdfRender` with `text: None`
   and empty labels/outline (the base render owns them).
3. `win.rs` delegates; `remote_shell` returns `NotOnRemote` for remote paths, else inner.
4. `FakeShell` returns a `window`-sized image and records `(path, page, page_box, window,
   rotate)` in a new `pdf_windows` list.

## 4. Preview state (`explorer_preview.rs`)

1. `PDF_ZOOMS` ladder (ends at 8.0); `doc_zoom()` / `step_doc_zoom()` use the body's ladder;
   `Zoom.doc` stays one index and is clamped by the active ladder.
2. `PdfCrop`, `CropRequest`, `PreviewData::PdfCrop`; `PdfView.crop`, `.crop_pending`.
3. `sync_pdf_crop(cx)` called from `sync_preview` next to the existing PDF target sync:
   geometry + coverage test from `design.md`; spawn `"pdf-crop"` thread
   (`shell.render_pdf_window`), send `AppEvent::Preview` with the current `preview_gen`.
4. `handle_pdf_crop`: accept only when `crop_pending` matches the reply; store the crop,
   notify. Stale/mismatched replies are dropped.
5. Clear crop + pending in `request_pdf_page`, on page render arrival, `set_preview(None)`,
   `reset_doc_zoom`, closing Quick Look, rotation, and when `doc_zoom() <= 1`.

## 5. Drawing

1. `pdf_page_sheet(..., crop: Option<&PdfCrop>, ...)`: base image first, then the crop as an
   absolute child mapped by `window / box_` → sheet size, only when page/rotate/zoom match.
2. Pass `Some(crop)` from `pdf_look`'s zoomed branch, `None` from `pdf_stage_page` and the
   pane path.

## 6. Tests (`tests_quick_look.rs`)

1. Zoom a PDF with Ctrl+wheel to the top of the ladder: `doc_zoom()` reaches 8.0 and the chip
   shows `800%`; text still tops out at 3.0.
2. `FakeShell.pdf_windows` gets a window render after the zoom, its window ≤ page box and
   inside it, and no window render again while the page stays covered (simulate a small scroll
   inside the margin, then a large scroll → new window).
3. Page turn/rotate clears the crop: after `view.turning_to()`/render, no stale window; a late
   reply with an old window is ignored (drive `handle_pdf_crop` directly if simpler).
4. Existing PDF tests keep passing (the ladder change only affects the max step).

## 7. Validation

```
cargo check -p arke-app
cargo test -p arke-app --lib quick_look
cargo test -p arke-app --lib pdf
cargo clippy -p arke-app --all-targets -- -D warnings   # or the repo's clippy command
```

Manual: open a vector PDF, Ctrl+= to 800 %, scroll/drag; check sharp text and that the page
does not jump when the window arrives.

## 8. Wrap-up

- Changeset (`cargo xtask changeset`? use the existing `.changeset` flow), spec update if a
  non-obvious rule emerged (window render budgeting), commit per the Trellis 3.4 plan.

## Result

- Engine: `Page::render_area`/`render_window` added; `render` calls `render_area` with the whole
  page. Window test lives in `win_pdf::tests` (`a_window_render_matches_the_whole_page`,
  `a_window_render_follows_the_quarter_turn`, fixture `colored_pdf`), comparing window pixels to
  the same crop of the whole render.
- Protocol: `pdf_host::Request::Render.window`; `pdf_session::render_window`/`render_in`.
- Shell: `render_pdf_window` on `Shell`, `win_pdf::render_page_window`, `win.rs` delegation,
  `remote_shell` local/`NotOnRemote`, `FakeShell` records `pdf_windows` and builds a grey window.
- Preview: `PDF_ZOOMS` ends at 8.0, `doc_zooms`/`step_doc_zoom` pick the ladder by body (text
  keeps 3.0); `sync_pdf_crop` each frame, 25 % margin, 8192 side / 24 M px budget, 10 % shrink
  slack; `handle_pdf_crop` accepts matching generation only; page turn, rotation, whole-page
  render, zoom ≤ 1 and close clear the crop.
- Drawing: whole page first, window on top mapped by `window / box_`, only when page, rotation,
  zoom and box all match.
- Tests: `pdf_zoom_goes_past_300_percent` (12 × `ctrl-=` → 800 %; the crop on screen is a real
  window smaller than the page; idle makes no further request), `turning_a_page_drops_the_zoomed_window`,
  `text_zoom_stops_at_300_percent`. `pdf_crop_for_test` returns `(page, box_, window)` so the test
  can assert the window against its own page box (the last request may belong to an earlier step).
- Validation: `cargo check -p arke-app --bin arke`; quick_look module green (37 tests) after the
  accessor fix; `cargo fmt -p arke-app`. Clippy has pre-existing repo-wide denials (pdfium FFI
  blocks); new unsafe blocks carry `// SAFETY:`.


- After step 3 (lower layers additive; app unchanged) — revert engine/protocol if needed.
- After step 4/5 (feature behind `doc_zoom() > 1`); removing `PDF_ZOOMS` returns the old max.
