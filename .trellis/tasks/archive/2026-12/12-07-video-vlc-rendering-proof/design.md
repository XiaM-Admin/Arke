# Rendering proof design

## Inputs and Boundaries

Use the [parent design](../12-07-video-preview-vlc-alignment/design.md) and [rendering research](../12-07-video-preview-vlc-alignment/research/rendering-4k60.md). The experiments are separate from production selection. Pin libVLC 3.0.24 architecture, provenance and file hashes; do not load a random installed VLC. Fixture/hardware manifests are produced when actual inputs are acquired, not invented during planning.

Keep the host isolated under the existing supervised-process lifecycle. The UI supplies current-session viewport geometry in physical pixels, DPI/scale, mode and visibility. Engine callbacks cannot mutate GPUI state. All surfaces, buffers, callbacks and completion events belong to one generation.

## Candidate A: Native Output

Prototype a host-owned native video window using the stable HWND output interface. The controlling GPUI window retains overlay drawing and input. Establish the real owner/parent relationship, thread/process DPI awareness and destroy ordering in the experiment; verify that the topmost DComp visual tree actually exposes the lower video through a correctly cleared/clipped aperture.

Opaque preview ancestors must not obscure video, and the aperture must not show unrelated windows/background. Verify letterboxing, rounded corners, portrait bars, speed/volume menus, cursor/focus, click/doubleclick/drag, fullscreen transitions, minimize/restore and monitor moves. Input redirected to a native video window must preserve Arke shortcuts and control gestures, not VLC hotkeys.

Record behavior without DirectComposition. A route requiring DComp needs a compatible fallback proven against the same interaction/output contract or explicit compatibility review before selection. Owned popup overlays are a separate candidate only if they preserve focus, clipping and lifecycle; do not disguise missing GPUI compositing as success.

## Candidate B: Memory Output

Use stable lock/unlock/display callbacks with documented alignment and plane/stride requirements. Buffers must remain valid until the asynchronous consumer retires them; unlock is not a UI-consumption acknowledgment. Use bounded latest-frame handoff, not an ever-growing frame queue. Drive source-clock display without a fixed 33 ms publication cap.

Record libVLC conversion/subtitle costs, process transport, CPU copies, GPU upload and final presentation. A UHD BGRA frame is 33,177,600 bytes, but theoretical bandwidth alone does not establish feasibility. Verify source-resolution output rather than merely allocating larger slots.

## Measurement Contract

- Begin warm-up at the first actual video presentation, then collect 120 seconds starting three seconds later. Record cold launch/runtime readiness separately.
- Use known-frame-ID/PTS fixtures and a final-presentation trace/capture capable of resolving the displayed sequence. Correlate compositor/present events with rendered content; API present counts alone do not prove distinct visible video frames. Validate observer overhead against a control run.
- Drops use expected distinct source frames scheduled in the measured interval as denominator; normal refresh repeats for 59.94fps on 60Hz do not count as dropped content. Exclude only documented opening/explicit-seek/mode-change windows and report those separately.
- Confirm physical 3840×2160 output, image detail and absence of a 1080p intermediate using route configuration plus captured content; a screenshot cannot prove 60fps.
- Measure audible/visible synchronization with a known synchronization fixture and account for capture uncertainty. Report uncertainty and mark the gate pending if the method cannot resolve the proposed 80 ms threshold.
- Seek cases use 20 predetermined positions away from EOF, including forward/backward/repeated targets. The endpoint is the first target picture within the agreed timestamp tolerance plus resumed matching audio when present; choose tolerance from fixture frame cadence/keyframes before running, not after observing results.
- UNC latency checks record server/share, wired/wireless link, throughput/latency and hot/cold cache state. Do not reinterpret network stalls as renderer throughput.

## Approved Repair Contract — 2026-12-08

The delivered memory-output candidate failed independent acceptance and is not an accepted UHD60 route. Apply the approved remediation in the parent execution plan before further performance claims.

- Match all FFI function types to the pinned 3.0.24 headers, including void callback-registration, event-detach and mute functions. Correct the diagnostic probe too. A native pointer has one release owner; detach only successfully attached events. A Stopped event does not establish callback retirement: retain buffers/state through synchronous stop and player release.
- Separate visible picture geometry, decoded/coded geometry and aligned storage. Setup input may be padded/rotated, not the visible display rectangle. Establish the selected track's visible dimensions/SAR/orientation from the stable APIs, validate behavior on real fixtures, and never hide a geometry mismatch by changing only the shared header. Pitch/line padding must not change aspect ratio, crop content or reduce a 3840x2160 visible picture. Checked byte-capacity validation must also support 2160x3840 portrait and odd dimensions.
- Once format setup succeeds, lock always provides a valid aligned plane until output teardown. Stopping suppresses publication, not writes into valid backing storage. No available transport slot means an owned discard buffer, not null planes, overwriting a reader or blocking the output callback on the UI.
- A slot needs actual atomic reader/writer ownership; active_slot and a second sequence read do not reserve memory. Bind each callback picture to its slot and immutable layout/generation. Release the reader's lease only after copying finishes. Reconfiguration cannot reinterpret old in-flight pixels with new metadata. Notifications are bounded/latest-frame, not an accumulating queue.
- Failed publication is observable as a controlled session error; diagnostic frame counts must distinguish callback invocations from successful shared publication. A polled player position is not the frame's PTS and must not certify seeking or A/V timing.

The first gate replays the six-second H.264/HEVC full-stage failures against the real executable, checks exact visible geometry and edge content, and records clean close status or a diagnostic crash dump. Add construction-failure, portrait/odd/SAR/rotation/reconfiguration, slow-reader-over-two-frames and Close-during-lock/seek tests. Passing these fixes correctness, not final UHD60 performance. Keep physical display/native ARM64 and final content-correlated timing gates pending until observed.

## Handoff and Failure

The result names exact ownership, geometry, IPC, synchronization and retirement rules, supported rendering configurations, required output modules and measured x64/ARM64 results. Update parent and downstream designs before production integration.

If the simple candidates fail, custom stable vout plus Windows shared-GPU support needs a new concrete design covering device LUID matching, real shared-handle transfer, GPU fences/keyed synchronization, subtitles, device loss, ABI/build reproducibility and licensing. This child does not authorize that larger implementation automatically.
