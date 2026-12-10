# Error Handling

## 1. Scope

`arke-indexd` runs as a Windows service and also exposes a library client. Failures must never take the service down, and every client request must get a typed reply.

## 2. Error Types

- Installation and SCM glue return `std::io::Error` (or a small `thiserror` wrapper) and report state through `SetServiceStatus`.
- Server-side failures are encoded in `proto.rs` replies (`{ ok: false, error: ... }` shape); the client decodes them into typed errors.
- The service loop catches per-request failures, logs them, and continues accepting connections.

## 3. Patterns

- No `unwrap`/`expect` in the service loop or in any code that runs after the service starts.
- A malformed request is answered with an error reply, not a panic and not a dropped pipe.
- MFT/USN read failures distinguish "access denied", "volume gone" and "journal wrapped"; the client decides whether to rebuild.
- `main` maps console-mode errors to a non-zero exit; service mode reports failure through the SCM status and stops cleanly.
- Log the failure once at the boundary where it is handled; keep the original `io::Error`/HRESULT as the source.

## 4. Common Mistakes

- Letting a failed client connection terminate the accept loop.
- Sending an English OS error string to the app instead of a stable error code.
- Returning `Ok` after a partial index rebuild that the client will treat as complete.

## Reference Files

- `crates/indexd/src/server.rs` — per-request handling and the accept loop.
- `crates/indexd/src/proto.rs` — reply shape and error codes.
- `crates/indexd/src/client.rs` — decoding replies into typed errors.
- `crates/indexd/src/service.rs` — SCM status transitions.
