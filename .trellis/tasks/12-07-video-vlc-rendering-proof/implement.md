# Rendering proof execution plan

## Remediation Entry — 2026-12-08

- [x] The user reviewed the repair plan and explicitly requested implementation. The prior delivery failed independent acceptance; the route is not accepted.
- [x] Read current task artifacts, worktree and native GUI safety guidance; preserve all pre-existing changes.
- [x] Correct production/probe FFI and single-owner cleanup, including stop while callbacks can still write. `video_host::production_vlc` tests: constructor fault stages 1..=13, close teardown through stop return and player release, both passing; probe rebuilt with void `video_set_callbacks` and always-valid planes.
- [x] Implement visible/storage geometry separation and actual leased slot ownership; cover reconfiguration and slow readers. CAS writer/reader leases, per-picture layout/generation, seek-epoch invalidation, bounded latest-frame wakeups; slow reader holds a slot across 18 publications.
- [x] Add regression tests that expose the original zero-frame/overlapping-buffer/cleanup failures; the production engine module is compiled and tested directly (`video_host::production_vlc`).
- [x] Build a new diagnostic executable without a version bump and replay both actual UHD failures with isolated profiles, stdin kept open and exit-code capture. Driver `remediation-native-20261208/host-audit-v3.py` (protocol 3 slot layout): all 8 cases as recorded in `evidence/remediation-20261208.md` §3 — H.264/HEVC UHD publish at 3840×2160, portrait/odd/SAR stage-fit correct, wrong protocol rejected, rotated display-matrix stream fails as a controlled "no picture" error (reproduced with the independent probe as a vmem/orientation engine gap).
- [x] Update contracts only with observed results: `media-hosts.md` now records the repaired geometry/lease/lifecycle/identity/subtitle/reopen/update invariants. Physical UHD60, native ARM64, final-frame timing and license closure remain explicit gates.
- [x] Rotation: the vmem "engine gap" was the trimmed payload missing `libtransform`/`librotate`; both payloads regenerated, rotated streams publish 720×1280 natively and via the independent probe. The 5 s no-picture error remains as a unit-tested safety net.
- [x] Adjacent runtime/player slices closed the coordination items: `libvlc.dll` SHA-256 + version handshake (wrong manifest/version rejected natively), retryable `prepare()`, no in-process user-DLL loading, sidecar confirmation reordered after embedded settlement plus user-command precedence, same-media re-open state (pause/attachments/off/by-name track restore, always-upgrade sizing, near-EOF explicit resume), and an update-apply host gate.

This remediation precedes the original proof work below. No old probe/presentation result certifies the repaired binary.

## Ordered Work

1. Acquire only the pinned/provenance-checked prototype runtime and permitted media needed for the proof. Record hashes, module set and fixture/hardware manifests. Do not modify license policies or system VLC settings.
2. Establish standalone VLC baseline and validate the final-presentation/A/V measurement method with known content. Fix a measurement plan before testing candidate paths.
3. Implement an isolated native-HWND experiment at the existing host/UI boundary. Exercise transparent aperture, z-order, clipping, focus/input, DPI, portrait, normal/theater/fullscreen and non-DComp cases.
4. Implement the bounded memory-callback control path, respecting alignment, asynchronous ownership and display timing. Measure actual transport/upload costs rather than only frame callbacks.
5. Run parent UHD/subtitle cases and lifecycle stress, including host fault, rapid reopen and close during preparation/opening. Record CPU/GPU/memory/handles and a 10-minute stability case alongside 120-second timing samples.
6. Compare the two routes and choose only a demonstrably passing candidate. Write the evidence and production handoff contract, update parent/child 03 designs, then review the material route decision before production integration.
7. If no route passes, stop at the proof gate with evidence and a bounded proposed next experiment/design. No silent 1080p/30 fallback, in-process decoder or VLC 4.x switch.

## Validation

- `cargo fmt --all --check`
- `cargo test -p arke-app video_host -- --test-threads=1`
- `cargo test -p arke-app preview_video -- --test-threads=1`
- Real native-window tests with isolated APPDATA/LOCALAPPDATA, `ARKE_NO_FOLDER_HANDLER=1` and `--no-resident`; use temporary fixtures, not the user's active preview window.
- Log stdout/stderr separately; keep host stdin open. Capture final-presentation traces, frame identities, A/V evidence and measured uncertainty.
- Test ordinary file-manager rendering when GPUI/composition code changes. Proof tests do not replace final full-suite and shipped-build checks.

## Rollback and Exit

Keep experiment edits isolated and reviewable without overwriting unrelated work. Remove only owned temporary resources after evidence capture; never reset the whole working tree. Child completion requires a passing route and reviewed handoff, not merely successful prototype compilation. Packaging remains child 02; full implementation remains child 03.
