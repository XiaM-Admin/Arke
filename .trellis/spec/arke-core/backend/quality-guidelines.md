# Quality Guidelines

## 1. Scope

These rules cover `arke-core` as a library: production code, public API and tests. They complement the workspace lints rather than restating them.

## 2. The Lint Contract

`Cargo.toml` (workspace `[workspace.lints]`) is the single source of truth:

- `clippy::pedantic` is on, with a short documented exception list.
- `todo`, `unimplemented`, `dbg_macro`, `print_stdout`, `print_stderr`, `missing_safety_doc`, `undocumented_unsafe_blocks`, `arc_with_non_send_sync` are `deny`.
- `unwrap_used`, `expect_used`, `unwrap_in_result`, `panic` are `warn` in production code.
- Test builds opt out via `#![cfg_attr(test, allow(..., reason = "a failing test should stop right there"))]` in `src/lib.rs`.

Run `cargo lint` (clippy with `-D warnings`), `cargo fmt --all`, and `cargo nextest run -p arke-core`. CI also runs `typos`, `cargo shear` and `cargo deny`.

## 3. Required Patterns

- Fallible production code returns `Result` with a typed error (`thiserror`), not `unwrap`/`expect`. `?` is preferred; `map_err` must keep the cause.
- Filesystem and shell work runs on a service thread. The UI thread guard is explicit: `fs::mark_ui_thread` and `FakeFs` panic when called on it.
- New modules start with `//!` explaining why they exist; public items carry doc comments (`missing_docs` is a warn).
- Tests use `FakeFs` or `tempfile::tempdir()`; never `%APPDATA%`, `%LOCALAPPDATA%` or a hand-named folder under `%TEMP%`.
- Concurrency primitives come from `parking_lot` (`Mutex`, `RwLock`, `Condvar`); `std::sync::Mutex`/`RwLock`/`Condvar` are a project rule violation.

## 4. Forbidden Patterns

- `std::sync::Mutex`, `RwLock`, `Condvar` (poisoning is unwanted; see `Cargo.toml` comment on `parking_lot`).
- Blocking I/O, sleeps, or Shell calls on the UI thread, including inside `Drop`.
- `todo!`, `dbg!`, `println!`/`eprintln!` in library code.
- `unsafe` without a `// SAFETY:` comment naming the invariant.
- Swallowing errors with `map_err(|_| ...)`; the cause is lost for logs and recovery.

## 5. Testing Requirements

- Every listing/cache/watch contract change gets a test in the module's `#[cfg(test)]` block or `src/tests` equivalent; the `FakeFs` supports delayed, hanging and manually fired watch events.
- Tests must not depend on wall-clock sleeps; drive `FakeFs` explicitly.
- A test that needs a real temp path uses `tempfile::tempdir()` (removed on drop, including on panic).

## 6. Review Checklist

- Does the change put I/O on the UI thread? (Reject.)
- Is a new error variant mapped to a `FailKind`/`FailReason` the UI can act on?
- Are public items documented and re-exported only when used by the app?
- Does the test isolate state (`FakeFs`/tempdir) and stay deterministic?
- `cargo lint` and `cargo nextest run -p arke-core` pass locally.

## Reference Files

- `Cargo.toml` — workspace lints and the `parking_lot` rationale.
- `crates/core/src/lib.rs` — the test allow block and crate layout.
- `crates/core/src/fake.rs` — the UI-thread guard in tests.
- `crates/core/src/fs.rs` — `mark_ui_thread` and the `Fs` boundary.
