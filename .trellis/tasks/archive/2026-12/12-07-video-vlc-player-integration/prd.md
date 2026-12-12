# Integrate VLC playback and subtitle audio controls

## Goal and Parent Contract

Implement the proven isolated libVLC player and local-media compatibility, embedded/external SRT/ASS subtitles and audio-track controls without changing Arke Quick Look's established interaction. Owns parent R1/R2/R3/R5/R6 and AC1/AC2/AC3; output performance remains subject to AC6 and integrated verification. The [parent PRD](../12-07-video-preview-vlc-alignment/prd.md) is the authoritative matrix and scope.

## Background and Dependencies

`crates/app/src/shell.rs:805-866` currently exposes playback/rate/volume but no subtitle/audio tracks. `crates/app/src/explorer_preview.rs:1628-1707` already waits for Ready before resume/Play and reflects engine-confirmed rate. Existing controls are preservation requirements, not newly missing features.

Do not start production integration before child 01's accepted rendering contract, child 02's reviewed private-runtime/loader contract and final approval. Re-read/update this child's technical design after the proof; no concrete renderer has yet been selected.

## Requirements

- PI1: Replace the current video engine behind the isolated host using stable pinned libVLC, passing the parent's local/UNC fixture matrix. Do not add an implicit lower-capability fallback or remote streaming entry point.
- PI2: Extend the typed host boundary with complete track snapshots, explicit audio/subtitle selection/off and external-subtitle loading. Selection displayed by the UI comes from the engine, using media-scoped track IDs rather than indices.
- PI3: Implement the parent's proposed exact-stem automatic subtitle policy, manual local/UNC SRT/ASS loading and nonfatal failure behavior after final-review approval. Explicit user choice/off wins over delayed discovery; no per-file persistent track preferences are added.
- PI4: Preserve play/pause/seek, speed, volume/mute, resume, Space/P/K/M/arrows/T/F/F11/Esc, portrait, fading/draggable overlays and close/switch/fullscreen behavior. Popups and file picking must work with the accepted video surface.
- PI5: Keep all decoder callbacks, runtime work and blocking waits off GPUI's UI thread; preserve generation/lifetime guards, child supervision and immediate removal of stale audio/video on close/switch/failure.
- PI6: All new controls/errors follow theme, localization and existing focus/menu patterns. No unrelated preview, preference or file-classification refactor.

## Acceptance

- [ ] Parent M01–M05 fixtures have expected success/nonfatal failure behavior, correct sound/seek/end and recorded baseline comparison. Required failing cases are not silently dropped.
- [ ] Embedded, matching and manually attached subtitles can be selected/off; both sidecars follow the reviewed precedence. CJK encodings, ASS styling/attached fonts, missing/corrupt files and forced/default embedded tracks are tested.
- [ ] Multi-audio selection audibly changes track and the checked row follows engine confirmation. Unsupported selections and late events preserve truthful state.
- [ ] Off/explicit selection survives seek/rate changes and late discovery; switching files cannot apply stale tracks or choices. Manual-load failure keeps prior playback and selection.
- [ ] Existing video tests pass, plus real native-window checks of controls, input, menus, portrait and fullscreen. No host crash/hang/device failure freezes the file manager.
- [ ] Engine/render/runtime identity is validated and the proven output route preserves UHD60 capability. Final exact-distribution certification belongs to child 04, not fake-shell tests.

## Non-goals

VLC chrome, remote streams, standalone audio-file playback, subtitle editors/encoding/timing UI, new global hotkeys, HDR parity, speculative extensions, production renderer redesign without review and release publication.
