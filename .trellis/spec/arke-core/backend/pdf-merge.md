# Images to PDF Merge

> How `arke_core::pdf_merge` turns several images into one streamed PDF, and the app contracts
> around it. Learned from `.trellis/tasks/12-09-merge-images-to-pdf/`.

## Scope / Trigger

- Changing `merge`, `MergeOptions`, `MergeSummary`/`MergeError`, or the page geometry in
  `crates/core/src/pdf_merge.rs`.
- Changing the app's `MenuCommand::MergePdf`, `ArchiveKind::MergePdf`, `start_merge_pdf`,
  `handle_merge_done`, or the `op.merge_pdf` progress entry.

## Signatures

```rust
pub fn can_merge_name(name: &str) -> bool;
pub fn merge(
    sources: &[PathBuf],
    dest: &Path,
    opts: &MergeOptions<'_>,
) -> Result<MergeSummary, MergeError>;

pub struct MergeOptions<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a dyn Fn(MergeProgress),
}
pub struct MergeSummary { pub pages: u64, pub skipped: u64, pub cancelled: bool }
```

## Contracts

- **Menu**: only when the selection has 2+ items, every item is a file whose extension is in
  `MERGEABLE_EXTENSIONS`, and the folder is local (not a server share); search mode has no
  compress or merge. Single images and mixed selections never show it.
- **Name**: same rule as compress — folder name for several items in the same folder, otherwise
  the first item's stem; made unique against the listing and queued claims. The menu label and
  the job use the same `unique_file_name(stem, "pdf", …)`.
- **Pages**: A4 595.276 × 841.89 pt, 36 pt margin, portrait or landscape from the upright image,
  scaled to fit without cropping, centred, upscaling allowed. Sources are in list order.
- **Page placement is y-up**: PDF image space puts `(0, 0)` at the lower-left of the unit square
  and the first decoded sample row along `y = 1`; a raster point `(s, t)` therefore enters the
  `cm` matrix as `(s, 1 - t)`. An upright page is `[w 0 0 h left bottom]` — `d` is **positive**;
  a negative `d` mirrors the picture about its horizontal centre line. The eight EXIF matrices
  in `placement()` must agree with `DynamicImage::apply_orientation` corner for corner.
- **JPEG passthrough**: baseline/extended-sequential SOF0/SOF1, 8-bit, 1 or 3 components is
  embedded as its original bytes with `/DCTDecode`; progressive, 12-bit, 4-component (CMYK) and
  everything else is decoded. EXIF `Orientation` is applied by the page matrix for passthrough
  JPEGs and by `apply_orientation` before writing pixels for decoded images.
- **Decoded pixels**: alpha is composited on white (`(c*a + 255*(255-a))/255`), RGB, deflated with
  `Compression::fast()`; the filter is dropped when deflate does not shrink the data.
- **Streaming writer**: object ids are `pages = 1`, `catalog = 2`, then `image = 3+3i`,
  `content = 4+3i`, `page = 5+3i`; classic xref + trailer + `startxref`; `/Length` exact. Images
  are written and released one at a time, never accumulated in a `lopdf::Document`.
- **Atomicity**: write `dest.with_extension("pdf.partial")` with `create_new`, rename on success;
  cancel, write failure or no readable page removes the partial. `dest` existing is `Exists` and
  is never overwritten.
- **Skips and cancel**: an unreadable image is skipped and counted (`skipped`), the rest still
  produce a PDF; cancel is checked before each image, returns `cancelled: true`, and leaves no
  file. All images unreadable is `NothingReadable`, not an empty PDF.
- **Progress**: reported before the first image and after each one, with
  `{ files, total, done, total_bytes }`; the app maps it to `ExtractProgress` (bytes as
  `done`/`total`) and reuses the archive queue, claim and cancel button.

## Validation & Error Matrix

| Condition | Result |
| --------- | ------ |
| `dest` exists | `MergeError::Exists`; untouched file |
| `sources` empty | `MergeError::Empty`; no file |
| Some image undecodable | Continue; `skipped += 1`; PDF still written |
| Every image undecodable | `MergeError::NothingReadable`; partial removed |
| Cancel before/within loop | `MergeSummary { cancelled: true }`; partial removed; no dest |
| Partial create/write/rename fails | Error; partial removed |
| Decoder over 512 MiB allocation | Skip that image |

## Good/Base/Bad Cases

- Good: three phone JPEGs (one EXIF-rotated) and a transparent PNG merge into four A4 pages;
  JPEG bytes stay untouched, the PNG gets white behind it.
- Base: two ordinary PNGs merge into two pages; one is landscape, one portrait, both centred.
- Bad: decoding every JPEG (slow, quality loss), or building a `lopdf::Document` with all pages in
  memory, or leaving a `.pdf.partial` behind after a cancel.

## Tests Required

| Test | Assertion |
| ---- | --------- |
| `pdf_merge::tests::each_image_gets_an_a4_page_of_its_own_orientation` | Page count, A4 boxes, RGB pixels, no partial |
| `pdf_merge::tests::a_baseline_jpeg_is_embedded_as_it_is` | `/DCTDecode`, original bytes, landscape box |
| `pdf_merge::tests::a_turned_jpeg_gets_a_turned_page` | EXIF 6 swaps the page's width/height |
| `pdf_merge::tests::every_orientation_puts_each_corner_where_the_decoder_does` | The 8 matrices put each source corner on the corner `apply_orientation` moves it to |
| `pdf_merge::tests::a_page_is_centred_in_its_margins` | `cm` operands are the centred, upright box |
| `pdf_merge::tests::transparency_is_flattened_on_white` | Transparent pixels are white |
| `pdf_merge::tests::an_unreadable_image_is_skipped` / `nothing_readable_leaves_no_file` | Skip count and no empty PDF |
| `pdf_merge::tests::an_existing_destination_is_not_overwritten` / `cancelling_removes_the_partial_file` | Atomicity |
| `tests_merge_pdf::several_images_offer_a_merge` / `a_single_image…` / `a_mixed_selection…` | Menu visibility |
| `tests_merge_pdf::merging_images_makes_one_pdf_with_a_page_each` | App job writes a readable PDF |
| `tests_merge_pdf::the_new_pdf_is_selected_and_renamed` / `a_taken_pdf_name_is_numbered` | Completion behaves like Compress |

## Wrong vs Correct

**Wrong**: collecting pages in a `lopdf::Document` and saving at the end (memory grows with the
number of photos), or embedding every JPEG through the decoder (slow and lossy).

**Correct**: write header, each page's objects and its compressed bytes straight to a
`BufWriter`, keeping the xref offsets, then the page tree and trailer.

**Wrong**: trusting a `.jpg` extension and sending arbitrary bytes to `/DCTDecode`.

**Correct**: sniff the format from content, parse the JPEG's SOF, and fall back to decoding when
it is not an 8-bit baseline/extended-sequential frame.

**Wrong**: writing the page's `cm` matrix as if page space ran top-down (`d = -drawn_h`, offset
`top + drawn_h`). Every page is then mirrored about its horizontal centre line, and EXIF 5–8 end
a quarter turn away; a bounds-only corner test cannot see it.

**Correct**: y-up matrices with `d = +drawn_h` for the upright case, and a test that compares the
corner mapping against `DynamicImage::apply_orientation`.
