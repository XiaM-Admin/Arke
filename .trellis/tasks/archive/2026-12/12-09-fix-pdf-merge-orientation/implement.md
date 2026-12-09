# Implement — fix the page placement matrix

## Checklist

1. **`placement()`** (`crates/core/src/pdf_merge.rs`, ~line 283)
   - Rename the last offset `top` → `bottom` (it is the lower edge in page space).
   - Replace the eight matrices with the table in `design.md`.
   - Extend the doc comment: PDF image space is y-up, the first sample row is at `y = 1`, an
     upright draw has a positive `d`.
2. **`PageLayout::of()`**
   - `let bottom = (height - drawn_h) / 2.0;` (renamed from `top`), pass it to `placement`.
   - No other geometry change.
3. **Tests** (`mod tests`)
   - Delete `every_orientation_draws_its_corners_on_the_image_box` (bounds-only, cannot see a
     flip).
   - Add `every_orientation_puts_each_corner_where_the_decoder_does`:
     - 2×2 `RgbaImage` with four distinct colours, `DynamicImage::apply_orientation(case)` as
       ground truth;
     - for each source corner, evaluate the matrix at `(s, 1-t)`, map the page point back into
       display coordinates against the drawn box, and assert it equals the corner the decoder put
       that colour on (0.01 pt tolerance).
   - Add `a_page_is_centred_in_its_box` (non-square PNG; margins symmetric, box centred on both
     axes) if not already covered.
4. **Validation**
   - `cargo test -p arke-core pdf_merge`
   - `cargo test -p arke-core` (whole core)
   - `cargo clippy -p arke-core --tests`
   - Manual: write a PDF from two images with visible asymmetry (one PNG, one EXIF-6 JPEG) and
     open it; pages match the files.
5. **Spec** — `.trellis/spec/arke-core/backend/pdf-merge.md`: add the y-up rule under
   "Contracts", the corrected corner-mapping test in "Tests Required", and the mirrored-matrix
   mistake under "Wrong vs Correct".

## Review gates

- After the code edit: run the new test against the **old** matrices first to prove it fails,
  then against the fix (red → green).
- Before commit: whole-crate tests + clippy, plus the spec update, in the same task.

## Rollback

Single file change plus one spec file; `git checkout -- crates/core/src/pdf_merge.rs` reverts.

## Result

- `placement()` rewritten (y-up, case 1 positive `d`); `PageLayout::of` names the offset `bottom`.
- Tests: the old bounds-only test is replaced by
  `every_orientation_puts_each_corner_where_the_decoder_does` (red on the old matrix:
  "NoTransforms: corner 0,0 lands on (0,1)", green after the fix) and
  `a_page_is_centred_in_its_margins`.
- `cargo test -p arke-core pdf_merge`: 13 passed. Whole `arke-core`: 600 passed, 3 environment
  failures unrelated to this change (`net::unreachable_hosts_are_reported_quickly`,
  `sort::sorting_while_type_names_arrive_is_a_total_order`,
  `format::tests::type_label_decides_between_table_windows_and_fallback`).
- `cargo test -p arke-app merge_pdf`: 8 passed.
- `cargo clippy -p arke-core --tests`: no new warning.
- Manual render: a PNG with four coloured corner blocks merged to a PDF, rendered at 72 dpi with
  MuPDF — the blocks sit on the matching page corners.
- Spec updated; changeset `1796799347-mergedpdfsnolongershowim.md`.

