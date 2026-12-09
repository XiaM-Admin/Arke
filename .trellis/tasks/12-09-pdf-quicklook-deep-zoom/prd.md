# PDF Quick Look deep zoom

## Goal

Quick Look can zoom a PDF page past 300% and still show real page detail instead of an
enlarged bitmap. Today `DOC_ZOOMS` stops at 3.0 and every page is rendered as one whole-page
bitmap capped at `PDF_ZOOM_SIDE = 4096` device pixels on its long side, so 300% is the last
zoom that can be sharp (and on a full-screen 4K page it is already past that cap).

## Requirements

- A PDF in Quick Look gets its own zoom ladder past 300%: add 400 %, 500 %, 600 %, 800 %.
  Text, Markdown, Office and slides keep the current ladder (max 300 %).
- Past 100 %, the base whole-page render stays as it is (capped at 4096); a second
  **window render** of the visible part of the page, at the current device scale, supplies
  the detail. The window is drawn inside the page sheet at its page position, over the base
  image.
- The window covers the visible area plus a margin; it is requested again when the visible
  area leaves the covered region (scroll, drag-pan, zoom step, resize). At most one window
  render is in flight per preview; the previous window keeps showing meanwhile.
- The window never grows past 8192 device pixels per side or 24 M pixels, and always stays
  inside the page box.
- Page turns, rotation, closing Quick Look, a new item and leaving Quick Look drop the
  window and its pending request; replies for an older generation or an older request are
  discarded (no flash of a wrong page region).
- 100 % and below is unchanged: one whole-page render, text selection and find work as
  today. Selection/copy stays disabled above 100 % exactly as it is now.
- The preview pane (`explorer_pdf_pane.rs`, thumbnails) is unchanged.

## Acceptance Criteria

- [ ] On a PDF in Quick Look, Ctrl+wheel and Ctrl+= reach 800 %; the zoom chip shows the
      percentage, and Ctrl+0 / the chip return to 100 %.
- [ ] At 400–800 % the page is drawn from a window render at device resolution: the shell
      records a window render whose box is no larger than the visible area plus margin, and
      the window's pixels are placed at the right page position (page centre stays under the
      pointer across a zoom step).
- [ ] Scrolling and drag-panning a zoomed page request a fresh window when the old one no
      longer covers what is visible, without requesting one per frame while covered.
- [ ] Turning the page, rotating it, or closing Quick Look leaves no stale window; a late
      reply cannot draw over the new page.
- [ ] Text, Markdown and Office documents still stop at 300 %.
- [ ] `cargo test -p arke-app` (Quick Look, PDF pane, preview tests) passes; existing PDF
      tests keep their assertions except the ladder itself.
- [ ] `cargo clippy -p arke-app` has no new warnings on the touched files.

## Notes

- Keep `prd.md` focused on requirements and acceptance; the technical route is in
  `design.md`, the execution order in `implement.md`.
