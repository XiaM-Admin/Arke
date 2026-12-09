# Design: merge images into one PDF

## 1. Boundaries

- `arke-core::pdf_merge` (new module, `crates/core/src/pdf_merge.rs`) owns image decoding and the
  PDF bytes. It knows nothing about menus, tabs or localized text. Its public surface is small:
  the mergeable-format check the menu needs, a progress callback, cancel flag, summary and errors.
- `arke-app` owns everything user-facing: when the entry exists (`explorer_menu.rs`), the job on
  the existing per-tab archive line, progress/cancel, undo, notices, selection/inline rename, the
  Settings row and its order key, the icon and the seven translations.
- The PDF is written directly; Arke does not call a printer, Ghostscript or PDFium to make it.

## 2. Flow

1. `build_menu` (`explorer_menu.rs`) sees `!single`, every target a file whose extension is a
   format `image` can decode, and not in search mode. It adds one item between Compress and Move to
   new folder, labelled with the same unique name the command will use.
2. `C::MergePdf` runs `Explorer::start_merge_pdf`, which names the file like Compress names a
   several-item archive (`zip_stem_for_targets`: the folder's name, or the first image's stem from a
   nested tree/drive root), takes the first free name from `taken_names`, and opens an operation
   center entry with verb `op.merge_pdf`.
3. The job goes on `extract_jobs` (the tab's archive line, `queue_archive_job`), so it queues
   behind a running extract/compress, inherits the same cancel button and the same name claim.
   `ExtractJob` grows `kind: ArchiveKind::{Extract, Compress, MergePdf}` in place of `compress:
   bool`.
4. The background thread calls `arke_core::pdf_merge::merge(&sources, &dest, &options)` with
   `options.cancel = &ops.cancel` and a callback that maps `MergeProgress` onto the existing
   `ExtractProgress` counters (`files`, `done`, `total` bytes), then sends
   `AppEvent::MergePdfDone`.
5. `handle_merge_done` finishes the operation center entry (`Done`/`Cancelled`/error), removes
   nothing itself (core deletes its partial file), shows `merge.failed` or `merge.cancelled`, a
   notice only when images were skipped (clean runs live in the operation center, like compress),
   pushes `Undo::Remove(dest)` and selects/renames the new file once it is listed.
6. The file is named `...pdf`; `rename_after_compress` is renamed `rename_after_new_file` because it
   now waits for two kinds of new file, but its behavior is unchanged.

## 3. Core API

```rust
pub const MERGEABLE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "jfif", "gif", "bmp", "webp", "tif", "tiff"];
pub fn can_merge_name(name: &str) -> bool; // extension only, for the menu

pub struct MergeOptions<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a dyn Fn(MergeProgress) + Sync,
}
pub struct MergeProgress { pub files: u64, pub total: u64, pub done: u64, pub total_bytes: u64, pub done_bytes: u64 }
pub struct MergeSummary { pub pages: u64, pub skipped: u64, pub cancelled: bool }
pub enum MergeError { Exists{path}, Create{path, source}, Write(source), Empty, NothingReadable }

pub fn merge(sources: &[PathBuf], dest: &Path, opts: &MergeOptions<'_>) -> Result<MergeSummary, MergeError>
```

## 4. Core contracts

- **Page geometry**: one page per image, A4 (595.276 × 841.89 pt) with a 36 pt margin. Portrait for
  taller-than-wide images, landscape for wider ones (decided per page). The image is scaled to the
  largest size that fits the margin box, keeping its aspect, and centred; no cropping. This is the
  "document" default chosen for its print/customer-sharing fit; pages are not the image's own size.
- **Decoding**: format from content (`ImageReader::with_guessed_format`), not extension. Decode with
  a 512 MiB allocation limit, upright by EXIF orientation (`apply_orientation`), alpha flattened on
  white. Decoder failure skips that image and counts it (`skipped`); it never aborts the run. If no
  image decodes, the result is `NothingReadable` and the partial file is gone.
- **JPEG passthrough**: a baseline/extended-sequential 8-bit JPEG with one or three components is
  embedded byte-for-byte as `/DCTDecode` instead of decoded and re-deflated: no recompression, no
  quality loss, much faster on phone photos. EXIF orientation is applied by the placement matrix
  (page size swapped for the four orientations that turn it). Progressive/12-bit/4-component JPEGs
  take the decode path. Everything else is decoded to RGB and deflated (`Compression::fast`), one
  image's buffers at a time.
- **Writer**: a small streaming PDF 1.4 writer (header, one image XObject + content stream + page
  object per image, page tree, catalog, classic xref table). It is streamed rather than assembled
  with `lopdf` because a `Document` would hold every page's encoded image until the end; a
  40-photo merge would hold hundreds of MiB. `lopdf` stays Arke's reader and validates the output
  in tests.
- **Atomicity**: writes to `dest.with_extension("pdf.partial")` (`Photos.pdf.partial`), renames to
  `dest` only after the trailer and EOF; deletes the partial on cancel, decode-nothing or any
  error. `dest` is never overwritten (`create_new` on the partial; the caller's name is unique).
  A pre-cancelled call does no work and creates nothing.
- **Cancel/progress**: cancel is checked before each image and before writing its page; the summary
  reports `cancelled: true`. Progress is `files` attempted / `total` images and `done_bytes` /
  `total_bytes` from source metadata, reported before the first image and after each one.
- **Order**: pages follow `sources` order, which `build_menu` takes from the list's displayed order.
- **Memory/limits**: one decoded image at a time (plus its RGB copy and compressed bytes); no page
  tree accumulation beyond ids/offsets. Extremely large single images are bounded by the decode
  limit and are skipped if they exceed it.

## 5. App wiring

- **`MenuCommand::MergePdf`**: glyph `Icon::MergePdf` (new `assets/icons/merge-pdf.svg`, same
  single-colour stroke style), `pref_key` `"merge_pdf"`, `local_only` (server paths hide it),
  command handled in `run_command`.
- **Menu condition**: inside the existing `!self.search_mode` block, after Compress and before Move
  to new folder:
  `!single && targets.iter().all(|(path, dir)| !dir && pdf_merge::can_merge_name(file_name(path)))`.
  Label `menu.merge_pdf` with `menu_name(format!("{stem}.pdf"))`, access key derived from the label
  like Compress.
- **Job line**: `ArchiveKind` gives the verb (`op.extract`/`op.compress`/`op.merge_pdf`) for
  `handle_archive_job_dropped`, the toast (`toast.merging`) and the completion handler. `ExtractJob`
  keeps `archive: Option<..>` for password retries (only Extract has one).
- **Naming**: `zip_stem_for_targets(Some(&model.path), targets)` + `unique_file_name(..., "pdf",
  taken)`, the same call the label makes, so the menu never promises a name the command won't use.
- **Completion**: `AppEvent::MergePdfDone { job, result, name, dest }`; `handle_merge_done` mirrors
  `handle_compress_done` (finish entry, error/notice, undo, select, inline rename). A shared
  `finish_new_file` helper (undo + select + rename-after-appears) replaces the tail of
  `handle_compress_done` and is used by both, keeping one behavior for "a job made this file".
- **Settings**: add `"merge_pdf"` to `menu_order::DEFAULT` between `"archive"` and
  `"set_background"`, and the matching `MENU_PREFS` row (icon, `menupref.merge_pdf`, note
  `menupref.multi`). It is not added to the folder-menu preview, because a folder's menu never
  shows it (same as `batch_rename`). Unknown/old stored orders keep working: `resolve` inserts the
  new key after its predecessor.
- **Locales** (`crates/app/locales/app.yml`, seven languages): `menu.merge_pdf`,
  `menupref.merge_pdf`, `op.merge_pdf`, `toast.merging`, `merge.done_one`/`merge.done_other`,
  `merge.skipped`, `merge.failed`, `merge.cancelled`. Counted messages use the `_one`/`_other`
  convention. Nothing user-visible is hard-coded.
- **README**: the archive bullet gains "merge selected images into a PDF".
- **Changeset**: `cargo xtask change minor` with zh-TW/zh-CN translations.

## 6. Compatibility / migration

- No settings or data migration: an empty `menu_order` still means the built-in order, and stored
  custom orders gain the new entry at its built-in place.
- Existing compress/extract behavior is preserved by the `compress: bool` → `kind` enum change
  (the only behavior difference is the stored discriminator); its tests must stay green without
  edits.
- The PDF is plain PDF 1.4 with FlateDecode/DCTDecode and DeviceRGB/Gray images: Windows preview,
  Edge/Chrome, Acrobat and PDFium (Quick Look) all read it. No encryption, no transparency groups.

## 7. Trade-offs, risks, deferred

- **Page size is fixed A4** (chosen as the recommended default after the product question went
  unanswered): best for printing/sharing, not pixel-for-pixel archival. Making the page the image's
  own size is a local change in the geometry function (and a Settings option later).
- **Re-encoding non-JPEG images** (PNG/BMP/WebP/TIFF) inflates size relative to a JPEG passthrough;
  deflate level is fast rather than maximal. Acceptable for a first version.
- **No colour management** (CMYK JPEGs decode to RGB through `zune`, ICC profiles ignored) and no
  DPI semantics; consistent with "screen/document" pages.
- **Single-threaded decode** keeps peak memory to one image; a 50-photo merge is bounded by I/O and
  deflate CPU, with cancel available.
- **Skip vs fail**: a corrupt image is skipped with a counted notice; all-corrupt is an error. This
  matches compress's "skipped" model instead of failing a long run for one file.
- **Out of scope**: page-size/order options, PDF merging, SVG/HEIC/AVIF/RAW/PSD, OCR, bookmarks,
  metadata, password protection, server sources.

## 8. Validation

- `crates/core` unit tests on real temp files, reading the output back with `lopdf`: page count and
  MediaBox orientation; decoded RGB pixels equal the fixture (alpha flattened white); DCT stream
  bytes equal the source JPEG and its orientation matrix maps the corners onto the page; broken
  image skipped; nothing readable errors and leaves no file; cancel removes the partial; a
  pre-cancelled call creates nothing; extension helper and JPG/PDF exclusion.
- `crates/app` GPUI tests (real disk + FakeFs listing, like `tests_compress.rs`): the entry appears
  exactly for a multi-selection of supported images (not single, mixed, non-image, search mode,
  server menu, or after turning it off in settings); the label names the file; merging writes
  `Report.pdf` with N pages and selects it; a taken name is numbered; a corrupt image yields a PDF
  with the rest and a skipped notice; cancel/error leaves no file and no rename; inline rename waits
  for the listing; Ctrl+Z records `Undo::Remove`.
- Manual: merge a photo set, open the PDF in Quick Look (PDFium) and Windows/Edge, print preview at
  A4.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, the core and app
  test suites, the locale/a11y guards.
