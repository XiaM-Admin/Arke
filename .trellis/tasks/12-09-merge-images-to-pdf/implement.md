# Implementation plan: merge images into one PDF

## Ordered checklist

1. **Core module** `crates/core/src/pdf_merge.rs` + `pub mod pdf_merge;` in `lib.rs`
   - `MERGEABLE_EXTENSIONS` / `can_merge_name`; progress/summary/error types; `merge`.
   - Image open/decode (limits, orientation, alpha on white), JPEG SOF scan + orientation matrix,
     A4 geometry, deflate, streaming PDF 1.4 writer with xref, partial file + rename, cancel.
   - Unit tests in the module (fixtures made with the existing `image` dependency; output read back
     with `lopdf`).
2. **App menu** `crates/app/src/explorer_menu.rs`
   - `MenuCommand::MergePdf`; glyph; `pref_key`; `local_only`; menu condition + label; `run_command`
     arm; `start_merge_pdf`.
   - `ArchiveKind` replacing `compress: bool`; toast, queue drop verb, `AppEvent::MergePdfDone`,
     `handle_merge_done`, `merge_done_for_test`.
   - Extract the shared `finish_new_file` tail out of `handle_compress_done`.
3. **Explore plumbing** `crates/app/src/explorer.rs` (+ `explorer_ops.rs`, `explorer_view.rs`)
   - `MergePdfDone` event and dispatch; `rename_after_compress` → `rename_after_new_file` and its
     poll; toast text for the new kind.
4. **Operation center** `crates/app/src/op_center.rs`: `"op.merge_pdf"` → `Icon::MergePdf`.
5. **Icon** `crates/app/src/assets.rs` `Icon::MergePdf` + `assets/icons/merge-pdf.svg` (16×16,
   stroke 1.3, single colour, page with a fold and a picture mark).
6. **Settings** `crates/app/src/menu_order.rs` (`DEFAULT` 21→22, key after `archive`) and
   `crates/app/src/workspace_menuprefs.rs` (`MENU_PREFS` row after `archive`).
7. **Locales** `crates/app/locales/app.yml` (en, zh-TW, zh-CN, de, es, pt-BR, ja) for `menu.merge_pdf`,
   `op.merge_pdf`, `toast.merging`, `merge.done_one/_other`, `merge.skipped`, `merge.failed`,
   `merge.cancelled`, `menupref.merge_pdf`.
8. **App tests** `crates/app/src/tests_merge_pdf.rs` + `tests.rs` module + dev-deps (`image`,
   `lopdf`) if needed.
9. **README** archive bullet; **changeset** via `cargo xtask change minor`.
10. **Spec** `.trellis/spec/arke-core/backend/pdf-merge.md` (new knowledge: page geometry, JPEG
    passthrough rules, partial-file/cancel, extension list shared with the menu) and its index row.

## Validation commands

```
cargo fmt --all -- --check
cargo test -p arke-core pdf_merge
cargo test -p arke-app tests_merge_pdf
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p arke-core
cargo test -p arke-app
cargo xtask status
```

Targeted runs first; the full app suite is long but is the gate for the shared archive-job change.
Manual: merge 2–3 photos and a screenshot in the built app, open the PDF with Quick Look and Edge,
print preview A4; cancel a large merge midway and confirm the folder is clean.

## Risky files / rollback points

- `crates/app/src/explorer_menu.rs` archive job struct/queue (compress + extract paths);
  tests_compress and tests_extract_queue must pass unchanged. Revert by restoring `compress: bool`.
- `crates/app/src/menu_order.rs` constant and Settings list invariant (`MENU_PREFS` keys ==
  `DEFAULT`).
- Locale guard: every new key in all seven languages, no hard-coded Chinese.
- The PDF writer is the main correctness risk; lopdf-readback tests and a manual viewer check are
  the rollback signal (feature is additive, so reverting the commit removes it cleanly).

## Progress (2026-12-09)

- [x] Core module, streaming writer, JPEG passthrough, EXIF matrices, partial/cancel, tests.
- [x] Menu command, `ArchiveKind`, merge job, event/handler, toast, op-center icon, icon SVG.
- [x] Settings order/list, seven-language app/core locale keys, README bullets, changeset.
- [x] App tests `tests_merge_pdf.rs` (8) and core tests `pdf_merge` (12) pass.
- [x] Regression: `tests::compress::` (11), `tests::extract_queue::` (4),
  `tests::menu_customize::` (5), locale guard, menu order/prefs invariants pass.
- [x] Spec `.trellis/spec/arke-core/backend/pdf-merge.md` + index row.
- [ ] Full app suite (background run) and workspace clippy: app baseline has pre-existing
  `print_stderr`/`trivial_numeric_casts` findings outside this change; core clippy with
  `-D warnings` passes. Commit plan awaits user approval (Phase 3.4).

## Follow-ups before `task.py start`

- [ ] `prd.md` decisions folded in (A4 pages), no open questions.
- [ ] `design.md` and `implement.md` reviewed.
- [ ] No product decision left that changes the output.
- [ ] User approved the planning summary.
