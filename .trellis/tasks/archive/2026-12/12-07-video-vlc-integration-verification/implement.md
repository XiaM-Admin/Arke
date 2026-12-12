# Integrated verification execution plan

## Entry Gate

- [ ] Confirm parent approval and reviewed outputs from children 01–03, including exact route, runtime closure, license/source obligations and metric definitions.
- [ ] Prepare native x64/ARM64 reference systems, physical UHD60 display and validated observation tools. Mark unavailable resources pending rather than reducing acceptance.
- [ ] Pin source/build state, fixture hashes/provenance and measurement plan before execution.

## Approved Revalidation — 2026-12-08

The delivered result failed independent acceptance. Re-run against repaired binary hashes rather than inheriting old passes. The rendering fixture generator now fails on generation errors and validates true 641x481 geometry, VFR timestamp intervals, nonempty truncation, UHD portrait, SAR and rotation; it emits per-file hashes and observed stream metadata. Dedicated UHD flash/beep media supports subsequent A/V measurement but is not a measurement result. Fresh fixtures are under `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/remediation-fixtures-20261208-1/` with `fixture-manifest.json`. A detached unchanged HEAD worktree at `../remediation-baseline-7527778` under the same lab root is for full-suite comparison. Do not claim baseline or repaired native passes until their logs are reviewed.

The current native harness for this child is `remediation-native-20261208/host-audit-v4.py` (protocol 3 slot layout, real runtime identity handshake, 11 cases: FHD/UHD H.264+HEVC, portrait, odd, SAR, rotation, junk-sidecar TrackError, wrong protocol/manifest/version). Its results are host-level presentation evidence only; the exact shipped-binary matrix, physical UHD60, seek latency, 10-minute/100-cycle runs, A/V and offline lifecycle still have to run on the repaired binaries before any completion claim.

## Ordered Work

1. Run code-format and full applicable app/core/build-tool tests with isolated settings and log files. Investigate differences against an unchanged same-environment baseline when needed.
2. Build exact x64/ARM64 release-mode EXEs and setup packages; record hashes, runtime manifests, notices and compressed/extracted sizes. No version bump, commit, tag or publication is implied.
3. On clean offline native systems, run portable/setup first-use and all runtime extraction, concurrency, upgrade, failure rollback, explicit old-artifact restore and cleanup cases.
4. Run M01–M05 in standalone pinned VLC and the exact Arke builds; record picture/sound/seek/end, subtitle styles/encodings/fonts, engine-confirmed audio/subtitle selection and Quick Look native UI behavior.
5. Run the validated fullscreen UHD59.94/60 measurement with subtitles off/on; compare visible cadence, drop/freeze and A/V metrics on the same systems. Record startup/20-seek latency, mode changes and total first-use preparation separately.
6. Run at least 10 minutes steady playback plus 100 close/switch/reopen cycles and targeted host/runtime faults, observing UI responsiveness and sustained resource trends.
7. Assemble requirement-to-evidence results, explicitly classify failures/pending items and return defects to their owning child. Never change fixture hashes, thresholds or scope silently to turn a failure into a pass.
8. Re-run affected evidence after fixes using new artifact hashes; stale prototype evidence does not certify changed binaries. Complete the parent integration review only when required gates are satisfied.

## Validation Commands

- `cargo fmt --all --check`
- `cargo test -p arke-app -- --test-threads=1`
- `cargo test -p arke-core -- --test-threads=1`
- Run actual `xtask` unit targets and current license generation/check commands identified in child 02, without suppressing failures.
- `cargo xtask build stable --arch x64`
- `cargo xtask build stable --arch arm64`
- Native window/host and offline delivery harness commands must record isolated paths, runtime identities and tooling versions in their evidence; do not invent a preexisting GUI test CLI.

## Exit and Safety

No claim of UI success without using the real Arke window, no UHD60 claim from headless counts alone, and no native ARM64 claim from x64 emulation. Dispose only of this task's disposable profiles/processes after evidence capture. Ask separately before publishing, committing or modifying shared environments; final test completion is not release authorization.
