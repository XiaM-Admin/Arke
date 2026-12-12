# Engine routes for PDF Quick Look

Task: `12-08-pdf-quicklook-pdfjs-alignment`

The user offered two shapes: benchmark against pdf.js, or use pdf.js directly. This
document compares the credible routes against Arke's actual platform constraints, then
recommends one. It is a proposal; the route is not approved until the user chooses.

## Route A — pdf.js viewer inside WebView2

What it buys: the complete pdf.js viewer — text layer, find bar, outline, attachments,
layers, thumbnails, presentation mode, forms, annotation editing — with Apache-2.0 code
and no PDF engine work. This is the shortest path to literal feature parity.

What it costs:

- **No clean surface in GPUI.** GPUI's Windows window is `WS_EX_NOREDIRECTIONBITMAP`
  (`third_party/gpui-pre-windows/src/window.rs:562-564`) and paints one DirectComposition
  tree: a root visual, a scene visual with the swap chain, and optional top-border visual
  (`third_party/gpui-pre-windows/src/directx_renderer.rs:1261-1299`). GPUI's
  `SurfaceSource` only exists for CoreVideo on Apple platforms
  (`third_party/gpui-pre/src/elements/surface.rs:11-40`), and the Windows
  `draw_surfaces` is a no-op (`directx_renderer.rs:989-995`). There is no "web view
  element" that composes into the scene.
- **Hosting is either an overlay or a second compositor.** Windowed hosting puts a child
  HWND above the GPUI swap chain: it covers Arke's own page pill, zoom chip and focus
  rings, and needs manual focus/clip handling. Visual hosting requires the host to
  receive spatial input and forward it to WebView2, and to insert the WebView2 visual
  into the composition tree; WebView2's visual would be another sibling over the scene
  visual, with the same occlusion problem
  (<https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/windowed-vs-visual-hosting>).
  A second borderless top-level window that follows the Quick Look card is possible but
  brings airspace, activation, z-order, DPI and multi-monitor failure modes.
- **Runtime distribution.** The Evergreen runtime is a shared system component (Windows
  11 ships it; Windows 10 usually has it through Edge), but an offline installer needs
  the fixed-version runtime, whose binaries are "over 250 MB"
  (<https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution>).
  Arke's current installer is 50.4 MiB.
- **Two UI systems.** pdf.js's chrome is HTML/CSS; matching Arke's theme, i18n, fonts,
  context menus, drag/drop and accessibility would be a second product surface. Focus
  hand-off between GPUI and the web view is a new class of bug.
- **Security surface.** A browser engine plus PDF JavaScript/AcroForm is much larger than
  a preview needs. It also makes "no network" and "no script execution" harder to prove.

Verdict: fastest feature parity, worst architectural fit; only viable if the product
accepts a web viewer as a separate surface.

## Route B — pdf.js headless as the PDF service, Arke draws the viewer

What it buys: pdf.js's parser, renderer, text positions, annotations and decoding without
a browser UI. A child process runs `pdfjs-dist` on Node + `@napi-rs/canvas`; Arke sends
open/render/text requests and draws its own GPUI text layer, find bar, outline and links.

Facts that make it real:

- pdf.js supports Node officially (`src/display/node_utils.js`, `src/display/node_stream.js`);
  the legacy build renders fine with `@napi-rs/canvas` (verified in `benchmarks.md`).
- `getTextContent()` returns per-item transforms and widths; `getAnnotations()` returns
  link/widget rectangles; `getOutline()`, `getPageLabels()`, `getAttachments()`,
  `getOptionalContentConfig()` and `getMetadata()` cover the document data.

What it costs:

- **Payload.** Node 22 `node.exe` is 83.0 MiB, `@napi-rs/canvas` 37.1 MiB, pruned
  pdf.js ~7.2 MiB: about 125 MiB added, versus 85.8 MiB for the entire current `arke.exe`.
  That is a 2.5× installer growth before any UI work.
- **First-page latency.** 477–511 ms for page 1 on the benchmark sample, versus 10–25 ms
  for PDFium. A warm host hides the 57 ms document open, not the font/WASM initialisation
  that page 1 pays. Quick Look's value is the first page.
- **The viewer still has to be built.** pdf.js's text selection, find highlights, links,
  forms and outline are DOM code (`web/text_layer_builder.js:47-240`,
  `web/pdf_find_controller.js:417`, `web/pdf_link_service.js:53`), not part of the
  headless API. Arke would build the same GPUI layers as Route C, with pdf.js text items
  as the geometry source instead of PDFium char boxes.
- **Forms/XFA/JS are not reusable.** Static appearances can be rendered into the page
  bitmap (`annotationMode`), but interactive widgets need the DOM annotation layer. XFA
  and AcroForm JS are viewer features, not a headless service.

Verdict: the only way to keep pdf.js as the literal engine while staying inside GPUI.
Technically possible, expensive in size and first-page latency, and does not remove the
UI work.

## Route C — PDFium native engine + Arke-built viewer layers

What it buys: a pinned, self-contained PDF engine with the reading data Quick Look needs,
at a payload smaller than the existing VLC runtime.

Evidence (PDFium 160.0.8193.0, package `bblanchon/pdfium-binaries` release
`chromium/8193`, 2026-11-30):

| Item | Evidence |
| --- | --- |
| Licence | PDFium BSD-3-Clause (`licenses/pdfium.txt`); package MIT plus third-party notices (`licenses/`) |
| Build flags | `pdf_enable_v8 = false`, `pdf_enable_xfa = false`, `pdf_is_standalone = true` (`args.gn`) |
| DLL size | 7.50 MiB x64, 6.75 MiB ARM64; 3.86 / 3.57 MiB compressed |
| Dependencies | imports only `KERNEL32`, `ADVAPI32`, `GDI32`, `USER32` (PE import table) |
| Rendering | `FPDF_LoadPage`, `FPDF_RenderPageBitmap`, rotation/size via page matrix (`fpdfview.h:705-902`) |
| Text positions | `FPDFText_CountChars`, `FPDFText_GetCharBox`, `FPDFText_GetText`, `FPDFText_CountRects` (`fpdf_text.h:44-421`) |
| Find | `FPDFText_FindStart/FindNext/GetSchResultIndex/GetSchCount` (`fpdf_text.h:489-545`) |
| Links | `FPDFLink_Enumerate`, `FPDFLink_GetAnnotRect`, `FPDFLink_GetQuadPoints`, `FPDFLink_GetURL`, `FPDFLink_GetDest` (`fpdf_doc.h:292-378`, `fpdf_text.h:588-607`) |
| Outline | `FPDFBookmark_GetFirstChild/GetNextSibling/GetTitle/GetDest` (`fpdf_doc.h:59-124`) |
| Page labels / metadata | `FPDF_GetPageLabel`, `FPDF_GetMetaText` (`fpdf_doc.h:440-458`) |
| Attachments | `fpdf_attachment.h` |
| Annotations | `FPDFPage_GetAnnotCount`, `FPDFPage_GetAnnot`, `FPDFAnnot_GetSubtype`, `FPDFAnnot_GetRect` (`fpdf_annot.h:142-412`) |
| Forms display/fill | `FPDFDOC_InitFormFillEnvironment`, `FPDF_FFLDraw`, `FORM_OnMouse/OnKey` (`fpdf_formfill.h:1057-1747`) |
| Tagged PDF | `fpdf_structtree.h` |
| Password | `FPDF_LoadMemDocument64(data, len, password)`, `FPDF_ERR_PASSWORD` |
| Signature display | `fpdf_signature.h` |

Gaps against pdf.js's viewer:

- No public optional-content (OCG) toggle API; the default layer state renders, but Arke
  cannot build `viewer.html`'s layers tree without private APIs.
- No XFA and no AcroForm JavaScript in this build (`args.gn`); such documents render
  their static fallback or fail, they do not execute scripts.
- No annotation editor/comment/signature UI; PDFium can enumerate and render annotations,
  not replace pdf.js's editor.
- No built-in viewer chrome; Arke builds text selection, find, outline, links, page labels.
  This is the same UI work Route B would need.

Why it fits Arke:

- 3.9 MiB compressed payload per architecture, embedded in the EXE like VLC
  (`crates/app/src/vlc_runtime.rs:60-116`); installer grows from 50.4 to ~54 MiB.
- Runs in a `--pdf-host` child process with a job object and timeouts, following the
  media-host contract; no browser engine, no Node, no network, no JS.
- Per-page rendering at 10–25 ms and text extraction at 1–2 ms (benchmarks), so page
  turns and find do not need a warm-up.
- A single open document session removes the current per-page `PdfDocument` reopen
  (`crates/app/src/win_pdf.rs:49-56`).
- The GPUI viewer layers are custom either way; PDFium's char boxes are the most direct
  geometry source for selection and highlights.

Verdict: best fit. It reaches pdf.js's *reading* feature set (and exceeds it on
first-page latency and payload), while deliberately leaving the editor/print/XFA chrome
out.

## Route D — keep Windows.Data.Pdf, add text through lopdf

What it buys: no new native payload; keep the current renderer and add search/selection
from `lopdf` text extraction.

Why it cannot reach the bar:

- `Windows.Data.Pdf` has no text-position, link, outline, attachment, annotation,
  page-label or form API; only page images (`windows.data.pdf` has four classes).
- `lopdf` extraction in `crates/core/src/pdf_text.rs` has no glyph positions, cap 300
  pages / 50 MiB, and skips encrypted files. Rebuilding positions from content streams
  is a PDF layout engine of its own and still leaves links/outline/forms.
- Password support exists in the OS API but the app never passes a password; that one
  gap is fixable, the rest are not.

Verdict: a patch, not a route. Useful only as a fallback for thumbnails.

## Comparison

| Criterion | A: pdf.js + WebView2 | B: pdf.js headless | C: PDFium | D: Windows + lopdf |
| --- | --- | --- | --- | --- |
| Text layer / selection | pdf.js UI (free) | build from text items | build from char boxes | no positions |
| Find highlights | free | build from text items | build from char boxes | no positions |
| Links / outline / labels | free | data from API, build UI | data from API, build UI | none |
| Forms / annotations | pdf.js UI | static render only | render + fill APIs, build UI | appearances only |
| XFA / AcroForm JS | yes (pdf.js) | yes in viewer, not headless | no (build flags) | no |
| Print | yes | not reusable | renderer available, UI needed | no |
| Payload | 0 or >250 MiB fixed runtime | ~125 MiB | 3.9 MiB compressed | 0 |
| First page (sample) | browser startup + pdf.js | 477–511 ms | 10–25 ms | OS renderer |
| GPUI integration | overlay/second compositor | child process + GPUI UI | child process + GPUI UI | in-process |
| UI consistency | two UI systems | one GPUI UI | one GPUI UI | one GPUI UI |
| Offline / pinned | needs fixed runtime for offline | fully bundled | fully bundled | OS |
| Security isolation | browser sandbox | child process (Node) | child process (PDFium, no JS) | in-process |
| Licence | Apache-2.0 + Microsoft runtime | Apache-2.0 + MIT/BSD | BSD-3 + third-party notices | OS |

## Recommendation

**Route C.** Use pdf.js 6.5.438 as the feature and interaction reference; use a pinned
PDFium build as the engine; build the reading layers in GPUI; run parsing/rendering in a
`--pdf-host` process. This delivers the Quick Look-relevant parts of pdf.js's feature
list without adding a browser or a Node runtime, and keeps Arke's single-EXE,
private-payload, out-of-process-media model.

If the user's intent is specifically "the engine must be pdf.js", Route B is the
fallback; Route A is only appropriate if a web viewer surface is acceptable. That
decision is the first open question in the PRD.
