# PDF Quick Look zoom window box

## Goal

A PDF page in Quick Look at 175 % shows the page's header twice: the real 175 % header, and a
smaller copy about 0.73× its size floating ~144 px lower, both sharp. The second copy is the
deep-zoom window render, letterboxed inside its div.

## Root cause

`pdf_crop_wanted` laid the window out in `pdf_target()` — the **zoomed stage box** (e.g.
2156 × 1118 at 175 % on a 1280 × 719 stage), whose aspect (1.93) is the stage's, not the page's.
The page sheet is the page's shape (1582 × 1118, 1.42), so:

- PDFium stretched the page sideways to fill the wide box (2156 wide for a 1582-wide sheet).
- `pdf_page_sheet` placed the window with `fx = sheet.width / box_.0 = 0.7336` and
  `fy = sheet.height / box_.1 = 1.0004`; the image kept GPUI's default `ObjectFit::Contain`
  inside a div of a different aspect, so it shrank to 73 % and centred vertically
  ((1079 − 2156 × 0.7336)/2 ≈ 144 px down) — the duplicate header.

A second defect kept the window churn alive: `pdf_crop_covers` inset the window by 10 % on
every side before checking the visible rectangle, so a window clamped to the page's top-left
edge (x = 0) could never pass (`visible[0] = 0 < 0 + ix`) and a new render was requested on
every frame.

## Requirements

- The window render's `page_box` is the **page's own box** at the current zoom: the sheet
  size, rounded, so its aspect equals the page's. PDFium then lays the page out without
  stretching, and the window's pixels land on the sheet one-to-one.
- The window is drawn filling its div (`ObjectFit::Fill`) so rounding can never letterbox it.
- A shown window is accepted only while its box still matches the page's own box (not the
  stage box).
- Coverage slack applies only on sides where the page leaves room: a window clamped to a page
  edge must still be considered covering the viewport, and no render may be requested per
  frame while it covers.
- Everything else (ladder, margins, caps, invalidation, generation checks, ≤ 100 % behaviour)
  stays as it is.

## Acceptance Criteria

- [x] At 175 % a page shows its header once, at the right size and place (verified on a
      three-page A2 PDF in the 0.31.1 debug build; before the fix the same PDF showed the
      duplicate header, after it one).
- [x] `pdf_zoom_goes_past_300_percent` asserts `box_ == pdf_sheet_box_for_test()` and still
      passes; `quick_look::` suite passes.
- [x] The same test's "nothing is asked for while the window covers the stage" holds after the
      coverage check change.
- [ ] `cargo fmt` clean; tests pass. (`cargo lint` has pre-existing failures in this tree,
      unrelated to this change.)
