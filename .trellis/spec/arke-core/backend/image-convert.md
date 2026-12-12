# Image Format Conversion

> How `arke_core::image_convert` writes a copy of an image in another format, and the app
> contracts around it. Learned from `.trellis/tasks/12-12-image-format-convert/` and
> `.trellis/tasks/12-12-image-to-ico/`.

## Scope / Trigger

- Changing `convert`, `ConvertFormat`, `ConvertOptions`, `ConvertSummary`/`ConvertError`, or the
  encoders in `crates/core/src/image_convert.rs`.
- Changing the app's `MenuCommand::ConvertImage`, `ArchiveKind::ConvertImage`, `start_convert`,
  `handle_convert_done`, `AppEvent::ConvertImagesDone`, or the `op.convert_image` entry.

## Signatures

```rust
pub const CONVERTIBLE_EXTENSIONS: &[&str]; // png jpg jpeg jfif gif bmp webp tif tiff
pub fn can_convert_name(name: &str) -> bool;

pub enum ConvertFormat { Png, Jpeg, WebP, Bmp, Tiff, Ico } // ALL, extension(), matches_extension()
pub fn convert(
    plan: &[(PathBuf, PathBuf)], // (source, destination); destinations already unique
    format: ConvertFormat,
    opts: &ConvertOptions<'_>,
) -> Result<ConvertSummary, ConvertError>;

pub struct ConvertOptions<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a dyn Fn(ConvertProgress),
}
pub struct ConvertSummary {
    pub converted: u64,
    pub failed: u64,
    pub cancelled: bool,
    pub outputs: Vec<PathBuf>,
    pub first_error: Option<String>,
}
```

## Contracts

- **Menu**: offered for one image, or for several when every selected item is a file whose
  extension is in `CONVERTIBLE_EXTENSIONS` (SVG, HEIC/AVIF, RAW, PSD and ICO are not decodable
  sources here; ICO is a target only); mixed selections and folders never show it; search
  results don't convert (they may span folders). Targets are `ConvertFormat::ALL` less those
  **every** source already is (`matches_extension`: `jpg`/`jpeg`/`jfif` are one family,
  `tif`/`tiff` another).
- **Settings and access keys**: the submenu is the `convert_image` entry of Settings › Context
  menu (`menu_order::DEFAULT` and `workspace_menuprefs::MENU_PREFS`, same index) and can be
  dragged or hidden as a whole. Its own access letter and the five target rows' letters must be
  free among the rows of both image menus in every locale (`access_tests::MENUS`: `file_image`,
  `files_images`, `convert_sub`).
- **Decode**: `thumbs::decode_photo(bytes, u32::MAX)` — full size (never the thumbnail's
  downscale), content sniffing, EXIF orientation applied, 512 MiB allocation cap; an animated
  GIF converts its first frame and 16-bit channels come out 8-bit.
- **Encode**: PNG lossless (`CompressionType::Best`, adaptive filter); JPEG at quality 90 with
  transparency flattened on white; WebP lossless (VP8L); BMP and TIFF as 32-bit RGBA. ICO is one
  PNG-compressed RGBA frame, shrunk (never enlarged) to fit 256×256 keeping the aspect ratio and
  centred on a transparent square (`ico_square`), since the format stores at most 256×256 per
  frame and icons are square; alpha is kept, not flattened. Extensions written: `png`, `jpg`,
  `webp`, `bmp`, `tiff`, `ico`.
- **Naming**: `start_convert` picks `path::unique_file_name(stem, format.extension(), …)` against
  the folder listing and this tab's queued `ExtractJob.claims`, and claims every output it plans
  (`claims` is a `Vec<(PathBuf, String)>` of lowercase names so later queued jobs see them).
  Sources are kept; an existing destination is never overwritten (checked before encoding and
  again before the rename).
- **Atomicity**: each output is encoded fully in memory, written to
  `dest.with_extension("ext.partial")` (`create`), and renamed into place; any failure removes
  the partial. Nothing is written for a source that fails to decode.
- **Skips, failures, cancel**: sources already in the target are skipped by `start_convert`
  before the job (the core takes only the pairs to write); an undecodable or unwritable file is
  counted in `failed` and the rest continue; cancel is checked before each image, reports
  `cancelled: true`, and leaves the files already written.
- **Progress**: `{ files, total, done, total_bytes }` before the first image and after each one;
  the app maps it to `ExtractProgress` (bytes as `done`/`total`) and reuses the archive queue,
  claims and the banner's cancel button.
- **Completion**: `AppEvent::ConvertImagesDone { job, result, name, skipped }`. The progress
  center closes under `op.convert_image` (`op_center::op_icon` → `Icon::Image`, banner
  `toast.converting`); all outputs are one undo step (`Undo::Remove`, verb `op.convert_image`);
  a single output is selected and renamed like a new archive. A run with skips or failures also
  raises a toast (`convert.done_one/_other` + `convert.skipped` + `convert.failed_count`); a
  clean run lives in the operation center only, as compress and merge do.
- **i18n**: `menu.convert_image`, `menu.convert_{png,jpeg,webp,bmp,tiff,ico}`,
  `access.convert_image`, `access.convert_{png,jpeg,webp,bmp,tiff,ico}`, `op.convert_image`,
  `toast.converting`, `convert.done_one/_other`, `convert.skipped`, `convert.failed_count`,
  `convert.all_skipped`, `convert.failed`, `convert.cancelled` in all 7 languages (app.yml);
  core errors `convert.empty`, `convert.nothing`, `convert.exists`, `convert.read_failed`,
  `convert.write_failed`, `convert.decode_failed` (core.yml).

## Validation & Error Matrix

| Condition | Result |
| --------- | ------ |
| Empty plan | `ConvertError::Empty`; no file |
| Destination exists | That image fails (`convert.exists`); existing file untouched |
| Source unreadable / undecodable | `failed += 1`, `first_error` kept; other images continue |
| Every source fails | `ConvertError::NothingConverted { error }`; no file left, no partial |
| Cancel before an image | `ConvertSummary { cancelled: true }`; files written so far stay |
| All sources already the target | No job; notice `convert.all_skipped` |
| Partial write or rename fails | That image fails; partial removed |

## Good/Base/Bad Cases

- Good: a transparent PNG converts to JPEG with the alpha flattened on white; an EXIF-rotated
  phone JPEG converts to PNG upright (portrait), not landscape; a 400×200 PNG becomes a 256×256
  icon with its 256×128 content centred between transparent bands.
- Base: two PNGs convert to JPEG beside them, originals untouched; with an `a.jpg` already
  listed, the output is `a (2).jpg`.
- Bad: decoding at a fixed `max_side` (silently downscales), writing straight to the
  destination (a half image under the real name after a crash), offering a target every source
  already is, or running the conversion on the UI thread (the `debug_assert_not_ui_thread`
  guard fires).

## Tests Required

| Test | Assertion |
| ---- | --------- |
| `image_convert::tests::every_target_format_is_written_and_reads_back` | Each target sniffs back as that format; size kept; color close |
| `image_convert::tests::an_icon_is_a_transparent_square` | ICO sniffs back; 9×5 becomes 9×9 with transparent padding; color kept |
| `image_convert::tests::a_large_image_shrinks_to_the_icon_limit` | 400×200 becomes 256×256, content 256×128 centred |
| `image_convert::tests::jpeg_flattens_transparency_on_white` / `a_tiny_transparent_png_converted_to_png_keeps_alpha` | Alpha handling per format |
| `image_convert::tests::the_exif_orientation_is_applied` | EXIF 6 JPEG → portrait PNG |
| `image_convert::tests::a_broken_image_fails_without_leftovers` / `an_existing_destination_is_not_overwritten` | Atomicity and no overwrite |
| `image_convert::tests::cancelling_before_the_first_image_writes_nothing` / `one_failure_does_not_stop_the_rest` | Cancel and per-file failure |
| `image_convert::tests::the_progress_ends_with_every_source_counted` | `files`/`total`/bytes at the end |
| `image_convert::tests::formats_match_their_extension_families` / `convertible_names_are_the_formats_arke_decodes` | Skip families and the menu's name check |
| `tests_convert_image::a_single_png_offers_every_other_format` / `a_jpeg_is_not_offered_jpeg` / `a_mixed_selection_is_not_offered_conversion` | Menu visibility and hidden target rows |
| `tests_convert_image::a_single_image_converts_to_a_new_file` / `several_images_convert_one_by_one` | App job writes readable files; source kept |
| `tests_convert_image::a_png_converts_to_an_icon` | App writes a readable `.ico` (square), selected, no partial |
| `tests_convert_image::images_already_in_the_target_format_are_skipped` / `a_taken_name_is_numbered` / `a_broken_image_is_an_error_without_files` | Skips, unique names, error and no partial |

## Wrong vs Correct

**Wrong**: `decode_photo(bytes, 1600)` when converting — it is the preview's pixel cap and
silently downscales big photos.

**Correct**: `decode_photo(bytes, u32::MAX)` for a full-size, EXIF-upright decode, and keep the
allocation cap it applies.

**Wrong**: deciding "already this format" with `ext == format.extension()` — `jpeg` files would
be offered JPEG (written as `name (2).jpg`), and `tif` offered TIFF.

**Correct**: `ConvertFormat::matches_extension` folds `jpg`/`jpeg`/`jfif` and `tif`/`tiff`
together; the menu hides a target only when every source already is it, and `start_convert`
counts the rest as skipped.

**Wrong**: encoding an RGBA image straight into the JPEG encoder (or with `to_rgb8`), leaving
transparent pixels' colors in the output.

**Correct**: composite on white first (`flatten_on_white`), then encode RGB at quality 90.

**Wrong**: writing the RGBA image straight into the ICO encoder — it rejects frames larger than
256×256 — or resizing every source to exactly 256×256, which stretches non-square pictures.

**Correct**: `ico_square` first: shrink to fit 256 keeping the aspect ratio (never enlarge), then
centre the result on a transparent square canvas, and encode that one RGBA frame.

**Wrong**: writing the encoded bytes to the destination name directly.

**Correct**: write `name.ext.partial`, re-check the destination doesn't exist, rename; remove
the partial on any failure so a broken image never appears under its real name.
