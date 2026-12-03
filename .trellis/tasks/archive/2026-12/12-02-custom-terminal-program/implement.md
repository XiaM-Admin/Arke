# Implementation Plan: Custom Terminal Program for Open in Terminal

## Ordered Checklist

1. **Pre-dev check**:
   - Load `trellis-before-dev`; read `.trellis/spec/arke-app/backend/index.md`,
     `settings-json.md`, `quality-guidelines.md`, and the two guides in `implement.jsonl`.
2. **Template (`crates/app/src/external.rs`)**:
   - `Use::Terminal`; `Piece::Dir` (add to `is_path`); `Paths.dir`; `expand` arm; `placeholder`
     `(Use::Terminal, "dir")`; default-append `Piece::Dir` for `Use::Terminal`.
   - Refuse the pipe form for every non-preview use; rename `TemplateError::PipeForCopy` →
     `PipeNotPreview` and update its two test references.
   - Add `terminal_args` + `start_terminal`; add `open_terminal_at(shell, setting, dir)`
     (custom only for local paths, else `shell.open_terminal`; parse error is returned, no
     fallback).
   - Extend the module header docs with the terminal setting and `{dir}`.
   - Unit tests: fill/quote, default append, unknown `{file}`, braces, pipe refused.
3. **Setting (`crates/app/src/settings.rs`)**:
   - Add `terminal_program: String` after `external_preview` with a doc comment; default
     `String::new()`.
   - Tests: default empty; round-trip through save/load; `parse_export` keeps it.
4. **Dispatch**:
   - `explorer_menu.rs`: `open_terminal(&self, targets, cx)`; read
     `SettingsStore::global(cx)...terminal_program` on the UI thread; in the spawned `"terminal"`
     thread call `crate::external::open_terminal_at`; keep the `error.terminal_failed` notice.
   - `explorer_view.rs:2110`: pass `cx` from `handle_empty_double_click`.
   - `workspace_sidebar.rs:3926-3933`: read the setting before spawning; call
     `crate::external::open_terminal_at`; keep log-only errors.
5. **Settings UI (`crates/app/src/workspace_settings.rs`)**:
   - `SettingsPage.terminal_input` + `_terminal_input`; create/subscribe in `open_settings` with
     `on_command_input(|s| &mut s.terminal_program)`; `TERMINAL_PLACEHOLDER = "program.exe {dir}"`.
   - Add the `card(Icon::Terminal, ...)` row on the Files page right after the empty-double-click
     card, before `preview_card`.
   - Add `terminal_input_for_test()` next to `accent_input_for_test`.
6. **Locales (`crates/app/locales/app.yml`)**:
   - `settings.terminal_program` and `settings.terminal_program_desc` in all 7 languages
     (`en`, `zh-TW`, `zh-CN`, `de`, `es`, `pt-BR`, `ja`); `{dir}` stays literal.
7. **Tests**:
   - `tests_external.rs`: named program runs with `{dir}` filled and `terminals` stays empty;
     empty setting → `terminals`, no program; invalid setting → nothing runs and the notice is
     set.
   - `tests.rs`: settings UI test (focus `terminal_input_for_test`, type, assert setting) modeled
     on `accent_hex_field_applies_complete_codes`.
   - Keep the existing empty-space `OpenTerminal` test green (it now exercises the default path).
8. **Changeset**:
   - `cargo xtask change minor "Open in Terminal can use your own terminal program (such as Pebrel); set it in Settings › Files" --zh-TW "..." --zh-CN "..."`.
9. **Verification** (see commands; use `--test-threads=1`, never pipe through `tail` — it masks
   exit codes; known env-only full-run failures may pre-exist, compare against the baseline).

## Validation Commands

- `cargo test -p arke-app terminal -- --test-threads=1`
- `cargo test -p arke-app settings::tests -- --test-threads=1`
- `cargo test -p arke-app external::tests -- --test-threads=1`
- `cargo test -p arke-app ui_text_comes_from_locales -- --test-threads=1`
- `cargo test -p arke-app ui_code_uses_theme_tokens -- --test-threads=1`
- `cargo test -p arke-app -- --test-threads=1`
- `cargo clippy -p arke-app --all-targets -- -D warnings`
- `cargo fmt --check`

## Risky Files & Rollback Points

- `crates/app/src/external.rs`: changing `Command::parse`/`placeholder` must not alter Copy/Preview
  behavior; the existing `external::tests` are the guard — run them before touching call sites.
- `crates/app/src/explorer_menu.rs`: the signature change touches two call sites; forgetting one
  fails to compile (safe), but passing the wrong context could read a stale setting — read it
  inside the method from `cx`.
- `crates/app/locales/app.yml`: a missing language fails `ui_text_comes_from_locales`; run it
  directly.
- `crates/app/src/workspace_settings.rs`: new field in `SettingsPage` must be initialized in the
  single constructor; compile-enforced.
- No fallback on custom failure is intentional; do not "fix" it during implementation without
  updating the PRD and the invalid-setting test.
