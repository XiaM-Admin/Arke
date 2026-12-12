# Implement — PDF Quick Look on a native engine

Task: `12-08-pdf-quicklook-pdfjs-alignment`

Planning only until the user approves the route in `prd.md` (Open question 1). This
document is the execution plan for the proposed Route C (PDFium); Route B/A would
replace M0–M1 and keep the GPUI layers from M2 onward.

## Preconditions

- Route approved: PDFium 160.0.8193.0 (or a reviewed newer pin), child process isolation,
  P1/P2/P3 scope accepted.
- Decision on continuous scroll, forms display, XFA, payload budget, and find options.
- Branch/worktree created by `task.py start`; `implement.jsonl` / `check.jsonl` curated
  (done).

## M0 — Engine spike (1–2 days)

Goal: prove the pinned DLL works from Rust with the needed API subset, on x64 and
ARM64, before touching the preview.

1. Add `crates/app/assets/pdfium/<arch>/payload.zip` (or fetch in a script) containing
   `pdfium.dll`, `licenses/`, `args.gn`, `VERSION`, `manifest.json` with SHA-256.
2. Write `pdf_runtime.rs` (prepare/extract/verify) and `pdfium.rs` (load + FFI for:
   `FPDF_InitLibrary`, `FPDF_LoadMemDocument64`, `FPDF_GetPageCount`,
   `FPDF_GetPageSizeByIndexF`, `FPDF_LoadPage`, `FPDF_RenderPageBitmap`,
   `FPDFText_*`, `FPDFLink_*`, bookmark/label/meta APIs).
3. Add `--pdf-host` and a hidden probe mode that opens a fixture, prints page count,
   renders page 1, extracts text/link/outline counts, and exits.
4. Verify: no extra DLL dependency; load from private dir only; x64 + ARM64 (or CI
   cross-build); render correctness on the fixture set; first-page timings close to
   `benchmarks.md`.
5. Record: exact DLL SHA-256, build args, sizes, API functions used, any missing symbol.
   If PDFium lacks a required call (e.g., OCG), note it and adjust the P-list before M1.

Exit: a repeatable probe and a short spike note in the task; no UI changes.

## M1 — Host, session, render (3–5 days)

1. Protocol (`pdf_session.rs`): JSON-line requests, JSON-line responses + BGRA frame,
   ids, generation, deadlines, reader thread, `flume`, job object, idle exit, restart.
   Follow `thumb_host.rs:327-360` and `video_host.rs` conventions.
2. `Shell::open_pdf` + `PdfDocumentHandle` implemented for Windows; `FakeShell` double
   (`FakePdfSession`) with fixtures and failure modes.
3. Wire `PdfView`/`PreviewData::Pdf`: open session once, first page render, page turns,
   zoom targets, pane pages. Keep `win_pdf` for thumbnails only.
4. Password/unreadable/timeout states and the session teardown on Quick Look close/item
   change/app exit. No orphan processes.
5. Tests: protocol framing, timeout kill, host crash retry, password retry; existing
   `tests_quick_look.rs`, pane, thumbnail and content-search tests green. Add a manual
   matrix for a damaged PDF.

Exit: PDF Quick Look renders through PDFium; page turn/zoom/page pill behavior unchanged;
no regressions.

## M2 — Text layer, selection, copy (3–5 days)

1. `PdfTextPage` building in the host (`FPDFText_CountChars`, `GetUnicode`, `GetCharBox`,
   `GetCharOrigin`, `GetFontSize`) with line grouping; JSON response.
2. App-side `pdf_text` module: page-space rects, page→view transform (rotation + fit +
   zoom), char hit testing, selection ranges, word/line expansion, copy normalization.
3. UI: selection overlay, mouse handlers, cursor, Ctrl+C/Ctrl+A, context menu (Copy /
   Select all), clear on page turn/rotation. Do not break pan/wheel/click behavior.
4. Tests: geometry at 100/200% DPI, 0/90/180/270 rotation, CJK/combining marks, word and
   line selection, copy across line breaks; manual RTL sample.

Exit: text selection and copy work on text PDFs; scanned pages have no selection and no
error; existing interactions intact.

## M3 — Find (2–3 days)

1. `PdfFindState` + background scan with generation/cancel; page text cache; regex
   literal search (case/whole word), progressive counts.
2. Find bar UI: Ctrl+F, input, count, next/prev, Esc, match-case/whole-word toggles,
   no-results/searching states.
3. Highlights: all matches on the visible page, current match distinct, scroll to match,
   page jump when the match is elsewhere; zoomed page scroll.
4. Focus rules: Space in the field types a space and does not close Quick Look; Esc
   precedence (find first, then Quick Look) tested.
5. Tests: CJK phrase, cross-page wrap, cancel on query change, 100-page scan timing.

Exit: find works across the document without blocking the UI; no Space regression.

## M4 — Links, outline, labels, rotation, metadata (3–5 days)

1. Links: host enumeration; app hit testing; pointer/tooltip; external URL via a new
   `Shell::open_url` (http/https/mailto only); internal destination jump; optional Back
   stack (P2).
2. Outline: host tree; compact popover with indentation/current page/keyboard; button
   only when non-empty; click jump.
3. Page labels: fetch/format labels; page control and "page x of y" use them; fallback
   numbers.
4. Rotation: footer button + key; 90° steps; render target unchanged; text/link transforms
   correct; selection/find scroll reset.
5. Metadata (P2): info popover with the fields in R6; permissions display; attachments
   list if cheap.
6. Tests: external link single-open, internal jump, outline jump, labels, rotation hit
   testing at 200% zoom.

Exit: R5/R6 P1 features work; no regression in page pill or page turns.

## M5 — Distribution, security, polish, verification (3–5 days)

1. Payload build: `build.rs` embeds the arch payload (like `vlc_payload`), manifest and
   SHA-256 verification, private extraction, notices/about data, `deny.toml`.
2. Installer/portable/updater: confirm payload is inside the EXE and survives update;
   x64/ARM64 builds; size check ≤4 MiB installer growth.
3. Security: job object, no network, no JS/XFA; optional restricted token; test a
   malicious/truncated fixture; kill host mid-render.
4. Performance: harness on fixtures; verify R8 targets; tune frame transport/cache if
   needed.
5. UX/a11y/i18n: strings in `app.yml`, find/outline keyboard, focus return, page text
   accessibility (P2), light/dark and theater/fullscreen.
6. Manual matrix + release notes; update the task's implementation notes with measured
   numbers and any deviations.

Exit: all acceptance criteria checked; installer/portable/update verified; no open
blockers.

## Files likely touched

- `crates/app/src/pdfium.rs` (new)
- `crates/app/src/pdf_runtime.rs` (new)
- `crates/app/src/pdf_host.rs` (new)
- `crates/app/src/pdf_session.rs` (new)
- `crates/app/src/pdf_text.rs` (new, app-side)
- `crates/app/src/explorer_pdf_find.rs` (new)
- `crates/app/src/explorer_pdf_outline.rs` (new)
- `crates/app/src/explorer_preview.rs` (PdfView, cache, pdf_look, selection/find UI)
- `crates/app/src/explorer.rs` (key routing, Space/find precedence)
- `crates/app/src/shell.rs` (open_pdf API/types)
- `crates/app/src/win.rs` (implementation, job/process, open_url)
- `crates/app/src/thumb_host.rs` (extract job-object helper, if shared)
- `crates/app/src/main.rs` (host arg dispatch)
- `crates/app/build.rs` (payload embed)
- `crates/app/Cargo.toml` (windows features if needed; no PDF crate dependency)
- `crates/app/assets/pdfium/<arch>/…` (payload)
- `crates/app/locales/app.yml` (strings)
- `THIRD_PARTY_NOTICES.md`, `THIRD_PARTY_LICENSES.md`, about data, `deny.toml` if needed
- `xtask` packaging/verification if payload paths are enumerated there
- `crates/app/src/tests_quick_look.rs`, `tests.rs`, new tests modules

Avoid touching `crates/core/src/pdf_text.rs` (global content search) and thumbnail
rendering unless a test forces it; those are separate follow-ups.

## Verification checklist

- [ ] Pinned payload SHA-256 and build args recorded; x64 and ARM64 load.
- [ ] No system DLL/PATH dependency; private load only; host isolation/job object.
- [ ] Page render, zoom, rotation, annotations/forms appearance.
- [ ] Text selection/copy (Latin, CJK), word/line, Ctrl+A.
- [ ] Find across pages, highlights, count, next/prev, Space-in-field.
- [ ] Links external/internal, outline, page labels, password retry/cancel.
- [ ] Damaged file, host crash, timeout, 1000-page, 4K page, ARM64.
- [ ] Existing Quick Look/pane/thumbnail/content-search tests pass.
- [ ] Installer/portable/update contain payload; notices/deny clean; size target.
- [ ] Strings localized; find/outline keyboard; focus return; a11y page text.
- [ ] Performance targets measured and recorded.

## Rollback

The engine switch is behind `PdfDocumentHandle`; keep `win_pdf` and the old
`Shell::render_pdf` path until M1/M2 are green. If the route fails, the UI work can be
reverted independently; the payload is additive and removable. Route B/A would replace
`pdf_session`/`pdf_runtime` but keep `pdf_text`/`explorer_pdf_find` with an adapter.

## Progress (2026-12-08, route C)

Landed in the working tree, not committed:

- M0/M1: pinned PDFium 160.0.8193.0 payloads for x64/ARM64, private
  extraction/SHA-256 check, FFI, `--pdf-host`, `pdf_session`, and the Windows renderer
  now goes through the host. `win_pdf::render_page` returns text and document labels.
  Quick Look page turns/zoom/cache/tests still pass.
- M2: text layer overlays, drag selection, `Ctrl+A`, `Ctrl+C`, `Esc` precedence; the
  document copy-permission bit is parsed but not enforced yet; selection is cleared on
  page turns.
- M3 (partial): in-page find bar (`Ctrl+F`), match count, next/previous, highlights,
  and `Esc` close. Search is ASCII case-insensitive and page-local; cross-page wrap,
  match-case/whole-word, and scroll-to-hit are still open.
- M4 (partial): page labels now feed the page pill; outline tree is fetched by the host
  and shown in a compact contents popover with page jumps. `renders_pages_with_pdfium`
  covers labels and an outline in the tiny fixture. Links, user rotation, password
  retry, and metadata are not wired to UI yet.
- Polish: localized contents strings; PDF-specific dead-code warnings silenced where
  the host APIs are intentionally ahead of the UI.
- Verification: `cargo check -p arke-app`, `cargo fmt`, and the PDF test subset
  (`cargo test -p arke-app pdf`) pass. A real-window visual check was attempted but
  the computer-use backend was unavailable (`CU_PREPARATION_FAILED`/`TASK_TIMEOUT`).

