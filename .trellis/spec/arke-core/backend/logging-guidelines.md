# Logging Guidelines

## 1. Scope

`arke-core` is a library: it logs through the `log` facade but never installs a logger. The binary crates (`arke-app`, `arke-indexd`) own the destination and level filter.

## 2. Levels

| Level | Use for |
| --- | --- |
| `error` | A user-visible operation failed and cannot continue (archive decode failed, folder handler registration failed). |
| `warn` | Degraded but recoverable: watch stopped, an item skipped, a cache record rejected, a fallback backend used. |
| `info` | Lifecycle facts worth having in a support log: service start/stop, index rebuild finished, settings migration applied. |
| `debug` | Decisions useful while diagnosing: generation superseded, cache admission result, archive backend chosen. |
| `trace` | High-frequency internals only; never enabled by default. |

Do not log per row or per file at `info`; a 100,000-item listing must stay quiet.

## 3. Message Style

- English, lowercase start, a complete short sentence; inline captures are preferred: `log::warn!("watch for {} stopped: {err}", path.display())`.
- Name the operation and the path/kind that failed; do not log a bare `"failed"`.
- Log once at the boundary that decides the outcome; do not log and re-throw at every layer.

## 4. Privacy

- Never log file contents, passwords, credentials, host keys, tokens or clipboard data.
- Paths are acceptable in the local log; the "Report a problem" path runs them through `arke_core::scrub` first, which hides the profile folder, account, computer and server names.
- `scrub.rs` is the only sanctioned way to prepare text for a report.

## 5. Tests

- No test installs a global logger or asserts on log output.
- A test that needs to observe behavior asserts on returned events/state, not on log lines.

## Reference Files

- `crates/core/src/scrub.rs` — the privacy scrubber.
- `crates/app/src/crashlog.rs` — the file logger that consumes these messages.
- `crates/indexd/src/logger.rs` — the service logger.
