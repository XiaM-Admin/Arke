# Runtime delivery execution plan

## Entry and Gates

- [ ] Obtain parent final-plan approval and activate this child only for its ready scope.
- [ ] Audit pinned x64/ARM64 inputs; use child 01's reviewed route before sealing the module closure.
- [ ] Resolve exact native compliance/replacement obligations. Get explicit approval before any required license-policy exception or materially expanded packaging design.

## Approved Remediation Entry — 2026-12-08

The user approved the parent repair plan and requested implementation. Preserve the original gates; current payload license declarations are not accepted. Repair normalized archive/manifest paths, duplicate/case/ancestor collisions, exact inventory and validate-before-publish first. Coordinate the next owned `Prepared`/lease interface with the host owner before editing host consumers. Re-run failed same-process preparation, active-cache corruption, simultaneous child startup, interrupted staging and lease/GC races. The former serial `.output()` loop is not concurrency evidence. Native component policy exceptions and final sealing still require the original compliance gate.

## Ordered Work

1. Record verified upstream versions/hashes, architecture and source/license inventory; determine required output/codec/audio/subtitle/font dependencies with fixture evidence.
2. Specify and implement deterministic payload preparation in `xtask` and embedding in each architecture's EXE. Keep existing asset names/signatures and fail on missing/unverified build inputs.
3. Implement manifest validation, restricted per-user owned paths, transaction locking/staging/publication, reuse validation and cancellation on background workers. Add adversarial archive/path tests at the extraction boundary.
4. Implement absolute/private DLL and plugin loading plus app/host/protocol/architecture/manifest handshake; keep native decoders in the host only.
5. Add leases and bounded inactive-cache cleanup; coordinate update replacement with host launch and preserve rollback semantics. Review `update.rs`, `video_host.rs`, the current build path and installer together.
6. Integrate audited notices/source materials and measured payload sizes without weakening existing Rust/native checks. Make only necessary installer changes; no CI/CD modifications are included.
7. Build both architectures and run clean offline portable/setup, pre-runtime upgrade, A-to-B upgrade, replacement failure, explicit A restore, interrupted extraction/concurrency and uninstall checks.
8. Publish the reviewed runtime/loader/update contract and artifact hashes to child 03/04 planning context; keep missing hardware or audit evidence as blockers.

## Validation

- `cargo fmt --all --check`
- Target new runtime/manifest/extraction and updater tests after identifying their exact names in the implementation; run `cargo test -p arke-app -- --test-threads=1` before delivery handoff.
- Inspect `tools/xtask/Cargo.toml` for the actual package/test target and run its unit tests; do not invent CLI subcommands.
- `cargo xtask build stable --arch x64`
- `cargo xtask build stable --arch arm64`
- Current license/notices generation and checks must pass with approved scoped changes, if any. Capture native inventory separately from Rust-only generated output.
- Use disposable accounts/VMs and isolated APPDATA/LOCALAPPDATA for install/update/uninstall tests. Do not replace the user's running Arke or mutate system VLC settings.

## Rollback and Exit

Keep original signed test artifacts and fixture profiles for explicit offline restore. Discard only owned invalid staging; never delete an active lease or unrelated profile tree. Failed packaging/compliance returns to this gate rather than expanding allowlists. No tag, push, release, dependency-policy bypass or unrequested signing configuration change is allowed.
