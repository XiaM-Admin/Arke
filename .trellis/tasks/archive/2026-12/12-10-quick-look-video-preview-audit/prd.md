# Quick Look video preview iteration

## Goal

Four behavior fixes to the spacebar (Quick Look) video preview, chosen from the 2026-12-10 audit
(`research/audit.md`): stop restarting playback during a window resize, let the controls get out of
the way while the pointer rests on the picture, keep the video body and explain a format Arke cannot
decode, and surface the playback keys in the video menu.

## Background

- Current state: 81 Quick Look video UI tests and 20 video-host tests pass; no crash-level defect.
- The audit found the resize path re-opens the player on **every** viewport growth, the floating
  controls only hide when the pointer leaves the card (so they never hide in fullscreen), a video
  that fails before its first frame falls back to a generic icon with no explanation, and the keys
  added in the last iteration (L, `.`/`,`, `[`/`]`) are not shown anywhere.
- Scope selected by the user: A1, A2, A3, A5. A4 (language-tagged sidecars), A7 (wheel volume), A8
  (unmute on raise), A9 (immersive next/previous), playlist/A-B/screenshot and cursor hiding are
  **out of scope** for this task.

## Requirements

### R1 — Resizing the window must not restart playback per pixel

- While the window is being resized, viewport changes must not stop and respawn the player. Growth
  is coalesced; the current picture keeps playing (it may be scaled) until the size has been stable
  for `VIDEO_RESIZE_SETTLE` (320 ms).
- When the stage has settled and now needs more pixels than the open box, re-open the same file
  **once**, preserving the position, pause state, audio/subtitle choices and attached subtitles, as
  `refresh_video_frame_size` does today.
- Entering or leaving theater/fullscreen still re-opens immediately (one deliberate action), not
  after the settle delay.
- Closing Quick Look, switching items or a playback failure while a resize is pending must cancel
  the pending re-open; no hidden player may start.
- A smaller stage still waits for the next open (no re-open on shrink), unchanged.

**Acceptance**

- A burst of growth events produces no open during the burst and exactly one open after the settle
  window; the new open uses the final stage size.
- Theater/fullscreen toggles still re-open at once with the carry state.
- A pending resize dropped by closing Quick Look spawns nothing.
- Existing resume/pause/track carry tests stay green.

### R2 — Controls hide when the pointer rests on the picture

- On a floating (landscape) video with playback running, after `CONTROLS_IDLE` (2.5 s) without
  pointer movement over the card, the controls fade out even though the pointer is still on the
  picture.
- Any pointer movement over the picture brings them back and restarts the idle countdown.
- The controls never hide while the pointer is over the bar, over the volume panel, while the speed
  menu is open, while paused/starting/ended, or while the seek bar, volume slider or bar is being
  dragged.
- Pointer leaving the card keeps the existing `CONTROLS_LINGER` (1.5 s) behavior.
- A portrait card's bar lives under the picture and must stay always drawn; R2 changes only the
  floating controls.
- No cursor hiding is attempted (framework limitation, documented in the audit).

**Acceptance**

- Pointer parked on the picture, playing → controls gone after the idle window.
- A mouse move → controls back and another idle window starts.
- Pointer on the bar, or a paused video, → controls stay past both timers.
- Portrait video → the bar stays after the idle window.
- Existing fade/linger/drag tests stay green.

### R3 — A video that cannot be played keeps its video state and says why

- A playback error before the first frame (body `Loading`) must not leave a spinner or fall back to
  the generic empty state. The preview becomes a video view with `VideoUiState::Unsupported`; no
  frame means the video placeholder is shown under the existing localized notice
  (`preview.video_unsupported`).
- A playback error after a frame keeps that frame and the notice, as today.
- The failed video is a tombstone: `video_target` must not start another player for an
  `Unsupported` view, including when Quick Look is closed and reopened on the same item.
- The header's Open / Open with actions stay available (they already are).
- Other preview types and audio-only streams are unchanged.

**Acceptance**

- A damaged file with no poster/frame ends as `PreviewBody::Video` + `Unsupported`, the notice is
  drawn, and the icon placeholder is the video placeholder (not the generic empty state).
- A host that cannot start leaves the same state, and reopening Quick Look starts no second player.
- A video that played some frames before failing keeps its last frame under the notice.
- No retry loop when `sync_video_session` runs after the failure.

### R4 — The video menu labels its keys

- The Loop row shows a right-aligned `L` key cap.
- The `Playback speed` heading shows right-aligned `[` and `]` key caps.
- A compact, non-interactive line under the speed presets reads the localized
  `preview.video_frame_step` label with `.` and `,` key caps.
- Key caps follow the existing `key_cap` style and do not change row selection, keyboard highlight
  order or the menu's max width behavior.
- New locale string added to all seven locales (`en`, `zh-CN`, `zh-TW`, `ja`, `de`, `es`, `pt-BR`).

**Acceptance**

- The loop row exposes its hint and the speed heading exposes `[`/`]` in the menu.
- The frame-step line appears under the presets and is not a selectable row.
- Keyboard navigation skips the new static line; Enter still activates the highlighted row.
- All locales contain the new string (locale completeness test stays green).

## Constraints

- Keep the existing Quick Look behavior and tests; this is an iteration, not a redesign.
- No new persisted preferences; loop/auto-next stay per window.
- Only `crates/app` changes plus the locale file and the spec update in `media-hosts.md`.
- Follow the media-host contracts in `.trellis/spec/arke-app/backend/media-hosts.md`; no UI-thread
  player open, no second frame copy, no retry of a failed video.
- Update `media-hosts.md` where it currently says "any growth re-opens" and "falls back to its
  icon" so the spec matches the new behavior.

## Out of scope

- Language-tagged/`.vtt` sidecar discovery, wheel-over-picture volume, unmute on volume raise,
  manual next/previous in immersive modes.
- Playlist, A-B loop, screenshot, picture-in-picture, cursor hiding, lint debt.

## Notes

- Research: `research/audit.md` (findings, evidence, line references).
- Design: `design.md`. Execution: `implement.md`.
