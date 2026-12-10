# Directory Structure

## Overview

`arke-remote` implements remote locations behind `arke_core::Fs`: SFTP (russh), WebDAV (`roxmltree` + WinHTTP), and phones through WPD/MTP. Every call is blocking and must run on a background thread; the app never calls it from the UI thread.

## Layout

```text
crates/remote/
├── src/lib.rs        # public modules
├── src/routing.rs    # RoutingFs: remote URLs -> Remotes, everything else -> local Fs
├── src/hub.rs        # Remotes: connections, session passwords, download cache
├── src/sftp.rs       # SFTP transport (russh)
├── src/dav.rs        # WebDAV (PROPFIND, PUT/GET)
├── src/http.rs       # WinHTTP transport (cfg(windows))
├── src/wpd.rs        # Windows Portable Devices (cfg(windows))
├── src/mtp.rs        # MTP device model
├── src/creds.rs      # SecretStore (Windows Credential Manager)
├── src/known_hosts.rs
├── src/error.rs      # RemoteError and its user-facing text
├── src/testing*.rs   # in-process fakes for app tests
├── src/live_tests.rs # #[cfg(test)] against a real server
└── locales/remote.yml
```

## Module Organization

- **Dispatch**: `routing.rs` is the single `Fs` the app sees; it sends `RemoteUrl` paths to `hub.rs` and everything else to the local `Fs`.
- **Connection ownership**: `hub.rs` keeps one SFTP connection per server (reconnecting once if dropped), the passwords typed this session, and the download cache used by previews.
- **Transports**: `sftp.rs`, `dav.rs`/`http.rs`, `wpd.rs`/`mtp.rs` implement the protocol details; they do not know about UI state.
- **Auth**: `creds.rs` stores secrets; `known_hosts.rs` verifies host keys.
- **Errors**: `error.rs` defines `RemoteError`; user-visible text is localized in `locales/remote.yml`.

## Where New Code Goes

- A new transport implements `arke_core::fs::Fs` and is routed in `routing.rs`; it must not be called directly from `explorer_*`.
- New error cases go in `error.rs` with a `remote.*` key in `locales/remote.yml`; never an English literal in UI code.
- Connection pooling and caching changes stay in `hub.rs`.
- Remote folders are not watched; the app relists after its own writes and on F5 (`routing.rs`).
- Tests use `testing_*.rs` fakes. `live_tests.rs` runs only when explicitly requested, never in CI defaults.

## Naming Conventions

- One protocol or concern per file, `snake_case`; modules declared in `lib.rs` (no `mod.rs`).
- `RemoteResult<T>` for fallible operations; `RemoteError` for the taxonomy.
- Credentials never appear in logs, errors, or `Debug` output.

## Reference Files

- `crates/remote/src/hub.rs` — connection and cache ownership.
- `crates/remote/src/routing.rs` — the local/remote split.
- `crates/remote/src/error.rs` — the error taxonomy and localized text.
