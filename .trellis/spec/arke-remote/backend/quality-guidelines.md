# Quality Guidelines

## 1. Scope

`arke-remote` performs blocking network I/O behind `arke_core::Fs`. Correctness here means: no UI blocking, bounded timeouts, one connection per server, and secrets that never leak.

## 2. Required Patterns

- Every public operation is blocking and documented as such; only background threads call it. The app's `RoutingFs` is not used from the UI thread.
- Every connect and request has a timeout (`Timeout` variant); no unbounded wait.
- `hub.rs` keeps one SFTP connection per server, reconnects once if dropped, and owns the session password cache and preview download cache.
- Credentials go through `creds.rs` (`SecretStore`, Windows Credential Manager); never persist plaintext, never put a password in `Debug`.
- Host keys are checked in `known_hosts.rs`; a changed key is an error, not a prompt defaulting to accept.
- Remote folders are not watched; the app relists after writes and on F5 (`routing.rs`).

## 3. Forbidden Patterns

- Network calls in a UI-side module or inside `Drop`.
- `unwrap`/`expect` on a network reply.
- Logging or displaying passwords, private keys, or full URLs containing credentials.
- Sharing one `Remotes` connection across threads without the hub's lock discipline.

## 4. Testing Requirements

- Use `testing.rs`, `testing_dav.rs`, `testing_mtp.rs` fakes for unit and app tests.
- `live_tests.rs` runs only when explicitly requested and against a disposable server; never in CI defaults.
- Every timeout/retry path gets a test that proves the failure is classified, not silently swallowed.
- `tempfile` for any cache files; never the real profile.

## 5. Review Checklist

- `cargo lint` and `cargo nextest run -p arke-remote` pass.
- A new transport has timeout + error mapping + a fake.
- No secret in logs, errors, or `Debug`.
- `RoutingFs` still routes local paths to the local `Fs`.

## Reference Files

- `crates/remote/src/hub.rs` — connection ownership and caches.
- `crates/remote/src/creds.rs` — `SecretStore`.
- `crates/remote/src/known_hosts.rs` — host-key checks.
- `crates/remote/src/testing.rs` — the in-process fake.
