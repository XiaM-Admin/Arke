# JSONL space-bar Quick Look

## Goal

Space-bar Quick Look shows `.jsonl` files as highlighted text instead of an empty card.

## Requirements

- `.jsonl` is classified as a code/text file, so both Space-bar Quick Look and the preview pane read it as text.
- The text is syntax-highlighted with the existing JSON rules (each line is one JSON value).
- The file list gives it the theme's code icon instead of a Windows type icon.
- No new dependency; the existing text preview path is reused (large-file paging, encoding detection, find/select/edit behavior included).

## Constraints

- Keep the extension table in `arke-core::filetype` as the single source of truth; do not add a second extension list in the app.
- Unknown extensions must keep their current behavior.
- Existing behavior for `.json`, `.jsonc` and `.json5` must not change.

## Acceptance Criteria

- [ ] `file_kind` of `events.jsonl` (any case) is `FileKind::Code`.
- [ ] `highlight::lang_for("jsonl")` returns the JSON language.
- [ ] In a GPUI test, selecting a `.jsonl` file and pressing Space opens Quick Look with `PreviewBody::Text` and the file's lines, not `PreviewBody::Nothing`.
- [ ] `cargo test -p arke-core` and the relevant `arke-app` Quick Look tests pass.

## Notes

- Reproduced from `C:\Users\14244\Desktop\素材采集_20261211_101413\events.jsonl` (one JSON event per line).
