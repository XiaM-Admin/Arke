# Error Handling

## 1. Scope

`arke-app` is the UI and Windows integration layer. Errors fall into two classes, and the class decides whether the user sees text.

## 2. Two Classes

| Class | Shape | Example |
| --- | --- | --- |
| User-facing | `thiserror` enum whose `Display` is a `rust_i18n::t!` key; shown in a toast/dialog | `BackupError` in `settings.rs` (`t!("backup.missing")`) |
| Log-only | `thiserror` enum with an English technical message; logged at the boundary, never shown | `FolderViewsError` in `folder_views.rs` (module comment: "logged, never shown") |

New code uses a typed enum per feature module, with `#[source]` on the underlying error. Do not add `Result<T, String>` for new fallible paths.

## 3. Patterns

- UI handlers never panic. A missing optional file (folder views, search history, video positions) degrades to defaults and logs at `warn`.
- `api.rs` (WM_COPYDATA / `--api`) must not touch GPUI and must reply with `{"v":1,"ok":false,...}` instead of panicking or blocking the window procedure.
- Background work reports failures as events (`IoEvent::ListFailed`, `FileOpFailure`) over `flume`; `handle_event` classifies them and shows the localized reason.
- File-operation failures use `arke_core::failure::FailReason` so a locked file reads the same whether it was recycled or deleted.
- Platform wrappers (`win_*`) return `io::Result`/`windows::core::Result`; the caller decides whether to show or log.
- `map_err` keeps the cause (`map_err(|e| ...)` with `{e}`), never `map_err(|_| ...)`.

## 4. User Text

- Every user-visible string is a key in `crates/app/locales/app.yml` with en, zh-CN and zh-TW entries.
- A technical message may stay English when it is only logged; anything shown in the UI is localized.
- Do not show raw Win32 codes or HRESULTs; map them to `FailReason`/`FailKind` first.

## 5. Common Mistakes

- Blocking the UI thread while formatting or retrying an error.
- Showing an English literal from a library error in a dialog.
- `unwrap()` on an optional state file, turning a harmless loss into a crash.
- Logging the same failure at every layer, so the support log repeats it ten times.

## Reference Files

- `crates/app/src/settings.rs` — `BackupError`, the user-facing pattern.
- `crates/app/src/folder_views.rs` — `FolderViewsError`, the log-only pattern.
- `crates/app/src/api.rs` — the no-GPUI reply contract.
- `crates/core/src/failure.rs` — `FailReason` mapping.
