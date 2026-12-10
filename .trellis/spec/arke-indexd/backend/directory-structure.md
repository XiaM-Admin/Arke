# Directory Structure

## Overview

`arke-indexd` is both a library (the pipe protocol and client the app links) and the optional Windows service binary. The service reads NTFS metadata directly (MFT and USN change journal) to keep a whole-computer name index; there is no database, ORM or on-disk schema.

## Layout

```text
crates/indexd/src/
├── lib.rs        # public: cli, client, proto, sec
├── main.rs       # service mode vs console mode
├── cli.rs        # command-line parsing
├── service.rs    # Service Control Manager glue (start, status, stop)
├── install.rs    # install/uninstall the service
├── server.rs     # named-pipe accept loop and request handling
├── proto.rs      # the wire messages shared with the app
├── client.rs     # app-side IPC client
├── mft.rs        # MFT scan
├── usn.rs        # USN journal reads
├── changes.rs    # apply journal changes to the index
├── power.rs      # sleep/resume handling
├── sec.rs        # pipe security (ACL)
└── logger.rs     # service file log
```

## Module Organization

- **Wire format**: `proto.rs` is the only definition of requests/replies; both the app and the service use it.
- **Process boundary**: only the service process calls `mft.rs`, `usn.rs`, `changes.rs`, `service.rs`; the app links `client.rs` and `proto.rs`.
- **Installation**: all service and registry changes go through `install.rs`, triggered only by the user's opt-in in Settings.
- **Security**: `sec.rs` owns the pipe ACL; `cli.rs` owns argument validation.
- **Logging**: `logger.rs` writes to the install folder; console mode writes to stderr.

## Where New Code Goes

- A new request/reply goes in `proto.rs` and `server.rs`; the app side goes in `client.rs`.
- Index maintenance belongs in `changes.rs`; MFT parsing stays in `mft.rs`, USN parsing in `usn.rs`.
- Service lifecycle changes stay in `service.rs`; never block the SCM status thread.
- Do not add a database for the index: the in-memory index is rebuilt from MFT and USN, and that is the design.

## Naming Conventions

- One concern per file, `snake_case`, modules declared in `lib.rs` (no `mod.rs`).
- Private modules are not re-exported; the app only sees `cli`, `client`, `proto`, `sec`.
- Windows service API calls stay out of the library's public surface.

## Reference Files

- `crates/indexd/src/main.rs` — the two run modes.
- `crates/indexd/src/service.rs` — SCM status transitions.
- `crates/indexd/src/client.rs` — how the app connects and retries.
