# Error Handling

## 1. Scope

`arke-remote` turns transport failures (russh, WinHTTP, WPD) into one taxonomy the UI can act on. The taxonomy lives in `src/error.rs`.

## 2. The Taxonomy

`RemoteError` (`thiserror`) variants carry what the user must do:

- `NoSuchHost`, `Unreachable`, `Timeout`, `Lost` — network-level; retry is meaningful.
- `NeedsLogin`, `LoginFailed` — credentials; the UI opens the login dialog.
- `HostKeyUnknown` / `HostKeyChanged` — host-key decisions; the first must be confirmed, the second is a hard stop.
- `Insecure`, `Certificate`, `BadKey` — security configuration; do not silently fall back to plaintext.
- `NotFound`, permission and protocol variants — the specific remote location refused the operation.

`RemoteResult<T>` is the crate's result alias.

## 3. Patterns

- Map every transport error into a variant; do not pass `russh`/WinHTTP error types across the crate boundary.
- `Display` comes from `rust_i18n::t!("remote.*")` with entries in `locales/remote.yml`; no English literal reaches a dialog.
- Preserve the cause with `#[source]` only when it is useful for the log; user text never includes raw OS/protocol errors.
- `RoutingFs` returns local `io::Error` unchanged for local paths and `RemoteError` for remote URLs.
- Authentication failure is not "offline": classify it so the UI offers login, not retry.
- Never include a password, key material or full URL with credentials in an error or its `Debug`.

## 4. Common Mistakes

- Treating a dropped SFTP connection as an empty folder.
- Retrying a `HostKeyChanged` error (that is the attack signal).
- Surfacing `russh`/WinHTTP English text directly.
- Swallowing a decode error and returning a partial listing as complete.

## Reference Files

- `crates/remote/src/error.rs` — the enum and localized `Display`.
- `crates/remote/locales/remote.yml` — the `remote.*` texts.
- `crates/remote/src/hub.rs` — where transport failures are mapped.
