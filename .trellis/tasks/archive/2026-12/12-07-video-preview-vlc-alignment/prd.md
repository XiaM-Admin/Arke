# Align spacebar video preview with VLC

## Goal

Align the core local-video playback capabilities of Arke's spacebar Quick Look with VideoLAN VLC: playback compatibility, subtitles, audio-track selection, playback controls, and 4K/60fps output in this iteration, while preserving Arke's existing preview interface and entry point. The user selected the core scope and explicitly added 4K/60fps output on 2026-12-07.

## Background

- User request: "开始立案：空格预览播放视频的功能对齐：https://github.com/videolan/vlc 这个开源仓库".
- The user authorized task creation and planning, not implementation.
- On 2026-12-07 the user approved the recommendation to bundle a fixed-version libVLC runtime with Arke, with no separate VLC installation required, accepting increased package size and planning changes for portable builds, installers, updates and license notices. This does not waive license checks or approve implementation before the final planning review.
- Current-source baseline was inspected on 2026-12-07; the capability inventory below is not a runtime codec test. Historical task exclusions do not automatically constrain this task.

### Current Arke Baseline

| Area | Confirmed current behavior | Source evidence |
| --- | --- | --- |
| Playback engine | Windows Media Foundation `IMFMediaEngine`, isolated `--video-host` process, JSON-line commands/events and shared-memory frames. No VLC backend is currently declared. | `crates/app/src/win_video.rs:146-205`; `crates/app/src/video_host.rs:64-119,377-425,620-689`; `crates/app/Cargo.toml:14-68` |
| Existing controls | Play/pause, seek, volume/mute, speed menu, resume, draggable/fading controls, portrait layout, theater and OS fullscreen already exist. These are preservation/regression candidates, not missing features. | `crates/app/src/explorer_preview.rs:1628-1707,1797-2058,2302-2374,4143-4259,4388-4856` |
| Keyboard contract | Space opens/closes Quick Look; P/K toggles playback, M mute, left/right seeks by 5 seconds, T theater, F/F11 fullscreen; Esc unwinds overlays/modes before closing. Adopting VLC's Space-to-pause behavior would be an explicit UX decision. | `crates/app/src/explorer.rs:3761-3783,4069-4090,4518-4573` |
| Missing control surfaces | `VideoMeta` has duration, dimensions and `has_audio`; commands are Play/Pause/Seek/SetVolume/SetMuted/SetRate. There is no exposed subtitle loading/selection, audio-track enumeration/selection, chapter, frame-step or loop command. This does not establish whether an underlying engine can render a particular subtitle by default. | `crates/app/src/shell.rs:805-866` |
| Format entry gate | Recognized video extensions are mp4, mkv, mov, avi, wmv, webm, flv, m4v, mpg and mpeg. Extension recognition is not a guarantee that every codec in a container is playable. | `crates/core/src/filetype.rs:78-83,145-152`; `crates/app/src/explorer_preview.rs:5366-5369` |
| Frame pipeline | Published preview frames are throttled to a minimum 33 ms interval; shared-frame area is at most 1920×1080, with each side at most 1920. The D3D11 path includes CPU readback, so a backend swap alone must not be assumed to deliver source-resolution 4K or high-frame-rate output. | `crates/app/src/win_video.rs:43-46,412-474`; `crates/app/src/video_host.rs:37-60,153-187` |
| Input boundary | Local and UNC file paths are supported; remote-shell video playback is explicitly unsupported. There is no generic network-stream player entry point. | `crates/app/src/video_host.rs:121-150`; `crates/app/src/remote_shell.rs:1211-1229` |
| Validation coverage | UI tests use FakeShell and host tests use a fake Player. They establish lifecycle/control contracts, not real decoder compatibility. Real-media acceptance needs separate samples and executable playback checks. | `crates/app/src/tests_preview_video.rs:119-2340`; `crates/app/src/tests.rs:1380-1411`; `crates/app/src/video_host.rs:688-695,892-1136` |

### Distribution Constraints

- Arke declares `AGPL-3.0-only` (`Cargo.toml:16-21`). The current dependency-license allowlists omit GPL/LGPL, and the deny configuration explicitly says no GPL dependencies (`deny.toml:1-26`; `about.toml:1-27`). Bundling approval does not override this policy: the reviewed plan must identify the exact native components, licenses, notices and any narrowly scoped policy changes needed; blanket GPL/LGPL allowlisting or bypassing checks is not authorized.
- License notices and release packaging must account for any selected native runtime and plugins, not just Rust dependencies (`THIRD_PARTY_NOTICES.md:1-6,27-35`; `tools/xtask/src/main.rs:208-235,686-735`).
- Arke ships x64 and ARM64 as standalone EXEs plus installers; the installer currently deploys only the EXE, and portable updating replaces only that EXE (`tools/xtask/src/main.rs:456-501,686-743`; `installer/arke.iss:123-124`; `crates/app/src/update.rs:546-579,599-624`). A bundled native runtime therefore requires an explicit portable/setup/update strategy rather than only a decoder edit.
- Distribution evidence and the selected bundled-runtime direction are recorded in [research/arke-distribution.md](research/arke-distribution.md). Exact trimmed runtime size, output integration and portable runtime layout remain unconfirmed; native x64/ARM64 upstream packages have been verified.

### VLC Reference Baseline

- Released VLC/libVLC **3.0.24** is the technical comparison and proposed bundled-runtime baseline, subject to component/license and playback validation. Official versioned indexes contain Windows x64 and ARM64 builds dated 2026-09-21. This pins an available release, not a claim that no newer release exists. The full VLC `.7z` archives are 39,384,682 bytes (x64) and 35,567,426 bytes (ARM64); these are not trimmed libVLC sizes or Arke download-size deltas.
- Stable 3.x provides external subtitle attachment, subtitle selection and audio-track selection APIs, with upstream SRT/ASS pipeline evidence. Actual shipped-plugin coverage and fixture behavior remain to be tested. Detailed versioned references are in [research/libvlc-embedding.md](research/libvlc-embedding.md).
- The stable memory-output API explicitly warns about CPU copies, possible hardware-decoding loss/readback cost and CPU subtitle blending. Native HWND output has different GPUI overlay/input integration risks; 4.x GPU callbacks are not stable 3.x APIs. Output-route feasibility is a blocking technical research item for the now-required 4K/60fps target, not a reason to silently defer or reduce that target. HDR output is a separate capability and has not been requested or promised.
- The initially examined `master` reference at `3526ec09fc2454559262b1ef906e9b9a784d059d` has `NEWS:1` identifying `4.0.0-dev`; it is not an approved production dependency or the stable-version acceptance baseline.
- Upstream distinguishes the full VLC application from the embeddable libVLC engine (`README.md:3-11,20-26`). The application is GPL-2.0-or-later, while the examined libVLC public header explicitly states LGPL-2.1-or-later (`include/vlc/libvlc_media_player.h:12-15`; `COPYING.LIB:1-2`). Any proposed bundled plugins and dependencies need separate distribution/license evaluation; these facts do not establish that every VLC module is LGPL.

### 4K/60 Rendering Feasibility Evidence

- The inspected Windows GPUI has no ready-made shared-GPU video surface: `SurfaceSource` only has an Apple variant, and the Windows renderer's `draw_surfaces` is a no-op (`third_party/gpui-pre/src/elements/surface.rs:11-40`; `third_party/gpui-pre-windows/src/directx_renderer.rs:989-994`). Merely selecting libVLC or increasing frame-size constants is not proof of R6.
- The Windows backend does use a topmost DirectComposition tree and a premultiplied-alpha swapchain (`third_party/gpui-pre-windows/src/directx_renderer.rs:1261-1297,1592-1609`). This makes native video below retained GPUI controls a candidate to investigate, not a demonstrated integration; alpha clipping, input, cross-process lifetime and the non-DirectComposition fallback remain unverified.
- [research/rendering-4k60.md](research/rendering-4k60.md) compares native-window output, custom stable vout plus a GPUI shared-texture implementation, and CPU-memory output. The production route must pass actual displayed-resolution/cadence and existing interaction/lifecycle acceptance. No benchmark has run, no route has been selected, and neither the 4K/60 target nor existing controls may be silently reduced to make a prototype pass.

### Upstream Evidence

- https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/README.md#L3-L26
- https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/NEWS#L1
- https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/include/vlc/libvlc_media_player.h#L12-L15
- https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/COPYING.LIB#L1-L2

## Requirements

- **R1 — Local compatibility:** Meet the bounded media matrix below against VLC 3.0.24. Container recognition alone is not codec support, and "VLC alignment" is not a promise to play every possible file. Keep local and UNC paths, Unicode names and special filename characters usable.
- **R2 — Subtitles and audio:** Support embedded subtitle tracks, external SRT/ASS, same-name automatic loading, manual loading, subtitle off and audio-track selection. The user confirmed this scope on 2026-12-07. Show available track names/languages and the engine-confirmed selection; malformed or missing subtitles must not stop the video.
- **R3 — Arke interaction:** Preserve Space-to-open/close, P/K play/pause, M mute, seeking, volume, speed, resume, item switching, portrait layout, movable/fading controls, theater/fullscreen and Esc unwinding. Track controls must fit this interface, not replace it with VLC chrome. New UI follows existing themes and all supported locales.
- **R4 — Self-contained distribution:** Bundle pinned libVLC for x64 and ARM64; neither VLC installation nor first-use network access is required. Cover portable EXEs, installers, upgrades/rollback, native component inventory, license notices and measured compressed/extracted sizes. Package growth is accepted; blanket license-policy exemptions are not.
- **R5 — Isolation and failure behavior:** Keep decoding outside the file-manager process. Closing/switching immediately removes old video/audio interaction; crashed, hung, malformed or missing-runtime cases leave Quick Look closable and other files usable. Do not silently claim success through the previous lower-capability backend.
- **R6 — Actual 4K/60 output:** Include UHD 3840×2160 SDR at 59.94/60fps in this iteration on recorded capable hardware and a matching display. Preserve source cadence up to 60fps without interpolation. Smaller preview areas may scale to fit; fullscreen must not upscale an intermediate 1080p image. Metadata, decoder counts or a 60Hz monitor alone do not prove displayed output.

### Subtitle Defaults for Review

- Discover only adjacent files with the exact video stem and a case-insensitive `.ass`/`.srt` suffix; do not recursively search or automatically download subtitles. Load both exact matches when present, select ASS before SRT, otherwise retain the engine's embedded/default selection.
- Manual selection supports accessible local/UNC SRT/ASS files. Select a successfully loaded manual subtitle; a failed load keeps the existing picture, sound and subtitle selection and shows a nonfatal notice.
- A user's explicit track/off choice in the current session outranks later automatic discovery. One subtitle and one audio track are selected at a time. A new video starts from the deterministic default; no new persisted per-file track preferences.
- Cover UTF-8, BOM-marked UTF-16 and representative legacy Chinese SRT/ASS in the fixture matrix. Encoding detection is not a universal guarantee; report load/decoding failures without stopping playback. ASS styling and embedded-font rendering are compared with the pinned VLC baseline.

## Acceptance Criteria

- **AC1 (R1):** Each valid fixture below produces the expected picture, audible track, duration/progress, seeking and end behavior. Store provenance, file hash, codec/profile/bit depth, resolution/cadence and expected outcome; changing or excluding a failing fixture requires review, not silent pruning.
- **AC2 (R2):** Embedded/external tracks appear and can be selected or disabled; the checked UI row follows confirmed engine state. Audio changes are audible. Verify exact-stem matching, both sidecars, manual loading, late auto-discovery versus explicit off, Unicode paths, fonts/encodings, malformed files and seek/rate changes.
- **AC3 (R3, R5):** Existing Quick Look contracts pass automated tests and real native-window checks, including normal/theater/fullscreen, portrait, overlapping controls/popups, close/switch races, host crash/hang and repeated reopen. No orphan video window, audio, stale generation, blocked UI thread or unbounded handle/memory growth.
- **AC4 (R4):** On clean supported x64/ARM64 Windows setups without VLC and with network disabled, portable and installed packages play the matrix. Verify first extraction, simultaneous instances, interrupted extraction, corrupt/missing runtime recovery, upgrade from a pre-runtime build, rollback and uninstall. Record exact runtime/plugin versions, native licenses/notices/source-delivery obligations and artifact sizes.
- **AC5 (approval):** All work remains planning until a subsequent user message approves the final summary. Activate the first child, not the umbrella parent. Later children must satisfy their specific rendering, audit and runtime dependencies; evidence-only component audit may overlap the rendering proof. Material design or policy changes require a new review.
- **AC6 (R3, R6):** Pass the presentation/performance contract below with subtitles both enabled and disabled and controls exercised. Repeat relevant acceptance on native x64 and ARM64. A headless frame-count probe is diagnostic, not the final display gate.

### Local Media Matrix

| ID | Fixtures and expected coverage |
| --- | --- |
| M01 | MP4 H.264/AAC at 1080p24/60 and UHD59.94/60; MKV HEVC Main/Main10 SDR at UHD59.94/60. These UHD cases own AC6. |
| M02 | WebM VP9/Opus and MP4/MKV AV1 with supported audio at 1080p; valid representative AVI, MOV, WMV, FLV, M4V, MPG/MPEG clips. Actual codec/profile combinations are pinned in the fixture manifest before testing. |
| M03 | MKV with distinguishable multiple audio tracks (AAC, AC-3/E-AC-3 or FLAC), embedded text/ASS subtitles and attached fonts; external matching/manual SRT/ASS, both sidecars, CJK text and corrupt subtitles. |
| M04 | Portrait, odd dimensions, video with no audio, audio-only stream inside a video-classified container, short/ended/resume cases, low-frame-rate content and variable-frame-rate sample. |
| M05 | Empty/truncated/corrupt/unsupported files, missing plugins, Unicode/special/long paths, local and UNC files, inaccessible/disappearing sidecars. Failures are explicit and nonfatal to the file manager. |

Valid fixtures must first have an established result in the pinned standalone VLC on the same setup. If that baseline cannot play a required profile, record the limitation and review the fixture/profile or runtime choice; do not silently relabel it supported. Generated or redistributable fixtures require recorded provenance; no arbitrary user-media collection is assumed.

### Presentation and Performance Contract for Review

- Record OS, architecture, CPU/RAM, GPU/driver, decode support, display physical resolution/refresh, DPI and composition mode. A reference setup is qualifying only when standalone VLC 3.0.24 passes the same fixture with the same conditions. Missing x64/ARM64 or 4K display equipment leaves the corresponding gate pending.
- For each UHD59.94/60 fixture, measure 120 seconds of steady playback after a 3-second warm-up, subtitles on and off. Correlate frame IDs/PTS with final presentation; verify 3840×2160 output and no 1080p intermediate.
- Proposed final-review thresholds: playback-attributable drops at most 1%, no unexplained steady-play freeze above 100 ms, and absolute A/V drift at most 80 ms. Separate expected 59.94-to-60Hz cadence from dropped content frames. Report standalone VLC measurements alongside Arke; do not hide app-specific regressions in a broad average.
- Keep local media opening within 5 seconds and UNC within 8 seconds after the runtime is ready, with the UNC server/network/cache conditions recorded. For local seek tests, p95 time to the target picture and matching resumed audio is at most 1.5 seconds over 20 specified seeks; the allowed target timestamp tolerance is fixed for each fixture before measurement. Startup, seek and explicit mode changes are measured separately from steady playback, not deleted from the report. Measure cold runtime extraction and total first-use wait separately without blocking the UI or consuming the media-open watchdog.
- Record CPU/GPU usage, memory, handles, copy/upload time and output pacing. No unsupported universal CPU-percentage or all-hardware 4K60 guarantee. Run a 10-minute stability case plus repeated close/switch cycles to detect growth and drift.

## Out of Scope

- VLC desktop chrome, playlist/media-library management, transcoding, network streaming and optical-disc navigation.
- Standalone audio-file playback or remote-protocol playback; existing UNC-file behavior remains in scope.
- HDR passthrough/tone-mapping parity, 8K, frame interpolation, higher-than-60fps guarantees, video filters, screenshot/recording, chapter navigation and A/B looping.
- Subtitle editing, online subtitle search/download, manual encoding/timing/font settings, audio equalizers and new persistent per-video track settings.
- Publishing a release, CI/CD changes, changing global permission settings or blanket GPL/LGPL allowlisting without separate explicit authorization.

## Task Map and Integration Ownership

| Order | Child | Requirements / gate |
| --- | --- | --- |
| 01 | [Rendering proof](../12-07-video-vlc-rendering-proof/prd.md) | R3/R5/R6, AC3/AC6; demonstrate a viable route before selecting a production renderer. |
| 02 | [Runtime delivery](../12-07-video-vlc-runtime-delivery/prd.md) | R4, AC4; native inventory/notices and secure offline portable/setup/update lifecycle. Audit can inform 01; final payload waits for the selected output modules. |
| 03 | [Player integration](../12-07-video-vlc-player-integration/prd.md) | R1/R2/R3/R5/R6, AC1/AC2/AC3; depends on 01's accepted route and 02's runtime contract. |
| 04 | [Integrated verification](../12-07-video-vlc-integration-verification/prd.md) | AC1–AC6 against exact distributable builds; depends on 02 and 03. |

The parent owns the source requirements and final cross-child acceptance; it is not the default implementation target. These stages all belong to the current iteration, not a 1080p/30 MVP followed by a deferred 4K feature.

## Researched Risks and Explicit Gates

- **Renderer gate:** Feasibility is researched but not benchmarked. Child 01 must produce display/UI/lifecycle evidence and a concrete route decision; then update/review the production design before child 03. An unsuccessful experiment is a documented result, not feature completion or permission to lower scope.
- **Native license/build gate:** Before production bundling, inventory exact libraries/plugins/dependencies and required notices/source obligations. If current policy needs exceptions, list exact components/files/licenses and obtain approval before those edits; do not weaken checks to make a build pass.
- **Artifact/hardware gate:** Exact trimmed runtime size, custom-plugin need and x64/ARM64 performance remain unmeasured. Missing equipment or binary/source evidence remains visible and prevents claiming final acceptance.
- User scope decisions are resolved. Detailed defaults and thresholds above are proposed in this final planning review; no implementation approval has yet been received.
