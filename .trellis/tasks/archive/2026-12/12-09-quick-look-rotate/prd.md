# Quick Look rotate PDFs and images

## Goal

Quick Look can rotate PDF pages and images by keyboard and by footer hints, without changing
the file and without taking over the existing zoom shortcuts.

## Requirements

- **R1 — Images:** every 90° step rotates the image on screen clockwise or counter-clockwise.
  The card and fit follow the rotated aspect ratio; the metadata line keeps reporting the
  file's real pixel size.
- **R2 — PDFs:** every 90° step rotates the page view; page turns keep the same rotation for
  the whole document. Text selection, find highlights and copying stay aligned with the rotated
  picture. Existing page rotation (`/Rotate`) is honoured on top of it.
- **R3 — Keys:** `Ctrl+Shift++` rotates clockwise, `Ctrl+Shift+-` counter-clockwise. The existing
  `Ctrl++` / `Ctrl+-` / `Ctrl+0` zoom shortcuts are unchanged.
- **R4 — Footer hints:** the Quick Look footer shows clickable rotate hints for images and PDFs
  only (`ql-hint-rotate-right`, `ql-hint-rotate-left`), calling the same function as the keys.
- **R5 — Scope:** rotation applies only while Quick Look is open on an image or PDF; moving to
  another item starts unrotated. Other preview kinds ignore the keys.
- **R6 — Regressions:** a rotated image stays sharp when zoomed (the full-resolution image is
  rotated too), and a rotated PDF keeps its fit, page count, page labels and zoom.

## Acceptance Criteria

- [ ] Image in Quick Look: two clockwise steps turn a wide picture tall; the fourth step returns
  to the original bytes and size. The metadata still shows the file's width × height.
- [ ] PDF in Quick Look: each step re-renders the current page at the new rotation; turning to
  the next page keeps it; text selection highlights land on the glyphs.
- [ ] Keys: `Ctrl+Shift+=` (the `+` key) rotates clockwise, `Ctrl+Shift+-` counter-clockwise;
  `Ctrl+=`, `Ctrl+-`, `Ctrl+0` still zoom/reset.
- [ ] Footer: rotate hints appear for images and PDFs, not for text/video/office; clicking one
  rotates and does not move the list.
- [ ] Switching to another item resets rotation; Quick Look on a non-rotatable kind ignores the
  keys.

## Notes

- The file is never written; this is a view transform only.
- Rotation is clockwise-positive, in quarter turns, matching PDFium's `rotate` parameter.
