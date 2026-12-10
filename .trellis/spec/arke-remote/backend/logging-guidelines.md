# Logging Guidelines

## 1. Scope

`arke-remote` is a library: it uses the `log` facade and never installs a logger. The app's `crashlog` receives these records.

## 2. Levels

- `warn`: connection dropped and will be retried, host key changed, authentication rejected, decode fell back.
- `info`: a server connected for the first time in a session, a download cache evicted.
- `debug`: protocol request/response shapes (method, status, durations), reconnect decisions.

Do not log every listing or every PROPFIND at `info`; a folder of 10,000 entries must stay quiet.

## 3. Privacy

- Never log passwords, private keys, host keys, tokens or full URLs containing credentials.
- Host names and user names are acceptable only at `debug`; the support log scrubs them later via `arke_core::scrub`.
- Error text shown to the user comes from `locales/remote.yml`, not from a log line.

## 4. Style

- English, lowercase sentence, inline captures: `log::warn!("sftp connection to {host} lost: {err}")`.
- Log at the hub boundary where the decision is made; transport modules log at `debug` only.

## Reference Files

- `crates/remote/src/hub.rs` — connection lifecycle logging.
- `crates/remote/src/sftp.rs`, `dav.rs` — protocol-level `debug` records.
