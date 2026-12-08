# Design — PDF Quick Look on a native engine

Task: `12-08-pdf-quicklook-pdfjs-alignment`

Status: proposed architecture for Route C (PDFium). If the user picks Route B (pdf.js
headless), the host process and payload change; the GPUI layers and state model below
stay largely the same because they consume page/text/link data, not engine handles.

## At a glance

```
Explorer (UI thread)
  ├─ PdfView / PdfLookState            page, zoom, rotation, selection, find, outline
  ├─ render requests  ───────────────► background task
  │                                      └─ PdfSession (Arc)
  │                                           └─ pdf_host child (arke.exe --pdf-host)
  │                                                └─ pinned pdfium.dll
  ├─ text/link/outline requests ─────► same session, serialized
  └─ find scan ──────────────────────► background scan over PdfTextPage cache

pdf_host: JSON-line commands on stdin, JSON-line responses + raw BGRA frames on stdout.
```

The UI never calls PDFium. `PdfSession` owns the child process and is cloneable as an
`Arc`; dropping the last reference kills the host. Parsing, rendering and text extraction
are isolated from Arke's process, like video playback and thumbnails
(`.trellis/spec/arke-app/backend/media-hosts.md`).

## Modules

| Module | Responsibility |
| --- | --- |
| `crates/app/src/pdfium.rs` | Private DLL load, FFI declarations for the functions used, safe RAII wrappers (`Document`, `Page`, `TextPage`, `Bookmark`, `Link`) |
| `crates/app/src/pdf_runtime.rs` | Locate/verify/unpack the pinned payload (manifest, SHA-256, private directory), mirroring `vlc_runtime.rs` |
| `crates/app/src/pdf_host.rs` | `--pdf-host` entry, command loop, document lifetime, frame writer |
| `crates/app/src/pdf_session.rs` | `PdfSession`: child process, protocol, timeouts, reader thread, request ids |
| `crates/app/src/pdf_text.rs` (app) | Text run building, page/view transforms, selection ranges, find normalization (not the existing `arke-core::pdf_text`) |
| `crates/app/src/explorer_pdf_find.rs` | Find bar state, async scan, highlight results, next/prev |
| `crates/app/src/explorer_pdf_outline.rs` | Outline popover, page-label formatting |
| `crates/app/src/explorer_pdf.rs` (split from `explorer_preview.rs`) | Quick Look PDF drawing, selection overlay, links, rotation, password dialog |
| `crates/app/src/shell.rs` | New `open_pdf` session API + data types; `FakeShell` doubles |
| `crates/app/assets/pdfium/<arch>/payload.zip` | Pinned `pdfium.dll` + `licenses/` + manifest |
| `crates/app/build.rs` | Embed the arch payload (`ARKE_PDFIUM_ARCH`), like `vlc_payload` |

Do not put PDFium FFI in `shell.rs`; `Shell` stays the platform abstraction and tests use
a fake session.

## Session API (sketch)

```rust
pub(crate) struct PdfOpenOptions { pub password: Option<String> }

pub(crate) enum PdfOpenError {
    PasswordRequired,
    WrongPassword,
    Unreadable(String),
    Unavailable(String), // host couldn't start / payload missing
}

pub(crate) trait PdfDocumentHandle: Send + Sync {
    fn info(&self) -> &PdfDocInfo;
    fn page_size(&self, page: u32, rotation: u8) -> Result<PdfSize, ShellError>;
    fn render(&self, page: u32, max: (u32, u32), rotation: u8) -> Result<PdfRender, ShellError>;
    fn text(&self, page: u32) -> Result<Arc<PdfTextPage>, ShellError>;
    fn links(&self, page: u32) -> Result<Arc<[PdfLink]>, ShellError>;
    fn outline(&self) -> Result<Arc<[PdfOutlineItem]>, ShellError>;
    fn label(&self, page: u32) -> Result<Option<String>, ShellError>;
    fn metadata(&self) -> Result<PdfMetadata, ShellError>;
}

fn open_pdf(
    &self,
    path: &Path,
    options: PdfOpenOptions,
) -> Result<Box<dyn PdfDocumentHandle>, PdfOpenError>;
```

- `info` is cached in the handle: page count, page sizes (FPDF_GetPageSizeByIndexF),
  encrypted flag, permissions, PDF version.
- `render` returns the existing `PdfRender { pages, image }` (image is RGBA), so the
  cache and `PreviewData::Pdf` stay mostly intact. `rotation` is 0/90/180/270.
- Methods are synchronous and called from background threads; the host serializes them.
  Calls are cheap enough (text 1–2 ms) that a mutex around the request/reply pipe is fine.
- `PageSize` is in PDF points, already unrotated; `page_size(page, rotation)` applies the
  user rotation. Text/link coordinates stay in unrotated page space; the UI transform
  applies rotation.

`FakeShell` gets a `open_pdf` that returns a `FakePdfSession` with deterministic pages,
text, links and outline, so existing tests can exercise every new path without a DLL.

## Host protocol

One persistent host per open document. stdin: one JSON request per line. stdout: one
JSON response per line, and for render responses the line is followed by exactly
`frame.len` bytes of raw BGRA.

```
{"v":1,"id":1,"op":"open","path":"C:\\docs\\a.pdf","password":null}
{"v":1,"id":2,"op":"pageSize","page":0,"rotation":0}
{"v":1,"id":3,"op":"render","page":0,"width":1224,"height":1584,"rotation":0}
{"v":1,"id":4,"op":"text","page":0}
{"v":1,"id":5,"op":"links","page":0}
{"v":1,"id":6,"op":"outline"}
{"v":1,"id":7,"op":"label","page":4}
{"v":1,"id":8,"op":"meta"}
{"v":1,"id":9,"op":"close"}
```

Successful render response:

```
{"v":1,"id":3,"ok":true,"frame":{"len":7750000,"width":1224,"height":1584,"stride":4896}}
<raw BGRA bytes>
```

Why raw BGRA rather than PNG:

- The current engine already pays a PNG encode/decode round-trip
  (`win_pdf.rs:63-75`). A 1224×1584 RGBA frame is 7.7 MiB; a pipe copy is milliseconds,
  while PNG encode/decode adds tens of milliseconds and a CPU spike inside the host.
- 4096 px pages are 64 MiB; still a manageable one-shot write, and the 4096 cap is
  already the product limit. The reader allocates the exact frame size, converts
  BGRA→RGBA, and drops the buffer into the existing `Thumbnail` pipeline.
- If profiling shows pipe cost on 4K pages, switch to a shared-memory slot with a header
  (the video host's `MappedFrames` pattern); the protocol keeps `frame.kind` so this is
  not a breaking change.

Framing rules:

- Responses are matched by `id`; late responses to cancelled requests are drained by the
  reader thread and ignored by the caller.
- The reader thread owns stdout: it parses the JSON line, then reads `frame.len` bytes
  if present, then sends `(id, response, frame)` through a `flume` channel. This mirrors
  `thumb_host.rs:327-360`.
- A request that exceeds its deadline kills the host (`Child::kill` + `wait`), sends
  `Unreadable`/`Timeout` to the caller, and drops the session; the next request starts a
  fresh host. Deadlines: open 8 s, render 5 s, text 3 s, outline/meta 3 s.
- The host exits after 60 s idle, like the thumbnail host; the session notices a
  disconnected channel and restarts once for the next request.
- Protocol has a `v` field; a mismatched host is refused, as `video_host::PROTOCOL` does.
- Paths travel as UTF-8 JSON strings; the host opens them with `std::fs`, not the shell.
  Cloud placeholders are already filtered before a preview starts
  (`crates/core/src/filetype.rs:154-165`).

## Lifecycle, password, errors

1. `start_preview` sees `FileKind::Pdf`; opens a session on a background task.
2. `open` returns:
   - `ok`: `PdfDocInfo`; first page render is requested immediately.
   - `password_required`: UI stores `PdfPasswordPrompt { path, retry: false }`, shows
     the modal over Quick Look; the preview body is a loading/blank page, not an
     `Unreadable` error.
   - `wrong_password`: same prompt with an inline error; the host from the failed open
     is dropped.
   - `unreadable`: the existing `preview.pdf_unreadable` body.
3. On submit, open again with the password; on cancel, close Quick Look. The password is
   kept only in the prompt entity until open succeeds, then zeroed/dropped.
4. On Quick Look close, item change, app shutdown: drop `PdfView`/session → host killed by
   `Drop` and the job object. A pending render's result is ignored by generation.
5. Pane page renders use the same session; if the pane and Quick Look show the same file,
   the session is shared via the `PdfView`/preview identity. If they show different files,
   each has its own host (bounded by the two preview slots).
6. Thumbnails remain on `win_pdf`/`thumb_host` in this task; changing them is a separate
   consistency follow-up. The preview and thumbnail may differ slightly; note it in the
   release notes if visible.

## Rendering and coordinates

- `PdfSession::render(page, max, rotation)` computes the page size from PDFium, applies
  rotation, fits into `max`, then calls `FPDF_RenderPageBitmap` with a transform matrix
  that includes rotation and scale. It renders annotations (`FPDF_ANNOT`) and, if a form
  environment is loaded, form fields (`FPDF_FFLDraw`).
- The returned image is the same `Thumbnail` type the cache expects; the existing
  `PdfCache` (`explorer_preview.rs:642-729`) and `close_enough` tolerance keep working.
- `pdf_target()`/`look_pdf_box()` keep their current contract (device pixels, 4096 cap).
  Rotation does not change the target box: the host fits the rotated page into it.
- UI transform for overlays: `page_to_view = fit(page_size_rotated, render_size)`,
  scaled by the drawn image bounds. A single function serves text, links and hit testing:
  `fn page_point(&self, p: Point<Pixels>) -> Option<Point<f32>>` and its inverse.
- Rotation buttons: footer control and a key command; each press advances 90°, requests a
  new render for the same box, and resets selection/find scroll. Text/link data is
  page-space, so no refetch is needed.
- Zoom: existing `DOC_ZOOMS`/`sync_same_item` path requests a new target; the host renders
  it. The 4096 cap stays; beyond it the image is scaled like today.
- Page background: keep the existing white page sheet and shadow; PDFium renders white
  itself, so do not double-paint unless transparent pages need it.

## Text layer and selection

Data:

```rust
struct PdfChar { ch: char, rect: [f32; 4], line: u16 }
struct PdfTextPage {
    page: u32,
    size: [f32; 2],          // unrotated PDF points
    chars: Vec<PdfChar>,     // reading order from FPDFText_GetText
    lines: Vec<Range<u32>>,  // line runs for triple-click/copy breaks
}
```

- Host builds `PdfTextPage` with `FPDFText_CountChars`, `FPDFText_GetUnicode`,
  `FPDFText_GetCharBox`, `FPDFText_GetCharOrigin`/`GetFontSize`; it groups chars into
  lines by baseline and vertical gap. It returns one JSON response (no binary).
- UI caches pages in a small LRU (e.g. 16 pages / 4 MiB) separate from the image cache;
  page turn prefetches the next/previous text page, not the whole document.
- Hit testing: convert pointer to page space, find the char whose rect contains it (or
  nearest within a few px); a click outside clears selection. Selection stores
  `anchor: CharId`, `focus: CharId`; the range is ordered by char index, which follows
  reading order. Highlight each char rect (merge adjacent same-line rects for fewer quads).
- Double-click: expand to the word around the char using Unicode word boundaries
  (`unicode-segmentation` is already a dependency). Triple-click: expand to the line.
  Shift-click: extend from the existing anchor.
- Ctrl+C: copy chars in the range; insert `\n` at line boundaries, a space when the gap
  between chars is wide enough, drop soft hyphens/control chars; use the same normalization
  as pdf.js's `textLayerBuilder` (remove null chars, normalize Unicode).
- Ctrl+A selects the whole page text.
- Text is not drawn; only the translucent selection/highlight quads are painted. This
  avoids a second font-rendering pass and the "invisible text over bitmap" fuzziness.
- If a page has zero chars (scan), selection and find return no text; the UI shows a
  subtle "no text layer" state only in the find bar (no error toast).

## Find

- `PdfFindState { query: String, options: FindOptions, matches: Vec<FindMatch>, current: usize, scanning: bool, generation: u64 }`.
- Search runs on a background task with a generation token. It requests text pages from
  the session (cache hit or host extraction), flattens them into a normalized search
  string plus a char-index map, and uses `regex` with `escape(query)`:
  - case-insensitive by default (`(?i)`); match-case option drops `i`;
  - whole-word option checks Unicode word boundaries around the match (`isEntireWord`);
  - diacritics option (P2) uses NFKD normalization with an index map, like pdf.js.
- Matches are per page: `{ page, start, end, rects }` where `rects` are merged quads of
  the covered chars. The UI highlights all matches on the visible page and the current
  one in a stronger colour.
- Incremental UX: search the current page first, show the first hit immediately, then
  continue pages forward/backward; count updates progressively (`3/…` until complete,
  then `3/12`). Query change or page change cancels the old generation.
- Next/prev: if the match is on another page, turn the page and request text/render;
  then scroll the match into view if the page is zoomed. Wrapping is at the document
  level, not just the page.
- Space/focus: the find bar owns a GPUI text input; the global `space` handler must check
  `find_open && find_input.focused` and propagate, so typing a space never closes Quick
  Look. Esc closes the find bar first, then a second Esc closes Quick Look (or the
  existing precedence is preserved; decide in implementation and test it).

## Links, outline, page labels

- Links: host enumerates `FPDFLink_Enumerate` per page, returns rect/quads plus one of
  `Url(String)`, `Dest { page, x, y, zoom }`, or `None` (unsupported action). UI shows a
  pointer cursor/tooltip; external URLs go through a new `Shell::open_url` (ShellExecuteEx
  with the URL, existing pattern `win.rs:807-852`) and are restricted to http/https/mailto;
  internal destinations jump to the page and fit. A small Back stack (`Vec<PageJump>`)
  is P2; if omitted, document it.
- Outline: host walks `FPDFBookmark_GetFirstChild`/`GetNextSibling`, decodes UTF-16LE
  titles, resolves `FPDFBookmark_GetDest`/`FPDFAction_GetURIPath`, and returns a nested
  tree (bounded depth/nodes). UI renders a popover with indentation, current-page marker
  and keyboard navigation; only show the button if non-empty.
- Page labels: `FPDF_GetPageLabel` for the current page; cache labels lazily or fetch the
  range around the current page. Page control shows the label when present (`iv`,
  `A-3`), otherwise `n`. The "page x of y" accessibility label uses the same formatter.
- Attachments (P2): `FPDFDoc_GetAttachmentCount`/`GetAttachmentName`/`GetAttachmentFileSize`/
  `LoadAttachmentData`; list in the info popover and save through the existing file dialog
  path. Not in M1–M4.

## UI state and focus

Add to `Explorer` (Quick Look only):

```rust
struct PdfLookState {
    session: Option<Arc<dyn PdfDocumentHandle>>,
    text: Option<Arc<PdfTextPage>>,          // current page
    links: Option<Arc<[PdfLink]>>,
    selection: Option<Selection>,
    find: Option<PdfFindState>,
    find_focus: bool,
    outline: Option<Arc<[PdfOutlineItem]>>,
    outline_open: bool,
    rotation: u8,
    password: Option<PdfPasswordPrompt>,
    metadata: Option<Arc<PdfMetadata>>,
}
```

`PdfView` keeps `page`, `render`, `target`, `pending`, `pane`, and an `Arc<session>`.
The existing preview cache key (`PdfKey`) stays path+modified+size+page+target; add
rotation to the key or invalidate on rotation. The pane uses the session but does not use
text/selection/find.

Focus rules:

- Opening find focuses the input; Esc/Enter keep focus in the bar until closed.
- Closing find returns focus to the page container, not the file list, so Space closes
  Quick Look as before.
- The outline popover is a transient overlay; Esc closes it, click-outside closes it,
  and arrow keys move the selection when it has focus.
- The password dialog is modal within Quick Look; Space/Esc do not leak to the page.

## Caching, threading, performance

- Page images: existing 24-page / 96 MiB cache; keep `close_enough` 10% tolerance.
- Text pages: 16-page / 4 MiB LRU; search may evict but never grows unbounded.
- Metadata/outline/links: per-document, tiny; drop with the session.
- Render requests: one in flight per preview (existing `pending`); page turns and zoom
  cancel/ignore stale results. Text/links requests: one per page, deduplicated.
- The host is single-threaded per document; a text request (1–2 ms) may briefly delay a
  render. If profiling shows contention, add a second host per document for text-only
  work, or a worker thread with separate `FPDF_DOCUMENT` handles over the same buffer.
- Font/CMap/WASM initialisation is PDFium-internal and cheap; no Node warm-up equivalent.
- No UI thread work: `PdfSession` methods are called from background tasks; results land
  via channels and are applied in `cx.notify` handlers.

## Distribution and security

- Payload: `crates/app/assets/pdfium/x64/payload.zip` and `arm64/…` containing
  `pdfium.dll`, `licenses/`, `manifest.json` (version 160.0.8193.0, source, SHA-256 per
  file, build args). `build.rs` embeds the matching arch (`ARKE_PDFIUM_ARCH`) like
  `vlc_payload` (`build.rs:181-207`).
- Prepare at first use: extract to `%LOCALAPPDATA%\Arke\pdfium\<version>-<arch>` with a
  lock, verify SHA-256, write a marker, and load with
  `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`.
  Never load from the current directory or PATH.
- Host process: `arke.exe --pdf-host`, `CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS`,
  job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` (reuse the helper at
  `thumb_host.rs:377-402`), stdin/stdout pipes, stderr null. No network APIs are called
  by PDFium; the build has V8/XFA off.
- Optional hardening (P2): restricted token / low integrity for the host, mitigation
  policies (DEP/ASLR already default), and a `--pdf-host` self-test in diagnostics.
- Licence notices: PDFium BSD-3 (`licenses/pdfium.txt`), package MIT, third-party
  licences (freetype, harfbuzz, ICU, lcms, libjpeg-turbo, OpenJPEG, libpng, zlib, …)
  copied into `THIRD_PARTY_NOTICES.md`/`THIRD_PARTY_LICENSES.md` and the about data.
- Installer/portable/updater: payload is inside the EXE, so no new installer file list;
  verify the release build includes the arch payload and the updater doesn't strip it.
  If a future route bundles Node/WebView2, this section is replaced.

## Testing seams

- `FakeShell::open_pdf` returns a `FakePdfSession` built from a `FakePdfDoc` registry:
  pages, text chars, links, outline, labels, password state, failure modes (`hang`,
  `crash`, `password`, `wrong-password`, `unreadable`). No DLL needed in unit tests.
- Protocol tests: frame header + binary bytes, timeout kills, late response ignored,
  host crash retry, password retry, idle exit.
- Geometry tests: page→view transform at 100/200% DPI, rotation 0/90/180/270, fit/zoom,
  selection range mapping, word/line expansion, CJK/combining chars, line breaks in copy.
- Find tests: case, whole word, CJK, cross-page order, wrap, progressive count, cancel.
- UI tests: existing `tests_quick_look.rs` plus new `ctrl+f`, `ctrl+c`, rotate, outline,
  page label, password modal, Space-in-find.
- Native integration (ignored/manual on CI): load the pinned DLL, render the fixture
  corpus, compare dimensions/text counts against expected values; no pixel-perfect
  pdf.js comparison.
- Performance harness: measure open/first-page/page-turn/zoom/text/find on fixtures;
  record results in the task, not as brittle CI gates until stable.

## Implementation order (after route approval)

1. **M0**: `pdf_runtime` + `pdfium` FFI + a standalone `--pdf-host` probe; load/render/
   text/link/outline on fixtures; verify x64/ARM64 and payload size.
2. **M1**: `pdf_session` protocol + `Shell::open_pdf` + `PdfView` session wiring; replace
   `load_pdf` for PDF; password/unreadable/timeout; existing tests green.
3. **M2**: `PdfTextPage` + transforms + selection/copy + UI overlay.
4. **M3**: find state/scan/highlights + focus/Space handling.
5. **M4**: links + outline + page labels + rotation + metadata (P2).
6. **M5**: payload build/installer/notices, performance, manual matrix, a11y strings.

Keep `win_pdf` as the thumbnail renderer until a separate consistency task moves it;
removing it would expand this task's blast radius without helping Quick Look.
