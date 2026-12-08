# Arke PDF Quick Look baseline (2026-12-08)

Task: `12-08-pdf-quicklook-pdfjs-alignment`

This records what the spacebar PDF preview does today, with file:line evidence, so the
pdf.js benchmark compares like with like.

## Engine and pipeline

- The renderer is `Windows.Data.Pdf` (WinRT), chosen deliberately: "No third-party PDF
  library: the page is rendered to PNG in an in-memory stream and decoded with the `image`
  crate." `crates/app/src/win_pdf.rs:1-3`.
- One page is rendered at a time. `render_page(path, page, max)` opens the file with
  `StorageFile::GetFileFromPathAsync`, calls `PdfDocument::LoadFromFileAsync` (no password
  argument), clamps the requested box to 4096 px on the longest side, renders with
  `PdfPageRenderOptions`, reads PNG bytes and decodes to RGBA.
  `crates/app/src/win_pdf.rs:16-17`, `:34-83`.
- The `Shell` trait exposes a synchronous `render_pdf` plus `pdf_thumbnail`; both return a
  `PdfRender { pages, image }`. `crates/app/src/shell.rs:1420-1439`.
- `win_pdf` is called directly from Arke's process on a background thread:
  `crates/app/src/win.rs:1804-1811`. Only first-page thumbnails are isolated, in
  `arke.exe --thumb-host` (`crates/app/src/thumb_host.rs:1-10`); preview rendering is not.
- Every page render re-opens the document; `pages` comes back with each render
  (`crates/app/src/win_pdf.rs:49-56`). There is no open document session.
- Cloud placeholders are skipped before the renderer is asked, because reading would
  download the file: `crates/core/src/filetype.rs:154-165`.

## Quick Look behaviour

- `PdfView` holds one page, the device-pixel box it was rendered for, an optional pending
  render, and the pane's page list: `crates/app/src/explorer_preview.rs:305-315`.
- The page is rendered for `look_pdf_box()`: the zoomed page area, scaled by the window
  scale factor, capped at 4096 device pixels on the long side
  (`PDF_ZOOM_SIDE`). `crates/app/src/explorer_preview.rs:6724-6729`, `:7020-7027`.
- Zoom is 0.75×–3× in ten steps (`DOC_ZOOMS`). A zoom change changes `pdf_target()`, and
  `sync_preview()` on the next render notices a different box and re-renders the page
  (`crates/app/src/explorer_preview.rs:1182-1196`, `:1208-1221`, `:3030-3062`). Past the
  4096 px cap the bitmap is scaled up.
- Page turns: ←/→, PageUp/PageDown and Home/End move by one page, clamped at the ends
  (`crates/app/src/explorer.rs:3773-3797`). A plain wheel turns pages; when zoomed in it
  scrolls the page first and turns at the edge
  (`crates/app/src/explorer_preview.rs:7125-7180`; test
  `crates/app/src/tests_quick_look.rs:128-197`).
- The floating page control shows the current page and lets the user turn pages
  (`crates/app/src/explorer_preview.rs:4653-4671`).
- Quick Look zoom keys are Ctrl+= / Ctrl+- / Ctrl+0 (`crates/app/src/explorer_preview.rs:7079-7113`).
  There is no rotate command.
- The pane paints a continuous vertical list of page sheets, one page each side, at most
  two renders in flight and ten pages retained per tab
  (`crates/app/src/explorer_pdf_pane.rs:1-9`, `:174-244`, `:250-410`).
- A global PDF page cache keeps up to 24 pages / 96 MiB across tabs; entries are keyed by
  file identity, page and target box, and boxes within 10% count as the same
  (`crates/app/src/explorer_preview.rs:642-729`).
- Failed renders become `PreviewData::Unreadable` with `preview.pdf_unreadable`
  (`crates/app/src/explorer_preview.rs:731-752`). A damaged file is not isolated from the
  app process.
- Remote shells do not render PDFs: `Shell::render_pdf` defaults to
  `Err(ShellError::Unsupported)` (`crates/app/src/shell.rs:1420-1426`; test
  `crates/app/src/tests.rs:9549-9553`). Local cloud placeholders show the cloud state
  instead.

## What the engine exposes

`Windows.Data.Pdf` has four public classes and is documented as a page-to-image converter;
it offers `PageCount`, `GetPage`, `IsPasswordProtected`, page size and
`RenderToStreamAsync`/`RenderWithOptionsToStreamAsync`. It exposes no text, text-position,
link, outline, attachment, annotation, form-field, layer or page-label API. Microsoft's
own overview describes the namespace as rendering a page "to an image file"
(<https://learn.microsoft.com/en-us/uwp/api/windows.data.pdf>).

Consequences:

- Password-protected files could be opened: `LoadFromFileAsync(IStorageFile, String)`
  exists and `IsPasswordProtected` exists
  (<https://learn.microsoft.com/en-us/uwp/api/windows.data.pdf.pdfdocument>), but Arke
  calls the overload without a password (`crates/app/src/win_pdf.rs:51`), so they fail as
  unreadable. There is no password prompt.
- Text selection, copy, find-in-document, links, outline, page labels, rotation, form
  filling and annotation interaction cannot be built on this API, even though the
  rendered bitmap may contain annotation/form appearances.
- The renderer is an OS component, not a bundled, pinned engine; fidelity and supported
  features follow Windows, not the app.

## Existing non-preview PDF work

- Global content search extracts text with `lopdf` (no glyph positions), first 300 pages,
  files up to 50 MiB, encrypted files skipped: `crates/core/src/pdf_text.rs:1-29`,
  `:46-82`. This is a different pipeline from the preview and is not reusable for a text
  layer or find highlights.
- PDF thumbnails are the first page, capped at 256 MiB source, rendered by Windows in the
  thumbnail host: `crates/core/src/filetype.rs:154-165`,
  `crates/app/src/win.rs:1813-1821`, `crates/app/src/thumb_host.rs:1-22`.
- PDF detection is by extension in `crates/core/src/filetype.rs` (`FileKind::Pdf`).

## Product constraints

- Windows-only; builds for x64 and ARM64. `Cargo.toml:17-20`, `crates/app/build.rs:181-207`.
- AGPL-3.0-only app, `deny.toml` allows permissive licenses including BSD-3-Clause and
  Apache-2.0 (`Cargo.toml:20`, `deny.toml:1-26`).
- Single EXE by design: the 85.8 MiB `arke.exe` embeds the VLC payload; the installer is
  50.4 MiB (`dist/`). New native engines follow the same embedded-payload pattern
  (`crates/app/src/vlc_runtime.rs:60-116`, `crates/app/build.rs:181-207`).
- Preview processes are expected to be isolated with timeouts and a job object; the
  media-host contract is `.trellis/spec/arke-app/backend/media-hosts.md`.
- Quick Look keyboard/mouse behaviour is covered by tests: Space, page turns, wheel,
  Ctrl+zoom, pan and page pill (`crates/app/src/tests_quick_look.rs`).

## Gap summary

| Capability | Today | Evidence |
| --- | --- | --- |
| Bitmap page rendering | Yes, OS engine, PNG round-trip | `win_pdf.rs:49-83` |
| Zoom re-render | Yes, 0.75×–3×, 4096 px cap | `explorer_preview.rs:6724-6729`, `:7020-7027` |
| Page turning / wheel / page pill | Yes | `explorer.rs:3773-3797`, `explorer_preview.rs:4653-4671` |
| Continuous vertical reading in Quick Look | No (single page; pane only) | `explorer_preview.rs:305-315` |
| Text layer / selection / copy | No | engine has no text API |
| Find in document with highlights | No (only global content search) | `core/pdf_text.rs` |
| Links (external and internal) | No | engine has no link API |
| Outline / bookmarks | No | engine has no outline API |
| Page labels (roman, prefixed) | No | engine has no page-label API |
| Rotate view | No | no command; only PDF `/Rotate` |
| Password prompt | No (engine supports it) | `win_pdf.rs:51` |
| Annotation / form interaction | No (appearances may render) | engine has no annotation/form API |
| Tagged-PDF accessibility text | No | engine has no struct-tree API |
| Damaged-file isolation | No for preview (yes for thumbnails) | `win.rs:1804-1811`, `thumb_host.rs:1-10` |
| Third-party engine / pinned version | No (OS component) | `win_pdf.rs:1-3` |
