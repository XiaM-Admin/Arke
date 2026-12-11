# Excel Workbook Compression

> How `arke_core::excel_compress` compresses an `.xlsx` in place, and the app contracts around it.
> Learned from `.trellis/tasks/12-11-excel-compress-menu/`.

## Scope / Trigger

- Changing `compress_in_place`, `ExcelOptions`, `ExcelCompressSummary`/`ExcelCompressError`, the
  stage order, or the zip/XML rewriting in `crates/core/src/excel_compress.rs`.
- Changing the app's `MenuCommand::CompressExcel`, `ArchiveKind::CompressExcel`,
  `compress_excel::CompressExcelDialog`, `start_compress_excel`, `handle_compress_excel_done`, or
  the `op.compress_excel` progress entry.

## Signatures

```rust
pub const MAX_XLSX_BYTES: u64 = 512 * 1024 * 1024;

pub enum ExcelTrim { None, TailOnly, AllEmpty }            // Default = None
pub struct ExcelImageOptions { pub max_width: u32, pub jpeg_quality: u8, pub png_to_jpeg: bool }
pub struct ExcelOptions<'a> {
    pub cancel: &'a AtomicBool,
    pub progress: &'a (dyn Fn(ExcelProgress) + Sync),
    pub trim: ExcelTrim,
    pub optimize_types: bool,
    pub keep_hidden: bool,
    pub image: Option<ExcelImageOptions>,                  // None: pictures kept (orphans still dropped)
}
pub struct ExcelProgress { pub done: u64, pub total: u64, pub files: u64 }
pub struct ExcelCompressSummary {
    pub stats: ExcelCompressStats,
    pub before: u64, pub after: u64,
    pub backup: Option<PathBuf>,
    pub kept_original: bool, pub cancelled: bool,
}
pub fn compress_in_place(path: &Path, opts: &ExcelOptions<'_>)
    -> Result<ExcelCompressSummary, ExcelCompressError>;
```

## Contracts

- **Menu**: only when exactly one item is selected, it is a file (not a folder), its extension is
  `xlsx` (case-insensitive), and the pane is not in search mode; server shares hide it through
  `local_only`. `.xls`, `.xlsm` and container formats never show it. The label is static
  (`menu.compress_excel`), the panel names the file.
- **Panel**: opens through the Workspace-owned modal slot (single instance, `observe_release` on
  the source tab, `WeakEntity` back-reference). Tiers: Lossless (`TailOnly`, no type optimization,
  no picture compression), Balanced (default: `TailOnly`, type optimization, pictures 800 px q85,
  PNG→JPEG off), Extreme (`AllEmpty`, type optimization, pictures 640 px q72, PNG→JPEG on).
  Manual width/quality/PNG changes turn the tier into "custom" and keep the other expanded
  values; `keep_hidden` is an independent safety switch (default keep) and does not make the
  choice custom. Closing (Esc, veil, Cancel) changes nothing on disk.
- **Stage order** in core: drop hidden sheets (only while a visible sheet remains) → drop
  `docProps/thumbnail.*` and `xl/calcChain.xml` **with their relationship ids** in both
  `_rels/.rels` and `xl/_rels/workbook.xml.rels` and their `[Content_Types].xml` overrides →
  orphan media → picture recompression/renames (rewriting every `.rels`/`.xml` reference and
  `<Default Extension>` entries) → sharedStrings prune + per-sheet index remap → per-sheet trim /
  coordinate rewrite / `<col>` and `<mergeCells>` remap / safe text-to-number.
- **Limits**: file over `MAX_XLSX_BYTES`, or declared decompressed total over 2 GiB, is
  `TooLarge` before anything is read into memory. An OLE2 header (`D0 CF 11 E0 A1 B1 1A E1`) is
  `Encrypted`; a non-zip file is `NotZip`.
- **Atomicity**: the rewrite goes to a unique hidden work file next to the source
  (`.<name>.<pid>-<seq>.xlsx.partial`, `create_new`, one retry). Only a smaller candidate
  replaces the source; the original is renamed to a **unique** `.bak` (`name.xlsx.bak`,
  `name.xlsx (2).bak`, … via `path::unique_file_name` — an existing backup is never
  overwritten). If the second rename fails, the `.bak` is renamed back. Every exit path removes
  the work file.
- **Negative optimisation**: `candidate >= before` removes the work file, leaves the source
  untouched, makes no backup, and returns `kept_original: true`.
- **Cancel**: checked between stages, between sheets/pictures and per written entry. Cancelling
  returns `cancelled: true` (`Ok`, not an error), removes the work file, leaves the source and no
  `.bak`.
- **Progress**: `total` is the declared decompressed size of all parts; each part counts once
  toward `done` when rewritten and once when written back (`done = rewritten/2 + written/2`), so
  the bar advances in both halves; `files` counts parts, sheets and pictures handled. The app
  forwards it as `ExtractProgress { done, total, files }` byte-for-byte.
- **App job**: `start_compress_excel` refuses a second run of the same path while an
  `ArchiveKind::CompressExcel` job with that `ExtractJob.source` is in flight (`excel.busy`);
  the job runs through `queue_archive_job` and the progress center under `op.compress_excel`
  (icon `Icon::Zip`, same in the banner and `op_center::op_icon`). Completion must refresh the
  listing through `reload_if_showing` — **not** `finish_new_file` (nothing is new or renamed, and
  no undo entry may be written).

## Validation & Error Matrix

| Condition | Result |
| --------- | ------ |
| Extension is not `.xlsx` (any case) | `ExcelCompressError::NotXlsx`; file untouched |
| `metadata.len() > MAX_XLSX_BYTES` | `TooLarge`; file not read |
| Declared decompressed total > 2 GiB | `TooLarge`; work file never created |
| OLE2 header | `Encrypted`; file untouched |
| Not a zip / damaged part | `NotZip`; file untouched |
| Cancel at any checkpoint | `Ok(Summary { cancelled: true })`; source untouched, no `.partial`, no `.bak` |
| Candidate not smaller | `Ok(Summary { kept_original: true })`; source untouched, no `.bak` |
| Backup rename fails | `Backup`; work removed, source untouched |
| Replace rename fails | `Replace`; `.bak` renamed back, work removed |
| Same path already compressing (same tab) | No job; `excel.busy` notice |
| Workbook replaced successfully | `Ok(Summary { backup: Some(..), after < before })`; listing reloaded, notice shows sizes and percent |

## Good/Base/Bad Cases

- Good: a workbook with pictures, hidden sheets and trailing empty rows compresses in place; the
  original becomes `name.xlsx.bak`, the listing shows the new size, and the notice reports
  before → after with one-decimal percent.
- Base: a workbook that does not shrink is kept byte-for-byte, without a backup, and the notice
  says the original was kept.
- Bad: overwriting an existing `.bak`, replacing the source before the backup exists, or reusing
  the archive "new file" completion path (undo would delete the user's workbook).

## Tests Required

| Test | Assertion |
| ---- | --------- |
| `excel_compress::tests::a_tail_trim_drops_what_follows_the_data_and_keeps_the_gaps` | Tail rows/cols only; `dimension`, `<col>`, merge ranges remapped |
| `excel_compress::tests::an_empty_trim_also_drops_the_gaps_and_renumbers_every_reference` | All-empty rows/cols dropped and references renumbered |
| `excel_compress::tests::text_that_reads_as_a_number_becomes_one_only_when_that_is_safe` | Leading zeros / >15 significant digits / `1e3` stay text |
| `excel_compress::tests::hidden_sheets_leave_every_part_when_they_are_dropped` / `…stay_when_asked_for…` | Four-part cleanup; all-hidden workbook keeps them |
| `excel_compress::tests::the_thumbnail_and_the_calculation_chain_leave_with_their_relationships` | Root/workbook rels, Content_Types and parts all drop the ids |
| `excel_compress::tests::unused_shared_strings_are_dropped_and_every_index_follows` | `t="s"` remapped, text unchanged |
| `excel_compress::tests::pictures_are_scaled_down_and_re_encoded` / `…cannot_get_smaller…` / `…opaque_picture_can_turn_into_a_jpeg` | Limits, no-op on larger, `.png`→`.jpg` with rels + Content_Types |
| `excel_compress::tests::a_bigger_rewrite_leaves_the_file_alone` | `kept_original`, bytes unchanged, no `.bak`/`.partial` |
| `excel_compress::tests::a_successful_run_leaves_the_original_as_the_backup` / `an_existing_backup_is_numbered_not_replaced` | Backup content and numbering |
| `excel_compress::tests::cancelling_leaves_the_file_and_the_folder_alone` | `cancelled`, no residue |
| `excel_compress::tests::an_encrypted_workbook_is_refused…` / `a_file_that_is_not_a_zip_is_refused` / `a_workbook_over_the_limit_is_refused` / `only_a_workbook_extension_is_accepted` | Error matrix |
| `tests_compress_excel::a_single_workbook_offers_the_run` / `only_a_single_workbook_offers_the_run` | Menu visibility |
| `tests_compress_excel::the_panel_opens_on_the_balanced_level` / `a_level_switch_rewrites_the_options` / `a_hand_changed_parameter_makes_the_level_custom` / `hidden_sheets_are_kept_unless_turned_off` | Panel state machine |
| `tests_compress_excel::closing_the_panel_changes_nothing` | Esc / Cancel / veil leave disk untouched |
| `tests_compress_excel::a_submit_compresses_the_file_and_keeps_the_original` | End-to-end: replaced + smaller + readable zip, `.bak` equals original, notice sizes/percent, OpCenter entry, listing reloaded |
| `tests_compress_excel::a_workbook_that_would_not_shrink_keeps_the_original` / `a_cancelled_run_changes_nothing` / `an_unreadable_workbook_is_an_error` / `a_second_run_of_the_same_workbook_is_refused` | Result paths and busy dedupe |

## Wrong vs Correct

**Wrong**: renaming the source to `.bak` before the rewrite exists, or reusing a fixed `.bak`
name (a second compression destroys the user's first backup).

**Correct**: write and finish the work file first, compare sizes, then move the source to a
`unique_file_name` `.bak` and rename the work file into place, rolling the backup back when the
second rename fails.

**Wrong**: treating `docProps/thumbnail.*` and `xl/calcChain.xml` as plain file deletions — the
package keeps `Relationship` entries (root `_rels/.rels` for the thumbnail, workbook rels for the
calculation chain) and `[Content_Types].xml` overrides pointing at missing parts.

**Correct**: drop the parts **and** the relationship ids that target them in every rels that can
reach them, plus the content-type overrides, and assert all four layers in a test.

**Wrong**: finishing the app job with `finish_new_file` — that writes an "undo = delete" entry
and selects a new name, which would let the user delete the workbook they compressed.

**Correct**: `OpCenter::finish` with `op.compress_excel`, a notice with before/after/percent, and
`reload_if_showing` on the parent folder so the listing picks up the new size.
