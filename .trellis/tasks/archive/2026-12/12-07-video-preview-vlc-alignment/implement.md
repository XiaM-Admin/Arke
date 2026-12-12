# VLC alignment execution plan

## Approval and Entry

- [ ] Present the final planning summary, including subtitle defaults, proposed thresholds and unresolved technical gates; obtain approval in a subsequent user message.
- [ ] Confirm all five task records remain planning until that approval. The missing session task pointer is not permission to create a duplicate task or start the parent.
- [ ] Re-read the user-edited PRD/design/plan, curated contexts and current worktree before execution. Do not overwrite unrelated work.
- [ ] Activate `../12-07-video-vlc-rendering-proof` only after approval. No production renderer, license exception or release is preapproved.

## Ordered Delivery

1. **Rendering proof — child 01.** Verify prototype input provenance, fixture identities and reference hardware. Measure native HWND composition and memory-output control paths in isolated host/UI experiments. Exercise input, overlays, DPI, mode changes, failure/teardown and real UHD cadence. Record one accepted route or an explicit unresolved outcome; review the production route before child 03. If a custom vout/GPUI bridge is necessary, revise the design rather than dispatching an unbounded renderer project.
2. **Runtime delivery — child 02.** Audit pinned x64/ARM64 components; this evidence work can overlap child 01. After route selection, finalize plugin/dependency closure and any narrowly scoped license proposals. Implement deterministic build inputs, embedded payload, secure extraction/reuse, leases, updater coordination and notices only after those gates. Verify standalone EXE, setup, updates and explicit rollback offline.
3. **Player integration — child 03.** Apply accepted output and runtime contracts to the isolated player, typed state/commands, subtitle/audio controls and existing interaction. Maintain current prefs/resume and generation guards. Test native decoding and UI as well as fake-shell contracts.
4. **Integrated verification — child 04.** Build exact distributables for both architectures. Run all PRD matrix cases, final-presentation measurements, long-run/fault cycles and clean-machine offline install/update/rollback checks. Missing hardware/tooling is a pending gate, not a test pass.
5. **Parent integration review.** Map evidence to R1–R6/AC1–AC6, including runtime inventory, size deltas and any approved design/policy changes. No child prototype alone completes the parent.

## Gates and Artifact Handoffs

| Gate | Required evidence | Blocks |
| --- | --- | --- |
| G0 | Fresh approval of the final planning summary | Any activation/implementation |
| G1 | Child 01 route decision with valid displayed-output/UI/lifecycle proof and explicit x64/ARM64 status | Production output design and child 03 |
| G2 | Exact native closure, notices/source/replacement obligations, approved scoped policy changes if needed | Production payload sealing/distribution |
| G3 | Versioned protocol/runtime identity and offline extraction/update lifecycle tests | Child 03 integrated runtime use and child 04 |
| G4 | Exact shipped-build matrix, both architectures, physical 4K display evidence | Claiming complete VLC alignment |

Each child has its own PRD/design/plan and implement/check manifests. Parent/child links do not enforce dependencies; check these gates manually at activation. Keep prototype results, fixture manifests and acceptance reports in the owning child's research/evidence area when produced, with file hashes and tool versions. Do not prefill result files with imagined passes.

## Validation Commands After Implementation

- `cargo fmt --all --check`
- `cargo test -p arke-app preview_video -- --test-threads=1`
- `cargo test -p arke-app video_host -- --test-threads=1`
- `cargo test -p arke-app -- --test-threads=1`
- `cargo test -p arke-core -- --test-threads=1` if classification or shared contracts change; include it in final integration checks.
- Inspect `tools/xtask/Cargo.toml` and the current CLI before selecting its targeted unit tests; do not assume a `package` command or app `--lib` target.
- `cargo xtask build stable --arch x64` and `cargo xtask build stable --arch arm64` after runtime/license gates; do not bump, tag, commit, publish or modify CI as a side effect.
- Validate each task's curated paths with `python -X utf8 ./.trellis/scripts/task.py validate <task-dir>` before activation. This validates planning context, not product correctness.

Capture native-test stdout/stderr to files, keep host stdin open during playback, and use isolated settings/temp media. Compare environment-dependent full-suite failures with an unchanged baseline in the same environment; never conceal failures as known without evidence. Do not run destructive cleanup against the user's profiles or current app instance.

## Risky Boundaries and Rollback Points

- GPUI composition/renderer patches: isolate and review before merging into ordinary window rendering; test nonvideo UI and non-DComp behavior.
- `video_host.rs`/`shell.rs`: protocol, process teardown and asynchronous ownership must change together; reject mismatches instead of compatibility guessing.
- `update.rs`, installer and `xtask`: retain signed single-EXE asset semantics; test interrupted swaps, old-main/new-host and offline recovery before packaging acceptance.
- Native license policy: stop for component-specific approval if current constraints cannot be met; do not broaden GPL/LGPL allowlists automatically.
- Extraction and GC: only remove verified owned staging/cache paths without active leases; retain evidence for failed transactions.
- An unsuccessful proof returns to planning with evidence. Never roll back user edits, lower 4K60 scope, suppress controls or select VLC 4.x silently.

## Approved Remediation — 2026-12-08

The user reviewed the failure report, the six-part repair plan and the subsequent ABI/slot-ownership/timestamp corrections, then explicitly requested implementation ("开始修复"). Reuse this task tree; do not create duplicate tasks. The earlier delivery is not accepted. Its vmem route is a candidate under repair, not a demonstrated UHD60 production route. This approval permits the bounded repairs below, not license-policy exceptions, CI/CD changes, commits, tags, publication or an unreviewed custom GPU renderer.

| Owner | Required repair | Regression gate |
| --- | --- | --- |
| Rendering proof | Correct every 3.0.24 FFI signature in production and probe; single native-resource ownership; callback-safe stop; separate visible geometry from padded storage; atomically leased slots with immutable per-picture layout | Constructor fault cleanup, both UHD zero-frame cases, portrait/odd/SAR/rotation, slow reader, close during lock/seek/reconfiguration, valid process exit |
| Runtime delivery | Retryable prepare and per-load revalidation; validate before atomic publication; normalized exact inventory; reparse-safe owned paths; OS-held leases and synchronized GC; private loader; build/protocol/arch/layout/runtime identity; update quiescence; fail-closed distributable inputs | Real concurrent startup, interruption/corruption/extras/path collisions, same-process retry, active-cache protection, mixed-version rejection, update failure/recovery |
| Player integration | Preserve complete same-media state across reopen; generation-scoped track revisions and request identities; subtitle attachment confirmation not total-count growth; picker focus/session guards; bounded scrollable menus; exact final viewport resolution | Paused/fullscreen, Off/reopen, manual subtitle/reopen, near-EOF reopen, stale picker result, embedded tracks plus invalid sidecar, long track menus |
| Integration verification | Correct invalid fixtures and probe ABI/measurement; bind evidence to exact final binaries; baseline-compare full-suite failures; native interaction, offline lifecycle and final-presentation tests | No decoder-count/PresentMon-only UHD60 claim, no queried playback position called frame PTS, no zero-test success, no stale artifact evidence |

Start with rendering memory safety/layout. Runtime preparation and compliance evidence may proceed independently with exclusive file ownership. Integrate protocol/update/UI changes after their interfaces are reviewed. Each repair needs a regression that detects the original failure and an observed passing result after repair; test doubles do not certify native decoder behavior.

Independent acceptance evidence is under `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/acceptance-native-20261208-1/`: `host-audit-results.json` (H.264/HEVC full-stage shared seq=0 and close access violation; wrong runtime identities accepted), `host-subtitle-audit-results.json` (invalid sidecar error swallowed), and `steady-cycles-v2/` (FHD ten-minute/basic 100 same-file reopen liveness only). The tested old EXE SHA256 is `574a9fb07e4b46383f0d4b7499a97ba74c1ec0e34e4f835a8612ee3b29294d68`; changed binaries require new evidence.

License inventory/source obligations, native ARM64, physical UHD60 and any other unexecuted gate remain pending. Do not weaken the original media matrix, 3-second warm-up/120-second interval, <=1% drops, <=80 ms A/V drift, <=100 ms unexplained freeze, local/UNC 5/8-second opening or 20-seek p95 <=1.5-second thresholds. If repaired vmem fails the complete presentation gate, return to the planned HWND candidate proof; no silent downscale or assumed fallback success.

## Current Status

Remediation approved and in progress. Existing implementation and evidence are retained for diagnosis; all completion claims remain subject to independent revalidation.
