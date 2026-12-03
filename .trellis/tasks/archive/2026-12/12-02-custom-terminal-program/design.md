# Technical Design: Custom Terminal Program for Open in Terminal

## Architecture & Boundaries

Reuse the existing external-command machinery instead of inventing a second one:

1. **Template (`crates/app/src/external.rs`)**: extend the existing `Command` with `Use::Terminal`,
   a `{dir}` placeholder, and a launcher that starts the program via `Shell::run_program`.
2. **Setting (`crates/app/src/settings.rs`)**: `terminal_program: String`, default `""` — no
   migration (container `#[serde(default)]`).
3. **Dispatch (`crates/app/src/explorer_menu.rs`, `explorer_view.rs`, `workspace_sidebar.rs`)**:
   one shared launcher picks the custom program when set, else `Shell::open_terminal`.
4. **UI/locales (`crates/app/src/workspace_settings.rs`, `crates/app/locales/app.yml`)**: a
   command field on the Files page, mirroring the preview/copy fields.
5. **Tests**: `external.rs` unit tests, `settings::tests`, `tests_external.rs` GPUI tests,
   settings UI test.

No changes in `arke-core`, `arke-indexd`, `arke-remote`, or the shell host binaries; the Windows
default chain in `win.rs` is untouched.

## Template Extension (`external.rs`)

- `enum Use { Copy, Preview, Terminal }`.
- `Piece::Dir`; `Paths { dir: Option<&'a Path>, .. }`.
  - `Piece::is_path`: add `Dir` (drives the "append when absent" rule).
  - `Command::expand`: `Piece::Dir => push_quoted(&mut out, paths.dir)`.
  - `placeholder()`: `(Use::Terminal, "dir") => Piece::Dir`; `{sid}` stays shared; `{file}`/copy
    placeholders remain unknown for `Use::Terminal`.
  - Default-append in `parse_line`: `Use::Terminal => pieces.push(Piece::Dir)` (preceded by a
    space when the template has other text), mirroring `Preview`/`File`.
- Pipe refusal: `if usage != Use::Preview && starts_with_pipe(line)` returns the pipe error.
  Rename `TemplateError::PipeForCopy` → `TemplateError::PipeNotPreview` (message already says the
  pipe is preview-only); update its two unit-test references.
- New methods mirroring the preview ones:

```rust
pub(crate) fn terminal_args(&self, dir: &Path) -> Result<OsString, TemplateError> {
    self.expand(&Paths { dir: Some(dir), sid: self.sid(), ..Paths::default() })
}

fn start_terminal(&self, shell: &dyn Shell, dir: &Path) -> Result<(), ShellError> {
    let args = self.terminal_args(dir)?;
    shell.run_program(&self.program, &args)
}
```

- Shared launcher, used by both Explorer and the sidebar:

```rust
/// Opens `dir` in the user's terminal: the `terminal_program` setting when it is set (local
/// folders only), otherwise the shell's own default (Windows Terminal, then PowerShell).
/// Background thread.
pub(crate) fn open_terminal_at(
    shell: &dyn Shell,
    setting: &str,
    dir: &Path,
) -> Result<(), ShellError> {
    match Command::parse(setting, Use::Terminal) {
        None => shell.open_terminal(dir),
        Some(Ok(cmd)) if !arke_core::remote::is_remote(dir) => cmd.start_terminal(shell, dir),
        Some(Ok(_)) => shell.open_terminal(dir), // remote: the shell refuses as today
        Some(Err(err)) => Err(err.into()),
    }
}
```

- Behavior on failure: **no silent fallback** (unlike the preview setting, where Arke has its own
  Quick Look to open). An invalid template or a program that cannot start returns the error; the
  Explorer shows the existing `error.terminal_failed` notice, the sidebar logs it (as today).
  Rationale: the user deliberately replaced the default; silently opening wt/powershell would look
  like the setting was ignored.
- Module docs at the top of `external.rs` gain a short terminal paragraph.

## Setting (`settings.rs`)

- Field after `external_preview`:

```rust
/// "Open in Terminal" program: a command line with `{dir}` (`external.rs`). Empty: the shell's
/// default — Windows Terminal, then PowerShell.
pub(crate) terminal_program: String,
```

- Default: `String::new()` in `Settings::default` (next to `external_preview`).
- No migration: new key, container-level `#[serde(default)]` covers old files.

## Dispatch

**Explorer (`explorer_menu.rs`)**

- Change signature to `open_terminal(&self, targets: &[(PathBuf, bool)], cx: &mut Context<Self>)`.
- Resolve `dir` exactly as today (first selected folder, else current path).
- Read the setting on the UI thread:
  `SettingsStore::global(cx).read(cx).settings.terminal_program.clone()`.
- Spawn `"terminal"` thread → `crate::external::open_terminal_at(&*shell, &setting, &dir)`; on
  error send the existing `AppEvent::Notice(Err(t!("error.terminal_failed", error = e)))`.
- Callers: `C::OpenTerminal => self.open_terminal(&targets, cx)` (`explorer_menu.rs:2678`) and
  `self.open_terminal(&[], cx)` in `handle_empty_double_click` (`explorer_view.rs:2110`); both
  already have `cx`.

**Sidebar (`workspace_sidebar.rs`)**

- `SidebarAction::OpenTerminal(path)` arm: read `terminal_program` from `SettingsStore` before
  spawning, then call `crate::external::open_terminal_at`; keep the current log-only error handling.

## Settings UI (`workspace_settings.rs`) & locales (`app.yml`)

- `SettingsPage`: add `terminal_input: Entity<TextInput>`, `_terminal_input: Subscription`
  (next to `copy_input`/`preview_input`).
- `open_settings`: create the input with `TextInput::new(TERMINAL_PLACEHOLDER.to_owned(), cx).key_stop()`,
  `set_text(settings.terminal_program)`, subscribe with
  `this.on_command_input(input, event, |s| &mut s.terminal_program, window, cx)` — exactly the
  preview pattern; `on_command_input` already trims, saves live, and returns focus on Enter/Esc.
- Const next to the other placeholders: `const TERMINAL_PLACEHOLDER: &str = "program.exe {dir}";`
- Files page, immediately after the empty-double-click card (`1579-1623`), before `preview_card`:

```rust
card(
    Icon::Terminal,
    t!("settings.terminal_program"),
    Some(t!("settings.terminal_program_desc")),
    command_field((
        &page.terminal_input,
        page.terminal_input.focus_handle(cx).is_focused(window),
    )),
),
```

- Test accessor beside `accent_input_for_test`: `terminal_input_for_test()` returning the entity.
- Locale keys (all 7 languages; `{dir}` stays literal — `t!` interpolates `%{name}`, so plain
  braces pass through, as `settings.external_preview_desc` already relies on):
  - `settings.terminal_program` — en "Terminal program", zh-CN "终端程序", zh-TW "終端機程式",
    de "Terminalprogramm", es "Programa de terminal", pt-BR "Programa de terminal",
    ja "ターミナル プログラム".
  - `settings.terminal_program_desc` — e.g. en "For “Open in Terminal”; blank uses Windows
    Terminal, then PowerShell. {dir} is the folder" + translations in the same tone as the
    preview description.

## Tests

- `external.rs` unit tests (`mod tests`):
  - `{dir}` filled and quoted (`C:\a b` → `"C:\a b"`, `D:\` bare, trailing backslash dropped).
  - Template without a path placeholder appends `{dir}`; with `/start {dir}` keeps order.
  - `{file}` is unknown for `Use::Terminal`; unclosed/unopened braces still refused.
  - `pipe:\\.\pipe\x msg` refused with `PipeNotPreview` (and the copy test renamed).
- `settings::tests`: default empty (extend `settings_save_and_load`-style round-trip); export
  parse keeps the value.
- `tests_external.rs` (has `FakeShell`, settings helpers, `setup`):
  - `terminal_program_opens_the_named_program`: set `r#""C:\Tools\term.exe" /start {dir}"#` and
    `empty_double_click = OpenTerminal`; `double_click_empty`; wait for one `program_runs`; assert
    program/args and `terminals` empty.
  - Same test then clears the setting, double-clicks again: `terminals` gets the folder,
    `program_runs` unchanged.
  - Invalid template (`term.exe {bogus}`): nothing runs and the Explorer notice is set (assert on
    the field the existing `AppEvent::Notice` handling writes; check `Explorer::notice` or the
    event channel used by nearby tests).
- Settings UI (`tests.rs`, mirror `accent_hex_field_applies_complete_codes`): open Settings, get
  `terminal_input_for_test`, focus, type, assert `settings(cx).terminal_program`.
- Locales: run `ui_text_comes_from_locales`; the keys are used from `workspace_settings.rs`, so the
  used-set check is satisfied.

## Compatibility, Trade-offs & Risks

- `Shell::run_program` uses `raw_arg` (`win.rs:1462`), so the template text reaches the program
  exactly as `external.rs` builds it; no re-quoting. Console-shaped custom terminals may get the
  parent's console; GUI terminals (Pebrel) are unaffected — same constraint the preview program
  already lives with.
- Explorer `open_terminal` changing signature touches exactly two call sites; the sidebar keeps
  its own arm, but both go through `open_terminal_at`, so behavior stays identical.
- Remote paths keep today's `NotOnRemote` error; the custom program never sees remote paths.
- No fallback on custom failure is a deliberate difference from the preview setting (documented in
  the module docs and covered by the invalid-setting test).
- `ui_code_uses_theme_tokens`: the row reuses `card`/`command_field`, so no new color/pixel
  literals.
