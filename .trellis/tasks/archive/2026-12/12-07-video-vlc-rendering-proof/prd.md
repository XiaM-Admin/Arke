# Prove VLC 4K60 rendering with Arke controls

## Goal and Parent Contract

Prove a stable-libVLC output route that preserves Arke Quick Look controls and decoder-process isolation while presenting real UHD 59.94/60fps. Owns the feasibility evidence for parent R3/R5/R6 and AC3/AC6; see the [parent PRD](../12-07-video-preview-vlc-alignment/prd.md).

## Background and Entry

Current output is CPU-readback/shared frames with a 1920×1080 area limit and 33 ms cadence (`crates/app/src/video_host.rs:37-60`; `crates/app/src/win_video.rs:43-46,412-474`). Windows GPUI has no implemented shared video surface (`third_party/gpui-pre/src/elements/surface.rs:11-40`; `third_party/gpui-pre-windows/src/directx_renderer.rs:989-994`), although its topmost DirectComposition tree makes a native-window experiment plausible.

This is the first execution child, but remains planning until fresh approval of the final summary. It uses verified pinned prototype runtime files rather than depending on child 02's finished distribution. Full production packaging and license-policy changes are not authorized here.

## Requirements

- RP1: Compare stable 3.0.24 native HWND output with a bounded memory-output control experiment, using permitted fixed fixtures and isolated application state.
- RP2: Preserve visible/input-correct controls, menus, portrait layout, DPI transitions, normal/theater/fullscreen and lifecycle. Test non-DComp behavior explicitly; unsupported rendering configurations must not silently erase controls or reduce approved output.
- RP3: Demonstrate final displayed resolution and cadence, subtitle composition and A/V synchronization using the parent's measurement contract. Decoder/callback counts alone are insufficient.
- RP4: Retain child-process ownership, bounded non-UI-thread waits, generation retirement and immediate close/switch without orphan HWNDs, stale picture or continuing audio.
- RP5: Produce a concrete route decision, output ownership/synchronization contract, performance evidence and architecture-specific limitations for downstream design review. Custom vout/GPU work requires that additional review, not automatic escalation.

## Acceptance

- [ ] At least one route passes RP2–RP4 on recorded qualifying reference hardware, including native x64 and ARM64 status and physical UHD60 display evidence. Missing required hardware remains pending, not emulated proof of native performance.
- [ ] Native HWND clipping/transparency/z-order, overlays/menus, input capture/focus, monitor/DPI changes and non-DComp behavior have explicit observed results.
- [ ] The memory-control experiment records real copy/upload/presentation costs and correct buffer lifetime; any rejection is evidence-based rather than assumed from API warnings.
- [ ] The accepted route meets the parent's proposed 120-second/3-second warm-up, <=1% playback-attributable drops, <=80 ms A/V drift and no unexplained >100 ms steady freeze, subject to final-review approval of those thresholds.
- [ ] Crash/hang/EOF, close while opening, rapid switching and mode transitions leave no stale audio/window or UI-thread block.
- [ ] A reviewed decision records exact prototype build/runtime hashes, fixture identities, measurement method, output contract and remaining risks. If neither candidate passes, record a failed/pending feasibility gate; do not claim task completion or lower scope.

## Non-goals

Production runtime packaging, complete subtitle/audio menus, new format claims, unrelated GPUI refactors, unattended custom-plugin development, release publication and global/license-policy changes.
