# Custom terminal program for Open in Terminal

## Goal

Let users choose which terminal the "Open in Terminal" action launches, instead of the hardcoded
Windows Terminal → PowerShell chain. A new Settings › Files field (`terminal_program`) takes a
command line; its `{dir}` placeholder receives the folder to open. Empty keeps today's behavior.

Motivating case: opening the folder in Pebrel (`"C:\Users\...\Programs\Pebrel\pebrel.exe" {dir}`),
verified locally — with the Pebrel runtime running, `pebrel.exe <dir>` opens a new Pebrel window
whose pane cwd is `<dir>`; with no instance, it starts one at that directory.

## Confirmed Facts

- The action is hardcoded on Windows: `WinShell::open_terminal` tries `wt.exe -d <dir>`, then
  `powershell.exe -NoExit` with cwd (`crates/app/src/win.rs:1410-1434`).
- One entry point feeds the empty-space double-click action and the explorer context menu:
  `Explorer::open_terminal(&[(PathBuf, bool)])` (`crates/app/src/explorer_menu.rs:3158`), called
  from `C::OpenTerminal` (`explorer_menu.rs:2678`) and `handle_empty_double_click`
  (`explorer_view.rs:2110`).
- The workspace sidebar's context menu calls `Shell::open_terminal` directly
  (`workspace_sidebar.rs:3926-3933`).
- The external preview/copy settings already implement a generic command-line template
  (`crates/app/src/external.rs`): quoted program, argument template with `{file}`/`{op}`/`{sources}`/
  `{list}`/`{dest}`/`{sid}`, braces escaping, direct `CreateProcess` launch through
  `Shell::run_program`, and a named-pipe form that only the preview setting may use.
- `FakeShell` already records `open_terminal` (`terminals`) and `run_program` (`program_runs`)
  calls off the UI thread (`crates/app/src/tests.rs:1097-1119`).
- The Settings page has a proven single-line command-field pattern for the copy/preview programs
  (`SettingsPage.copy_input`/`preview_input`, `on_command_input`, `command_field` in
  `workspace_settings.rs`).
- The Files page renders the empty-double-click dropdown at `workspace_settings.rs:1579-1623`,
  immediately followed by `preview_card` (`1624`).
- `ui_text_comes_from_locales` requires every `t!("...")` key in all 7 languages (`en`, `zh-TW`,
  `zh-CN`, `ja`, `de`, `es`, `pt-BR`); raw CJK literals are banned in app/core sources.
- Settings JSON is container-`#[serde(default)]`; a new `String` field needs no migration
  (`.trellis/spec/arke-app/backend/settings-json.md`, "Base" case).

## Requirements

- **R1 — Setting**:
  - Add `Settings.terminal_program: String` (default empty). Empty = built-in default (Windows
    Terminal, then PowerShell).
  - Round-trips through `settings.json` and export/import like the other external-tool fields.
- **R2 — Template**:
  - The value is a command line in the `external.rs` sense: program (quoted or up to `.exe`/first
    space), then arguments. Placeholder `{dir}` = the folder to open, quoted like other paths;
    `{sid}` stays available; `{{`/`}}` escape braces.
  - A template without a path placeholder gets `{dir}` appended (with a leading space).
  - `{file}`, `{op}`, `{sources}`, `{list}`, `{dest}` are unknown placeholders for this setting; the
    named-pipe form is refused (preview only), as the copy setting already is.
  - The program is started directly (`Shell::run_program`), never through a shell.
- **R3 — Dispatch**:
  - All three "Open in Terminal" entry points honor the setting: the empty-space double-click
    `OpenTerminal` action, the explorer context menu item, and the sidebar context menu item.
  - Local folders only: a remote path (SFTP/WebDAV) keeps today's behavior (the shell refuses it).
  - The setting is read when the action runs (no restart); parsing and launching stay off the UI
    thread.
  - A setting that is invalid or whose program fails to start surfaces the existing
    `error.terminal_failed` notice (Explorer) and does not silently open the default terminal.
- **R4 — Settings UI & localization**:
  - Settings › Files: a new row "Terminal program" with a one-line command field, placed after the
    empty-space double-click dropdown; typing saves the setting; Enter/Esc leaves the field.
  - All 7 languages in `crates/app/locales/app.yml`; Settings search finds the row via its
    title/description.
- **R5 — Tests**:
  - `external.rs` unit tests for the terminal template: `{dir}` fill/quoting, default append,
    braces, unknown `{file}`, pipe refused.
  - `settings::tests`: default empty; round-trip load/save and export.
  - GPUI tests: with the setting set, the double-click action starts the named program with the
    folder and does not call the shell's default terminal; empty setting keeps the default;
    invalid setting starts nothing and shows the error notice.
  - Settings UI test: the field updates `terminal_program` when typed into.

## Acceptance Criteria

- [ ] `Settings.terminal_program` exists, defaults to `""`, and survives save → load and
      export → import unchanged.
- [ ] `Command::parse(line, Use::Terminal)` fills `{dir}`, appends it when absent, refuses unknown
      placeholders and the pipe form, and quotes paths exactly like the preview/copy settings.
- [ ] Double-clicking empty space with the `OpenTerminal` action and `terminal_program` set starts
      that program with the current folder (verified with `FakeShell.program_runs`), and
      `FakeShell.terminals` stays empty.
- [ ] The explorer context menu "Open in Terminal" and the sidebar "Open in Terminal" use the same
      path.
- [ ] Empty setting: `FakeShell.terminals` receives the folder and `program_runs` stays empty.
- [ ] Invalid setting: neither runs; an `error.terminal_failed` notice appears.
- [ ] Settings › Files shows the field, pre-filled with the current value; typing updates the
      setting; all 7 locales pass `ui_text_comes_from_locales`; theme-token test stays green.
- [ ] `cargo test -p arke-app` (full suite, `--test-threads=1`), clippy with `-D warnings`, and
      `cargo fmt --check` pass.

## Out of Scope

- Custom terminal for the path bar's typed commands (`Shell::run_in`) or for remote sessions.
- A named-pipe/IPC form for the terminal setting.
- Per-folder or per-drive terminal overrides.
- Changing the built-in default terminal chain (wt → PowerShell).
