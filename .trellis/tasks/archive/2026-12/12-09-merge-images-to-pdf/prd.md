# Merge selected images into one PDF

## Goal

A user who selects several images in a folder can turn them into one PDF from the item context
menu ("Merge into “Photos.pdf”"). The entry exists only while that multi-selection is all images;
the PDF has one page per image, in the order the list shows them.

## Background

- `Explorer::build_menu` (`crates/app/src/explorer_menu.rs:2023-2154`) already shapes the
  multi-selection menu: Compress, Move to new folder and Batch rename are offered for any
  `!single` selection; Compress is hidden in search mode and for server paths (`local_only`).
- `zip_stem_for_targets` (`explorer_menu.rs:4916`) names a several-item archive after the folder
  and the menu label spells that name (`menu.compress`); this is the precedent for the file name.
- Archive work already runs on a per-tab queue (`queue_archive_job`, `explorer_menu.rs:3612`)
  behind `OpCenter`, with cancel in the toast/operation center, an `Undo::Remove` entry, a notice,
  and inline rename of the finished file once listed (`rename_after_compress`). A merge is the
  same shape of job.
- `arke-core` already depends on `image` 0.25 (png/jpeg/gif/bmp/webp/tiff), `flate2` and `lopdf`
  0.47 (reader), so writing PDF pages needs no new dependency.
- Context-menu entries are mirrored in Settings › Context menu (`menu_order::DEFAULT`,
  `workspace_menuprefs::MENU_PREFS`), so a new entry must also be listed there and can be turned
  off and reordered.
- UI text lives in `crates/app/locales/app.yml` (en, zh-TW, zh-CN, de, es, pt-BR, ja); guards fail
  on a missing key or hard-coded Chinese UI text.

## Requirements

- **R1 Menu condition**: with more than one target selected, all of them files in a format Arke
  can decode (png, jpg/jpeg/jfif, gif, bmp, webp, tif/tiff), the menu offers "Merge into
  “<name>.pdf”" between Compress and Move to new folder. One image, a folder, a PDF, an
  unsupported image (HEIC/AVIF/RAW/PSD/SVG) or a mixed selection offers nothing. Search results
  and server paths never offer it.
- **R2 Output**: the PDF is written in the current folder, named like Compress names a
  several-item archive (the folder's name; the first image's stem for a drive root or a nested
  tree selection), numbered when taken. The finished file is selected and offered the inline
  rename once it appears; Ctrl+Z removes it (recycle bin) like a finished archive.
- **R3 Pages**: one page per image, in the displayed order of the selection. Every page is A4
  (595.276 × 841.89 pt) with a 36 pt (12.7 mm) margin, portrait for tall images and landscape for
  wide ones, image scaled to fit without cropping and centred. Images are decoded upright by EXIF
  orientation, alpha is flattened on white.
- **R4 Job behavior**: the merge shows in the operation center with image-count progress, can be
  cancelled from the progress toast/center, and leaves no partial file: writes
  `Photos.pdf.partial`, renames only on success, deletes it on cancel or failure.
- **R5 Unreadable images**: an image the decoder rejects is skipped (counted), the rest still make
  the PDF, and the notice says how many were skipped. All-unreadable input fails with an error and
  leaves no file.
- **R6 Settings**: the entry appears in Settings › Context menu, can be turned off and dragged.
- **R7 Localization**: all user-visible text exists in the seven languages; the icon follows the
  existing single-colour 16×16 style.

## Key decisions

- **A4 pages**, not image-sized pages: chosen as the recommended default when the product question
  went unanswered — it is what image-to-PDF tools do for printing and sending to customers. The
  geometry is one function, so "actual size" can be revisited.
- **Same name rule as Compress** rather than a fixed "Images.pdf": one rule users already know from
  the neighboring entry, and the inline rename covers the rest.
- **Skip corrupt images** (compress's "skipped" model) instead of failing a long run for one file.
- **JPEG passthrough** (baseline 8-bit, 1/3 components) for speed/size; everything else is decoded
  and deflated.

## Acceptance Criteria

- [ ] Selecting three PNG/JPG files and running the entry writes `<folder>.pdf` containing three
      A4 pages; each image fits uncropped in the margin box, centred, and its page orientation
      matches its aspect.
- [ ] The entry is absent for one image, a folder, a `.pdf`, a `.heic`, a mixed selection, search
      results, and server menu items.
- [ ] The finished PDF is selected; inline rename starts once the list shows it; Ctrl+Z removes it.
- [ ] Cancel during a merge, and any failure, leaves neither the PDF nor a `.partial` file; a
      cancelled merge shows the cancelled notice and no rename.
- [ ] A corrupt image among good ones yields a PDF with the good pages and a "skipped" notice;
      all-corrupt input shows an error and leaves no file.
- [ ] The operation center shows "Merge images" with progress and a working Cancel; the toast says
      "Merging <name>".
- [ ] Settings › Context menu lists the entry; turning it off removes it from the menu.
- [ ] The menu label in all seven languages is localized and names the actual output file.
- [ ] `cargo test -p arke-core pdf_merge` and the app merge tests pass; the existing compress,
      extract-queue and menu-customize tests pass unchanged.

## Out of Scope

- Password protection, bookmarks, OCR, metadata, page-size or page-order options.
- Merging PDFs/Office documents, SVG, HEIC/AVIF/RAW/PSD, animated frames beyond the first.
- Network/server sources (the entry is not offered).
