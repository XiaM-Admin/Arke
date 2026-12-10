# Quality Guidelines

## 1. Scope

`arke-indexd` is the optional NTFS index service: a long-running process plus the client library the app links. These rules cover durability, isolation and test safety.

## 2. Required Patterns

- The service loop is total: a failed request, a disconnected client or a transient MFT read error logs and continues. No `unwrap`/`expect` after service start (`src/server.rs`, `src/service.rs`).
- Index rebuilds are bounded and cancellable: a stop request must interrupt a scan without leaving the service in a half-running state.
- All Windows service/registry changes go through `install.rs` and only on the user's explicit opt-in.
- The library surface stays small: `cli`, `client`, `proto`, `sec`. `mft`, `usn`, `server`, `service`, `install` stay private.
- Log through `logger.rs`; console mode may use stderr, service mode never writes to a console.

## 3. Forbidden Patterns

- Installing or removing the real service from a test.
- Touching a real volume's `$MFT`/USN journal in a test without a temp fixture.
- Blocking the SCM status thread with index work.
- Storing credentials or user file names in logs.

## 4. Testing Requirements

- Use `tempfile` for any on-disk state; the console-mode path is the testable entry.
- Unit-test `proto.rs` round trips and `changes.rs` merge rules without a real service.
- A test that needs an elevated operation reports it as skipped, never as passed.

## 5. Review Checklist

- `cargo lint` and `cargo nextest run -p arke-indexd` pass.
- A new request has a matching reply and a client decoder.
- The service can be stopped during a scan.
- No new public module without a reason.

## Reference Files

- `crates/indexd/src/server.rs` — the service loop.
- `crates/indexd/src/install.rs` — install/uninstall boundary.
- `crates/indexd/src/lib.rs` — the public module list.
