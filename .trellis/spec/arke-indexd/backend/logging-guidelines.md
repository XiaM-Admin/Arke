# Logging Guidelines

## 1. Scope

`arke-indexd` owns its logger (`logger.rs`): the service writes to a file in the install folder (admin-only, so it cannot be swapped for a link); console mode writes to stderr.

## 2. Levels

- The file logger accepts `<= Info`; `debug`/`trace` are effectively dropped in service mode.
- `error`: the service cannot index the volume, or the service is about to stop unexpectedly.
- `warn`: a client request failed, a journal read hit a wrapped region, a reconnect was needed.
- `info`: install/uninstall, service start/stop, rebuild start/finish with counts and elapsed time.

## 3. Content

- English, one line per event; prefix is the timestamp and level (no JSON).
- Log counts and durations for rebuilds; do not log every file.
- Never log file names, paths, user names or contents from the indexed volume; the service exists to avoid exposing user data.
- No credentials, no pipe security descriptors, no raw MFT records.

## 4. Reference Files

- `crates/indexd/src/logger.rs` — destination, level filter and line format.
- `crates/indexd/src/service.rs` — service lifecycle logging.
- `crates/indexd/src/server.rs` — per-request failure logging.
