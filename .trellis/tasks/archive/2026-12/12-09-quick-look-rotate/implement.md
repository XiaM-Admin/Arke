# Implementation plan — Quick Look rotation

1. **media.rs** — add `rotate_quarter` (image crate `rotate90`/`rotate270`) with unit test.
2. **explorer_preview.rs**
   - `PreviewBody::Image` gains `rotation: u8`; constructors and `look_meta` updated.
   - `media::rotate_quarter` drives `Explorer::rotate_look`; rotate `zoom.full`, recentre pan,
     apply the body rotation when the full image lands.
   - `PdfKey`, `PreviewData::Pdf`, `PdfView`, `request_pdf_page`, `load_pdf` gain the rotate
     quarter; `rotate_pdf` steps it and requests the page.
   - `LookHint` gains the two rotate hints, the footer draws them for Pdf/Image, ids
     `ql-hint-rotate-right` / `ql-hint-rotate-left`.
3. **shell.rs / win.rs / remote_shell.rs / explorer_pdf_pane.rs** — thread `rotate: u8` through
   `render_pdf`; pane and thumbnail calls pass 0.
4. **win_pdf.rs** — swap the fit box for odd rotation, pass it to PDFium, add the rotation to the
   text layer. Unit tests pin dimensions and text rotation.
5. **explorer.rs / explorer_view.rs** — `LookRotateRight` / `LookRotateLeft` actions, key bindings,
   handlers.
6. **locales/app.yml** — seven-language rotate labels.
7. **tests.rs** — FakeShell logs rotations separately (not in `PdfRenderCall`).
8. **tests** — `win_pdf` dimension test, `media` pixel test, `tests_quick_look` key/footer/page
   tests, image rotation body test.
9. **Docs** — update `.trellis/spec/arke-app/backend/media-hosts.md` (render signature, footer
   hints), add a changeset, run fmt/clippy/tests.
