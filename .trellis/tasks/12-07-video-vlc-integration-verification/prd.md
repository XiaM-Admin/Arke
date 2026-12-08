# Verify VLC playback performance and distribution

## Goal and Parent Contract

Verify exact distributable x64 and ARM64 builds against the [parent PRD](../12-07-video-preview-vlc-alignment/prd.md), covering AC1–AC6 rather than only unit tests or a rendering prototype. Evidence must establish actual local playback, subtitle/audio interaction, UHD60 presentation and offline delivery lifecycle.

## Dependencies and Entry

Requires child 01's reviewed measurement/output contract, child 02's sealed approved runtime inventory and child 03's integrated player. Keep planning until those gates and parent approval are satisfied. A debug/prototype result cannot certify a release-mode EXE with a different plugin closure.

## Requirements

- IV1: Freeze tested application/runtime/artifact identities, fixture hashes/provenance, hardware/OS/drivers/display and measurement tools. Preserve separate x64/ARM64 and portable/setup results.
- IV2: Execute parent M01–M05 and subtitle/audio/Quick Look acceptance, including real audible/visible results and explicit nonfatal error expectations.
- IV3: Verify final physical UHD59.94/60 presentation against the approved quantitative contract, compare standalone VLC 3.0.24 on identical hardware/files and distinguish source/display pacing from decoder counters.
- IV4: Exercise crash/hang/close/switch, update/host version mismatch, preparation failure, repeated lifecycle and long-run resource behavior without affecting the user's app/settings.
- IV5: Verify clean offline portable/setup first use, pre-runtime upgrade, version upgrade, replacement failure, explicit old-artifact restore, concurrency and uninstall/cache boundaries.
- IV6: Report pass/fail/pending separately, link evidence to parent requirements and leave missing hardware or unresolved license/runtime issues visible. Never redefine the fixture/threshold after a failure without review.

## Acceptance

- [ ] Every parent acceptance criterion has traceable evidence for applicable architectures and packaging forms; no required pending result remains when claiming full completion.
- [ ] Correct final resolution/cadence, drops/freezes, A/V drift, startup/seek latency and resource stability pass the approved thresholds with subtitles on/off and controls/mode changes exercised.
- [ ] Automated app/core tests and actual native-window checks pass, or baseline-proven unrelated failures are explicitly classified. Build success and mocks are not video-feature acceptance.
- [ ] Fault cycles leave no orphan host/window/audio, blocked UI or sustained resource growth; offline extraction/update/restore tests show coherent runtime identity.
- [ ] Final inventory/notices/source obligations and actual compressed/extracted sizes match the tested payloads; exact artifact hashes accompany the report.
- [ ] The parent integration review records the completed matrix and remaining limitations. Release publication is a separate authorization, not an implicit result of passing tests.

## Non-goals

Adding new features, silently relaxing requirements, substituting emulation for native ARM64 performance, changing licensing policy, publishing media/user information or automatically releasing the build.
