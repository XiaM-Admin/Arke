# Fix mirrored pages in the merged PDF

## Goal

Every page of a merged PDF shows its image the way the file itself shows it — upright, not
mirrored, not turned. Today a page comes out flipped about its horizontal centre line, and for
EXIF orientations 5–8 it is also a quarter turn away from correct.

## Report

Multi-select some images, right-click "合并为 “zk.pdf”", open the result: the pages are the
original pictures mirrored and rotated 180°.

## Confirmed root cause (evidence)

`crates/core/src/pdf_merge.rs` writes each page's `cm` matrix as if page space ran top-down.
PDF image space is y-up: the unit square's `(0, 0)` is the lower-left and the first decoded sample
row sits along `y = 1`. So an upright page needs `d = +drawn_h`, but every case in `placement()`
uses the mirrored sign; the page is consequently drawn upside down.

A PDF written with the current code and rendered with MuPDF was probed with a coloured block in
the source image's top-left corner: for each of the 8 EXIF cases the block appears at a corner
vertically mirrored from where it belongs; cases 5–8 are also rotated a quarter turn relative to
`image::DynamicImage::apply_orientation` (the transform the decoded path already uses). Probe
result: all 8 current matrices wrong, all 8 corrected matrices right.

## Requirements

- **R1 Decoded images upright**: png/gif/bmp/webp/tif/tiff, and any JPEG that has to be decoded,
  are drawn upright on their page (their pixels are already turned upright by
  `apply_orientation`, so the page matrix must be the plain upright one).
- **R2 JPEG passthrough agrees with the decoder**: for a baseline JPEG embedded as `/DCTDecode`,
  the page matrix must place the stored pixels exactly where `apply_orientation` would for that
  EXIF orientation — for all eight values.
- **R3 Geometry unchanged**: A4 595.276 × 841.89 pt, 36 pt margin, portrait/landscape chosen from
  the upright image, scaled to fit without cropping, centred; no upscaling rule changes.
- **R4 Tests that would catch a flip**: the corner mapping of all eight orientations is asserted
  against `image::imageops`, not only "the corners stay on the box" (the old test passes a
  mirrored or quarter-turned matrix).
- **R5 Neighbours untouched**: menu condition, naming, streaming writer, DCT passthrough bytes,
  deflate, skip/cancel/atomic-rename behaviour and the app job all keep working.

## Acceptance Criteria

- [x] An asymmetric source image (marker in its top-left) reaches the PDF with the marker in the
  page box's top-left, checked by rendering the written PDF, not only by reading the matrix.
  (Corners PNG merged by `merge`, rendered with MuPDF: red TL, blue TR, green BL, yellow BR.)
- [x] For each EXIF orientation 1–8, `placement()` maps each source corner onto the corner
  `image::DynamicImage::apply_orientation` moves it to (within 0.01 pt).
- [x] `cargo test -p arke-core pdf_merge` passes; `cargo clippy -p arke-core --tests` adds no new
  warning (three pre-existing `useless_vec!` hits in the untouched A4 test remain).
- [x] Existing page-geometry tests (`each_image_gets_an_a4_page_of_its_own_orientation`,
  `a_baseline_jpeg_is_embedded_as_it_is`, `a_turned_jpeg_gets_a_turned_page`) still pass unchanged.
- [x] `.trellis/spec/arke-core/backend/pdf-merge.md` records the y-up rule and the new test.

## Non-goals

- Page size / margin / naming / menu / localization are not revisited.
- No migration of already-written PDFs; only new merges change.
