# Player integration execution plan

## Entry Gate

- [ ] Confirm final-plan approval, child 01's accepted route and child 02's approved runtime/loader contract.
- [ ] Re-read/update this design with actual surface ownership, geometry, synchronization and teardown rules; review material changes before activation.
- [ ] Load app media-host, quality and cross-layer guidance from curated manifests; inspect any other package's specs before edits there.

## Approved Remediation — 2026-12-08

The parent repair plan was reviewed and approved with an explicit request to begin repairs. Repair the existing implementation; this does not certify its rendering route or runtime. First isolate native subtitle picker lifetime to its session/request and bound/scroll the track menu, including keyboard access. Reset engine revisions per generation. Then preserve same-media pause/position/audio/subtitle intent and manual attachments across output-size reopen using engine-confirmed source identities, never old raw IDs. Historical near-EOF resume exclusion does not apply to an explicit same-session reposition. Always reach the final physical viewport resolution; the previous 25% threshold can leave UHD upscaled. Attachment success must correlate to the requested sidecar, not unrelated embedded-track count growth. Native and final-artifact revalidation remain mandatory.

## Ordered Work

1. Define typed track/selection/attachment commands and snapshots plus the app/host/runtime handshake; write protocol and state-ordering tests first.
2. Integrate stable libVLC behind the existing isolated host and accepted private loader. Preserve paused open, Ready/resume/Play, rate/volume semantics and bounded process supervision.
3. Connect the proved presentation route, including geometry/DPI/mode changes, generation retirement and output pacing. Do not redesign the renderer or broaden GPUI patches without review.
4. Implement deterministic adjacent-subtitle discovery, manual attachment and explicit-intent precedence; test missing/corrupt/late results and fixture encodings/styles.
5. Add localized/theme-consistent subtitle and audio controls to existing menus/overlay behavior. Preserve keyboard, focus, dragging/fade, portrait and fullscreen interaction.
6. Extend automated tests for engine-confirmed IDs, failure events, stale generations, off persistence, file picking and all existing preview contracts.
7. Run real fixture/native-window checks for local/UNC decoding, audible switching, rendered subtitles, close/switch/crash and retained UHD output. Handoff exact build/runtime identities and known failures to child 04.

## Validation

- `cargo fmt --all --check`
- `cargo test -p arke-app preview_video -- --test-threads=1`
- `cargo test -p arke-app video_host -- --test-threads=1`
- `cargo test -p arke-app -- --test-threads=1`
- `cargo test -p arke-core -- --test-threads=1` if the entry gate/shared core changes; avoid an unnecessary core edit otherwise.
- Check all supported locale catalogs and existing source/theme guards when introducing controls or errors.
- Exercise the actual native Arke window with isolated settings, `ARKE_NO_FOLDER_HANDLER=1`, `--no-resident` and permitted fixtures. Include control/menu overlap, picker cancellation, no tracks, one/multiple tracks, unsupported selection, fullscreen and rapid close/switch.
- Keep stdout/stderr logs and host stdin alive. Diagnose full-suite/environment failures against an unchanged same-environment baseline instead of dismissing them.

## Rollback and Exit

Track protocol, engine state and UI changes as one coherent contract; do not leave a half-wired alternate backend. Preserve unrelated work and user profiles. Failed rendering/runtime assumptions return to their gate with evidence rather than reducing approved behavior. No commit, push, release or policy change without separate authorization.
