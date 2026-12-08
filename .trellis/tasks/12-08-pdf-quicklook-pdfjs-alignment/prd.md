# PRD — Align spacebar PDF preview with pdf.js

- Task: `12-08-pdf-quicklook-pdfjs-alignment`
- Package: `arke-app`
- Priority: P2
- Status: planning; route proposed, not approved
- Date: 2026-12-08

## Goal

Make Arke's spacebar PDF preview read like the pdf.js viewer where it matters: crisp
page rendering, selectable text that can be copied, find with highlights, clickable
links, bookmarks, page labels, rotation, password entry and document properties — while
keeping Arke's existing Quick Look keyboard/mouse contract and single-EXE, offline,
out-of-process media model.

"Use pdf.js directly" is one candidate route; the requirement is the capability bar, not
a particular binary. See `research/engine-routes.md` for the route comparison and
`research/pdfjs-6.5.438-baseline.md` for the pinned reference.

## Background

User request:

> 需求：针对pdf空格预览的功能 需要对标 https://github.com/mozilla/pdf.js 这个项目中的现有功能，或者直接使用这个项目

Today the PDF Quick Look is a bitmap page pager backed by `Windows.Data.Pdf`. It renders
one page at a time to PNG, decodes to RGBA and draws it in GPUI; it can turn pages and
zoom, but has no text, find, links, outline, page labels, rotation, password prompt or
document metadata. Evidence: `research/arke-pdf-baseline.md`.

pdf.js 6.5.438 is a full viewer/editor, not a renderer (Apache-2.0, Node-capable core,
DOM-based viewer layers). Its feature surface splits into:

- **Reading features** that a file manager's Quick Look can use: page rendering, text
  layer and selection, find/highlight, links, outline, page labels, thumbnails,
  attachments, layers, forms/annotation display, password, document properties,
  accessibility text, zoom/rotation, scroll/spread modes, presentation, print.
- **Editing/production features** that are out of scope here: annotation editor, comment
  manager, signature creation, form filling/saving, XFA editing, AcroForm JS, OCR,
  multi-file views, AI alt text, PDF creation.

This task targets the reading subset, not a browser-in-an-app.

## Reference baseline (pdf.js 6.5.438)

Pinned: tag `v6.5.438`, commit `0a4153349dc473ba950fc17941c5ca7eda43c1de`, released
2026-11-01, Apache-2.0. The viewer exposes page navigation, zoom presets, rotate, find
(match case / whole word / diacritics / highlight all / progressive count), text selection
and copy, caret browsing, links, outline, attachments, optional-content layers,
thumbnails, page labels, password dialog, document properties, history, presentation
mode, scroll/spread modes, print, forms, annotation editing/comments/signatures, XFA
layer and tagged-PDF accessibility. Evidence and line references:
`research/pdfjs-6.5.438-baseline.md`.

Sizes and measured headless latency: `research/benchmarks.md`.

## Current Arke baseline (summary)

| Area | Today |
| --- | --- |
| Engine | `Windows.Data.Pdf`, OS component, no pinned version (`win_pdf.rs:1-3`) |
| Open model | Reopens the file for every page render; no session (`win_pdf.rs:49-56`) |
| Quick Look model | One page, 0.75×–3× zoom, re-render on target change, 4096 px cap (`explorer_preview.rs:6724-6729`, `:7020-7027`) |
| Page turn | ←/→, PageUp/PageDown, Home/End, wheel, floating page control (`explorer.rs:3773-3797`, `explorer_preview.rs:4653-4671`) |
| Continuous reading | Only the preview pane, not Quick Look (`explorer_pdf_pane.rs:174-244`) |
| Text / selection / copy | None; engine has no text API |
| Find in document | None; global content search uses `lopdf` without positions (`core/pdf_text.rs`) |
| Links / outline / labels | None |
| Password | Engine supports it, app never passes one (`win_pdf.rs:51`) |
| Rotation | None exposed |
| Annotations / forms | Appearances may render; no API to enumerate or interact |
| Damaged files | Preview render is in-process; only thumbnails are isolated (`win.rs:1804-1811`, `thumb_host.rs:1-10`) |
| Payload | No PDF payload; `arke.exe` 85.8 MiB, installer 50.4 MiB |

Full evidence: `research/arke-pdf-baseline.md`.

## Gap matrix and scope ruling

Priorities: P1 = this task; P2 = follow-up inside the same viewer; P3 = explicitly out.

| Capability | pdf.js | Arke today | Target | Priority |
| --- | --- | --- | --- | --- |
| Page render, embedded images, fonts, transparency | yes | yes (OS) | parity via pinned engine | P1 |
| Zoom that re-renders; rotation | yes | zoom yes; rotate no | keep zoom, add rotate | P1 |
| Text layer, selection, copy, word/line selection | yes | no | implement in GPUI | P1 |
| Find with current/all highlights, count, next/prev, case/word options | yes | no | implement, async across pages | P1 |
| Links: external URL, internal destination | yes | no | hit-test and open/jump | P1 |
| Outline/bookmarks | yes | no | compact popover, nested | P1 |
| Page labels | yes | no | use labels in page control | P1 |
| Password prompt / retry | yes | no | modal prompt, retry, cancel | P1 |
| Document properties | yes | no | info popover (core metadata, permissions) | P2 |
| Annotations / form appearances | yes | may render, no data | render appearances; no editing/filling | P1 display only |
| Attachments | yes | no | list/open attachments | P2 |
| Optional-content layers | yes | no | no public PDFium API | P3 |
| Tagged-PDF accessibility / screen reader text | yes | no | expose page text to a11y | P2 |
| Continuous vertical scroll in Quick Look | yes | page-turn only | optional mode, default off | P2 (open question) |
| Spread modes, presentation mode, print | yes | no | not needed in Quick Look | P3 |
| Annotation editing, comments, signatures | yes | no | editor features | P3 |
| Form filling/saving, AcroForm JS, XFA | yes | no | no; pinned build disables V8/XFA | P3 |
| Multi-file views, OCR, AI alt text | yes | no | not applicable | P3 |
| Thumbnails sidebar | yes | pane covers it | no sidebar in Quick Look | P3 |
| Damaged-file isolation | browser sandbox | no | child process + timeouts | P1 |

Scope ruling: "match pdf.js" means match the reading experience a file manager's preview
needs, not clone `viewer.html`. The P3 list is recorded so the omission is deliberate.

## Route decision (proposed)

**Route C: PDFium 160.0.8193.0 as a bundled engine, GPUI-built reading layers, a
`--pdf-host` child process.**

Why not the literal pdf.js routes:

- **WebView2 viewer (A)**: pdf.js UI comes for free, but GPUI has no Windows surface
  element (`surface.rs:11-40`, `directx_renderer.rs:989-995`), its window is
  `WS_EX_NOREDIRECTIONBITMAP` with one scene visual (`window.rs:562-564`,
  `directx_renderer.rs:1261-1299`), and WebView2 hosting is either an overlay above that
  visual or a visual-hosting input-forwarding project. The fixed runtime is >250 MiB.
- **Headless pdf.js (B)**: works (Node support, measured), but ~125 MiB payload,
  477–511 ms first page vs 10–25 ms, and the DOM viewer layers still have to be rebuilt
  in GPUI.
- **PDFium (C)**: 3.9 MiB compressed per arch, 7.50/6.75 MiB DLL, self-contained imports,
  BSD-3, no V8/XFA/JS (`args.gn`), 1 ms open, 10–25 ms first page, text/find/link/outline/
  label/annotation/form APIs in the public headers.
- **Windows + lopdf (D)**: no positioned text/links/outline/forms; cannot reach the bar.

Details, line references and payload evidence: `research/engine-routes.md`.

Decision still required from the user:

1. Approve Route C, or choose B (literal pdf.js engine) / A (web viewer).
2. Confirm the P3 exclusions, especially XFA and form filling. If XFA is required,
   PDFium with V8/XFA is a different build and a different risk review; pdf.js is the
   only route that renders XFA today.

## Requirements

### R1 — Document session and lifecycle (P1)

- Open the document once per preview; keep it open across page turns, zoom and find.
- Expose page count, page sizes, page labels, metadata, permissions and encryption state.
- Password-protected files: if the user password is empty, open; otherwise report
  `PasswordRequired`, prompt, retry; wrong password reports a retryable error; cancel
  closes the preview cleanly.
- Damaged/unsupported files: report `Unreadable` with the existing
  `preview.pdf_unreadable` surface; never panic or hang the app.
- Parsing/rendering runs outside the UI process (`arke.exe --pdf-host`), with request
  timeouts, kill-and-restart, a job object that ends the host with Arke, and no retry
  storms. Follow `.trellis/spec/arke-app/backend/media-hosts.md`.
- Close/replace/quick-look-off kills the host; no leaked processes or temporary files.
- Cancellation: a page turn, zoom, item change or find query cancels stale work; stale
  results are never shown.

### R2 — Page rendering (P1)

- Render at the device-pixel box Quick Look asks for, fitted to the page, capped at
  `PDF_ZOOM_SIDE` (4096 px long side) like today; re-render when the target box changes
  beyond the cache's 10% tolerance.
- Render annotations and form-field appearances into the page bitmap (read-only); do not
  draw selection handles or editor chrome.
- Honour PDF page rotation; add user rotation in 90° steps with page size swapping and
  link/text coordinate transforms.
- Preserve the existing page background/card treatment; do not import pdf.js's grey
  canvas chrome.
- Decoders: JPEG, JPEG 2000, JBIG2, CCITT, ICC colour and embedded fonts must work for
  the fixture corpus; failures degrade to `Unreadable`, not blank pages without a reason.
- Pane rendering keeps its continuous list and lazy policy; it may share the new engine
  or keep the OS renderer, but rendered output for the same page must be consistent.

### R3 — Text layer, selection and copy (P1)

- Extract per-character boxes (PDFium `FPDFText_CountChars` / `GetCharBox`), grouped into
  lines/runs; keep page-space coordinates and transform them with zoom/rotation.
- Drag selection with anchor/focus, double-click word, triple-click line, Shift-click
  extend, Ctrl+A page; draw theme-aware highlight rectangles behind/over the page.
- Ctrl+C copies the selected text with line breaks and normalized whitespace; the
  clipboard uses GPUI's clipboard API. Selection is lost on page turn/rotation.
- Handle CJK, combining marks and RTL as the engine orders them; vertical writing is
  best-effort. A page with no text layer (scan) simply has no selection.
- Text layer must not steal wheel/drag/pan gestures outside a selection drag; clicking a
  page clears selection and keeps the current page-turn/pan behavior.
- No real glyph overlay: selection geometry is data, not a second text rendering pass.
  (Tagged-PDF screen-reader text is R7/P2.)

### R4 — Find in document (P1)

- Ctrl+F opens a compact find bar in Quick Look; typing searches incrementally with a
  short debounce; Esc closes and restores page focus.
- Search across pages asynchronously; first result should appear without waiting for the
  whole document; count shows `current/total`, with a "searching…" state until complete.
- Highlight all matches on the visible page, distinguish the current match, scroll the
  current match into view (turn page if needed, then scroll if zoomed).
- Enter/Shift+Enter next/previous, wrapping at the ends; match case and whole word are
  P1 options; diacritics-insensitive matching is P2.
- Space typed in the find field inserts a space and must not close Quick Look; the
  global Space/Esc/arrow handlers must respect find-field focus.
- Query changes cancel old scans; results are per-document, not per-page; no results
  message is explicit.

### R5 — Links, outline and page labels (P1)

- Enumerate link rectangles per page (`FPDFLink_Enumerate`, `GetAnnotRect`,
  `GetQuadPoints`); show a pointer cursor and a URL tooltip on hover.
- External links (`http`, `https`, `mailto`) open through the existing ShellExecute
  path; never navigate Arke itself. Internal destinations jump to the page and fit
  mode; a Back control returns to the previous location (history is P2 if it grows).
- Outline: fetch bookmarks recursively; show a compact popover (not a sidebar) only when
  the document has one; indentation by level; current page highlighted; keyboard
  navigation; click jumps and closes.
- Page labels: use `FPDF_GetPageLabel` in the floating page control and the "page x of y"
  text; fall back to 1-based numbers. Page-label changes must not break page turning.
- Links/outline must work with rotation and zoom; hit testing uses the same page-to-view
  transform as text selection.

### R6 — Password and document properties (P1/P2)

- Password dialog: password field, show/hide, Open/Cancel, inline "wrong password"
  message, retry; do not persist the password; clear it after open; cancel closes the
  preview. This also fixes the current gap where the OS engine supports passwords but
  Arke never passes one (`win_pdf.rs:51`).
- Document properties (P2): title, author, subject, keywords, creator, producer,
  creation/modification dates, PDF version, page count, page size, linearized, encrypted,
  permissions. Place behind an info affordance in Quick Look; do not add a modal for
  every PDF.
- Permission handling: if copying is disallowed, either respect it or show a clear
  notice; decide in design. Do not silently strip protection.

### R7 — Interaction, accessibility and preservation (P1)

- Preserve existing Quick Look behavior and tests: Space open/close, Esc, ←/→,
  PageUp/PageDown, Home/End, wheel page turns/scrolling, Ctrl+=/Ctrl+-/Ctrl+0, pan,
  page pill, theater/fullscreen, resize, item change, preview pane, thumbnails and
  content search (`tests_quick_look.rs:128-197`, `explorer.rs:3773-3797`).
- New keys are additive and documented in the shortcut help: Ctrl+F, Ctrl+C, rotate
  command, outline command. No collision with the global Space handler when a text field
  is focused.
- Quick Look find bar and outline are keyboard reachable; focus returns to the page when
  they close. The page's text layer is exposed to accessibility as page text (P2), with
  a stable label for the current page and page count.
- All new strings go through `crates/app/locales/app.yml`; no hard-coded English.
- The pane's existing PDF behavior is unchanged except for engine/rendering quality;
  text selection/find are Quick Look-only in this task unless the pane proves free.

### R8 — Performance, memory and security (P1)

- Targets on the benchmark machine (i5-14600KF, local SSD):
  - warm open to first page ≤150 ms for a ≤20 MiB text PDF;
  - page turn ≤100 ms; zoom re-render ≤200 ms at the same box;
  - find first hit ≤150 ms for a 100-page text PDF; complete scan ≤2 s;
  - no UI-thread work over 8 ms; scrolling stays smooth at 60 fps;
  - page cache stays within the existing 96 MiB / 24-page budget; text/search data is
    bounded separately and dropped on close.
- Render/text calls never block the GPUI thread; requests are cancellable and timed out.
- Host isolation: job object, no network, no JS/XFA, no user-writable DLL search path,
  private payload directory, SHA-256 manifest verification before load.
- Fuzz/robustness: truncated, encrypted, huge-page, 1000-page and malformed PDFs must
  fail as `Unreadable` without killing Arke; host crashes are contained.
- Memory-mapped/streamed payload loading where practical; no full-file copy per page.

### R9 — Distribution and licensing (P1)

- Bundle PDFium 160.0.8193.0 (or a reviewed newer pin) per architecture, compressed in
  the EXE like VLC (`vlc_runtime.rs:60-116`, `build.rs:181-207`); verify the manifest and
  file SHA-256 on first use; allow an explicit user-supplied runtime only if the product
  already allows that for VLC.
- x64 and ARM64 builds load their own DLL; no system-wide install, no PATH dependency.
- Installer, portable and updater carry the payload; no extra runtime prerequisite.
- Add the PDFium BSD-3 text and the third-party notices from the package's `licenses/`
  to `THIRD_PARTY_NOTICES.md` / `THIRD_PARTY_LICENSES.md` and the about data; keep
  `deny.toml` green.
- Installer growth target ≤4 MiB per architecture; exe growth correspondingly.
- If the route changes to pdf.js, the same R9 applies to Node/WebView2 payloads and
  their licences; the size target must be re-approved.

### R10 — Verification and fixtures (P1)

- Fixture corpus (checked into test assets or generated):
  - Latin + CJK + Arabic text, multi-column, RTL, vertical writing sample;
  - scanned JPEG, JPEG 2000, JBIG2, CCITT;
  - annotations (highlight, note, stamp, link), AcroForm text/checkbox/radio,
    XFA sample for graceful fallback;
  - outline 3 levels, named destinations, page labels (`i`, `A-3`), attachments;
  - encrypted AES-128 and AES-256 with empty/user/owner passwords;
  - rotated pages, large A0 page, 1000-page text document, truncated xref, damaged file;
  - transparency group, soft mask, ICC image, embedded subset fonts.
- Unit tests: FFI wrapper lifetimes, text run building, selection range mapping, find
  normalization, link hit testing, page-label fallback, protocol framing/timeouts.
- Integration tests: FakeShell/session doubles for open/password/render/text/find/link/
  outline; existing `tests_quick_look.rs` passes; new tests for Ctrl+F, copy, rotate,
  outline, page labels.
- Manual matrix: x64 + ARM64, 100%/150%/200% DPI, light/dark theme, theater/fullscreen,
  multi-monitor, network share/UNC (if supported), cloud placeholder, read-only folder.
- Performance regression: a small harness that records open/first-page/page-turn/find
  timings on the fixture corpus; no CI thresholds until stable, then guardrails.

## Acceptance criteria

1. A text PDF: dragging over a sentence and Ctrl+C pastes the exact text; double-click
   selects a word; Ctrl+A selects the page; CJK text copies correctly.
2. Ctrl+F finds a phrase on page 5 while on page 1, shows all highlights and an
   `n/total` count, Enter and Shift+Enter cycle, Esc closes; Space in the field types a
   space and does not close Quick Look.
3. An external link opens the default browser once; an internal link jumps to its page
   and fit; Back returns to the previous page (if history is in scope); links work at
   200% zoom and after rotation.
4. An outline document shows a nested popover; clicking a level jumps; page labels show
   `iv`/`A-3` in the page control; numbers fall back when absent.
5. A password PDF prompts, a wrong password shows an inline error, the correct one opens;
   Cancel closes Quick Look without an error toast; no password is persisted.
6. Rotation cycles the page and keeps text/link hit testing correct; zoom to 300%
   re-renders at the capped resolution and stays sharp at the cap.
7. A JBIG2/JPEG 2000/ICC fixture renders; an annotation/form fixture shows appearances;
   an XFA fixture shows a static fallback or a clear "unsupported" state, never executes
   script.
8. A damaged PDF reports unreadable; killing the host mid-render does not kill Arke;
   the next preview starts a new host; no orphan processes.
9. Opening a 1000-page PDF and first page render meet R8 targets; memory stays within
   budget; scrolling and find do not block the UI.
10. Existing PDF Quick Look tests (Space, arrows, wheel, Ctrl+zoom, pan, page pill,
    theater) and pane/thumbnail/content-search tests pass.
11. Installer/portable/update contain the payload for x64 and ARM64; no system DLL is
    required; `deny.toml` and notices are clean.
12. All new UI strings localized; find bar/outline keyboard reachable; focus returns to
    the page; the page text is exposed to accessibility where implemented.

## Out of scope

- Annotation editing (free text, highlight, ink, stamp), comment manager, signature
  creation/properties; PDFium can enumerate/render but the editor UI is not this task.
- Form filling, saving, AcroForm JavaScript, XFA rendering/editing; pinned PDFium build
  has `pdf_enable_v8 = false` and `pdf_enable_xfa = false`.
- Printing, presentation mode, spread modes, continuous-scroll overhaul, thumbnails
  sidebar, attachments UI beyond P2, multi-file views, OCR, AI alt text.
- Password removal, permission bypass, digital signature validation UI.
- Replacing the pane's continuous page list or the global content-search pipeline
  (`lopdf`) in this task.
- Any non-Windows platform work.

## Open questions

1. **Route**: approve PDFium (C), or require literal pdf.js (B) / WebView2 viewer (A)?
2. **Continuous scroll**: keep the page-turn Quick Look (current tests and UX), or add an
   opt-in continuous mode? Default remains page-turn unless approved.
3. **Forms**: display-only (P1) or allow filling/saving (would need PDFium form event
   plumbing and a save path; P2/P3).
4. **XFA**: is XFA required? If yes, PDFium's no-XFA build is insufficient; pdf.js is
   the only route that renders it, which reopens Route A/B.
5. **Payload budget**: confirm ~+4 MiB installer growth is acceptable; if not, PDFium
   can be a download-on-demand payload, but that breaks offline single-EXE parity.
6. **Process isolation**: is `--pdf-host` mandatory for v1, or may the first milestone
   load PDFium in-process and add the host before shipping? (Security prefers host from
   the start.)
7. **Find options**: match case/whole word in P1; diacritics in P2? pdf.js has all three.
8. **Permissions**: should copy be blocked when the PDF forbids it? pdf.js exposes
   permissions but its viewer does not consistently enforce copy restrictions; decide
   before R6.

## Milestones (estimate, after approval)

- **M0 — engine spike (1–2 days)**: load pinned PDFium privately, render/text/link/
  outline on the fixture sample, measure first-page and memory. Prove ARM64 load.
- **M1 — host + session + render (3–5 days)**: `--pdf-host`, protocol, password/unreadable,
  timeouts, session in `PdfView`, pane integration, existing tests green.
- **M2 — text layer + selection + copy (3–5 days)**: char boxes, transforms, selection,
  clipboard, word/line, rotation interaction.
- **M3 — find (2–3 days)**: async scan, highlight, count, next/prev, options, cancellation,
  focus/Space handling.
- **M4 — links, outline, labels, rotate, properties (3–5 days)**: hit testing, external
  open, internal destinations, popover, page control labels, rotation, info (P2).
- **M5 — distribution, security, polish, verification (3–5 days)**: payload/manifest/
  notices, installer/portable/update, perf harness, manual matrix, a11y strings.

Total roughly 2–3 weeks for one experienced engineer, with M0/M5 overlapping.

## Risks

- **PDFium supply chain**: `bblanchon/pdfium-binaries` is a third-party build service. Pin
  the release and SHA-256; record `args.gn`; consider building from source in CI for
  release. A compromised DLL is code execution.
- **Memory safety / malicious PDFs**: PDFium parses untrusted input in C++. The host
  process is the mitigation, not a guarantee. Budget fuzzing and crash containment.
- **Rendering regressions**: switching engines changes anti-aliasing, colour, font
  fallback and annotation appearance. Fixture golden images and a side-by-side review
  are required; do not claim pixel parity with pdf.js.
- **Text geometry edge cases**: RTL, vertical writing, rotated pages, Type3 fonts and
  ligatures can produce awkward selection. Ship best-effort with tests; do not block
  P1 on perfect bidi.
- **UX scope creep**: pdf.js's chrome invites sidebar/spread/presentation work. Keep the
  P3 list explicit; a web viewer route would reopen all of it.
- **Find performance**: naive per-page extraction on 1000-page scans can take seconds;
  cancel and cap the scan, show progress, and cache text pages bounded.
- **Locale/i18n**: new find/outline/password strings multiply across `app.yml`; budget
  translation and layout (CJK widths, RTL if supported).
- **Route reversal**: if the user insists on literal pdf.js after M1, the GPUI layers
  (text/find/outline) can be reused with pdf.js text items, but the host and payload
  work would be replaced. Decide before M1.

## References

- `research/arke-pdf-baseline.md` — current behavior, line evidence.
- `research/pdfjs-6.5.438-baseline.md` — pinned reference, feature inventory, limits.
- `research/engine-routes.md` — A/B/C/D comparison, PDFium API and payload evidence.
- `research/benchmarks.md` — measured headless pdf.js vs PDFium.
- `design.md` — proposed architecture, protocol, UI state, testing seams.
