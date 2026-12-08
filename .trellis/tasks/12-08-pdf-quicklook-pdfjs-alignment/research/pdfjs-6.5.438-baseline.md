# pdf.js reference baseline — 6.5.438

Task: `12-08-pdf-quicklook-pdfjs-alignment`

The user named <https://github.com/mozilla/pdf.js> as the bar for the PDF spacebar
preview, or as a project to use directly. This records what the reference actually is,
pinned to one version so the comparison does not drift.

## Identity and licence

| Item | Value |
| --- | --- |
| Release | `pdfjs-dist` 6.5.438, published 2026-11-01 |
| Source tag | `v6.5.438`, commit `0a4153349dc473ba950fc17941c5ca7eda43c1de` (2026-10-31) |
| Repository | <https://github.com/mozilla/pdf.js> |
| Licence | Apache-2.0 (`LICENSE`), allowed by `deny.toml` |
| Distribution | generic build (`build/pdf.mjs`, `build/pdf.worker.mjs`) plus `web/` viewer; `pdfjs-dist` unpacked 35.9 MiB in this probe |
| Positioning | A full PDF viewer and annotation editor written in JavaScript, the PDF engine of Firefox |

The reference is a viewer/editor, not a rendering library. Its UI and interaction model
are as much a part of the baseline as its parser and rasteriser. Treating "match pdf.js"
as "match every button in `web/viewer.html`" would pull annotation editing, comments,
signatures, printing and multi-file views into a file manager's Quick Look; this task
bounds the comparison to reading/preview capabilities and records the rest as non-goals.

## Architecture

- `src/core/` parses and decodes the document; `src/display/` exposes
  `getDocument`, `PDFDocumentProxy`, `PDFPageProxy`, text/annotation/XFA layers;
  `web/` is the viewer application. `src/pdf.js` and `src/pdf.worker.js` are the entry
  points.
- Work runs in a worker (`src/core/worker.js`, `src/display/api.js`); rendering can also
  run in a renderer worker (`src/display/renderer_worker.js:30`) and on WebGPU
  (`src/display/webgpu.js:66`, `web/app_options.js:822-827`).
- Node is a supported host, not a hack: `src/display/node_utils.js` supplies a Node
  canvas factory (`@napi-rs/canvas`), filter factory and binary-data factory, and
  `src/display/node_stream.js` reads local files. The docs say to use the legacy build in
  Node. This is what makes a "pdf.js as a headless renderer" route technically possible.

## Capability inventory (reading-relevant)

### Document API (`src/display/api.js`)

| Capability | Evidence |
| --- | --- |
| Page count, page lookup, page sizes | `PDFDocumentProxy.getPage`, `numPages` |
| Outline/bookmarks | `getOutline()` `:929` |
| Attachments | `getAttachments()` `:875` |
| Page labels ("iv", "A-3") | `getPageLabels()` `:832` |
| Metadata and document info | `getMetadata()` `:972-987` |
| Permissions | `getPermissions()` `:961` |
| Optional content groups (layers) | `getOptionalContentConfig()` `:950` |
| AcroForm fields / calculation order / JS actions | `getFieldObjects()` `:1110`, `getCalculationOrderIds()`, `getJSActions()`, `hasJSActions()` `:1141` |
| Tagged-PDF structure tree | `getMarkInfo()` `:989`, `getStructTree()` `:1813` |
| XFA data | `getXfa()` `:1501` |
| Signatures | `getSignatures()` `:1123`, `getSignatureData()` `:1133` |
| Save / extract pages | `saveDocument()` `:1011`, `extractPages()` `:1054` |
| Password callback | `getDocument({ password })`; wrong password rejects with `PasswordException` (`api.js:...`) |

### Page API

| Capability | Evidence |
| --- | --- |
| Viewport with scale and rotation | `PDFPageProxy.getViewport()` `:1444` |
| Render to canvas / display intent | `render()` `:1511` |
| Text content with per-item transforms, widths, fonts | `getTextContent()` `:1780` |
| Annotation geometry, links, widgets | `getAnnotations()` `:1467` |
| Tagged structure tree | `getStructTree()` `:1813` |
| XFA layer | `getXfa()` `:1501` |

### Viewer features (`web/`)

| Feature | Evidence |
| --- | --- |
| Page navigation, page-number input, page count | `web/viewer.html` toolbar ids `pageNumber`, `numPages` |
| Zoom presets (auto, actual, fit page, fit width, custom) | `scaleSelect` `viewer.html:401` |
| Rotate clockwise / counter-clockwise | `pageRotateCw` `:724`, `pageRotateCcw` `:727` |
| Find bar: match case, whole word, diacritics, highlight all, progressive count | `findbar` `:321`; `web/pdf_find_controller.js:417-880` |
| Text layer, selection and copy | `web/text_layer_builder.js:47-240`; `src/display/text_layer.js:52-428` |
| Caret browsing | `web/caret_browsing.js` |
| Links (external URL, internal destination, named action) | `web/pdf_link_service.js:53` |
| Outline / bookmarks tree | `web/pdf_outline_viewer.js:44` |
| Attachments tree | `web/pdf_attachment_viewer.js:47` |
| Optional-content layers tree | `web/pdf_layer_viewer.js:38` |
| Thumbnails sidebar | `thumbnailsView` `viewer.html:292` |
| Page labels in the page control | `web/pdf_viewer.js` page-label handling; `getPageLabels` API |
| Password dialog | `passwordDialog` `viewer.html:896`; `web/password_prompt.js:32` |
| Document properties dialog | `documentProperties` `viewer.html:860` |
| History (back/forward between destinations) | `web/pdf_history.js:57` |
| Presentation mode | `presentationMode` `viewer.html:705`; `web/pdf_presentation_mode.js:47` |
| Scroll modes: vertical, horizontal, wrapped | `scrollModeButtons` `viewer.html:760`; `web/secondary_toolbar.js` |
| Spread modes: none, odd, even | `spreadModeButtons` `viewer.html:809` |
| Print | `printButton` `viewer.html:655`; `web/pdf_print_service.js:80` |
| Download / save | `downloadButton` `viewer.html:659` |
| Form filling and AcroForm scripting | `web/pdf_scripting_manager.js:35`; annotation layer widgets |
| Annotation display and editing (free text, highlight, ink, stamp, signature) | `viewer.html:508-622`; `web/annotation_editor_layer_builder.js:50` |
| Comments | `commentManagerDialog` `viewer.html:1275` |
| Signature properties | `signatureProperties` `viewer.html:427` |
| XFA rendering layer | `src/display/xfa_layer.js:39` |
| Tagged-PDF accessibility layer | `web/struct_tree_layer_builder.js:189` |
| Text highlighting for find | `web/text_highlighter.js` |

### Parser / decoder capability

- Encryption: RC4 and AES, password callback (`src/core/crypto.js:886`).
- Cross-reference recovery and damaged-file repair (`src/core/xref.js:35`); linearized
  documents and range requests (`src/display/api.js` range transport; `src/display/node_stream.js`).
- Embedded fonts (Type1, TrueType, CFF, CID), standard font data, CMaps.
- Images: JPEG, JPEG 2000 (OpenJPEG WASM), JBIG2, CCITT; ICC colour via qcms WASM;
  transparency groups, soft masks, patterns, shadings, blend modes.
- Canvas 2D rendering; optional WebGPU; worker rendering; high-DPI via `devicePixelRatio`
  and `maxCanvasPixels` (default `2**25`, `web/app_options.js:596-601`).

### What pdf.js does not promise

The project's own limitation notes and third-party comparisons agree on the following;
they matter only if the product needs prepress-accurate output:

- Overprint simulation is not implemented (long-standing "won't fix").
- Spot colours and some advanced transparency/knockout cases are approximated.
- Printing is rasterised through the viewer, not a high-fidelity print pipeline.
- XFA support is a static rendering layer, not full dynamic XFA behaviour.
- 3D annotations and embedded video are out.
- OCR is out; scanned pages have no text unless the PDF carries an OCR layer.

## Size and headless cost (measured 2026-12-08, Windows x64)

| Component | Size |
| --- | --- |
| `pdfjs-dist` 6.5.438 unpacked | 35.9 MiB |
| `build/pdf.mjs` + `build/pdf.worker.mjs` (legacy) | ~4.1 MiB |
| `cmaps/` + `standard_fonts/` + `wasm/` | ~3.1 MiB |
| `@napi-rs/canvas` (win32-x64-msvc, Skia + ICU) | 37.1 MiB |
| `node.exe` 22.23.2 | 83.0 MiB |
| Practical headless bundle (Node + canvas + pruned pdf.js) | ~125 MiB |

Measured with a 14-page text PDF (`web/compressed.tracemonkey-pldi-09.pdf`):

| Operation | pdf.js headless (Node) |
| --- | --- |
| `getDocument` | 57 ms |
| First page render, 1224×1584 | 511 ms |
| Page 2–3 render, 1224×1584 | 23–79 ms |
| First page render, 2448×3168 | 477 ms |
| Page 2–3 render, 2448×3168 | 26–66 ms |
| Text extraction, page 1 | ~12 ms, 182 items |

Caveats: one simple text document, cold process, Python/Node binding overhead included;
not a representative corpus. The first-page number is dominated by pdf.js/font/WASM
initialisation and is the number that matters for Quick Look latency.

## Why this is a reference, not automatically the engine

- Running the full viewer needs a browser surface (WebView2) or a browser engine; running
  the core headlessly needs Node + a native canvas. Neither is free in a Rust/GPUI
  single-EXE Windows app (see `engine-routes.md`).
- pdf.js's viewer layers are DOM code: text selection, links, find highlights and forms
  are built on `document`, `Selection`, `canvas` and CSS. A GPUI preview cannot reuse
  those layers directly; it can only reuse the document/page API and the text/annotation
  geometry.
- The reading features that Quick Look actually needs (text positions, find rectangles,
  links, outline, page labels, password) are exposed as data by pdf.js and by native
  engines alike. The engine choice is therefore a delivery/integration decision, not a
  feature-list decision.
