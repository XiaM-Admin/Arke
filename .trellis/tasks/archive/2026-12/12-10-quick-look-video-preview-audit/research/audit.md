# Quick Look video preview — current-state audit

Date: 2026-12-10
Scope: the spacebar (Quick Look) video preview: player lifecycle, frame pipeline, controls, keys,
menu, subtitles/audio, resume, immersive modes. Read-only audit plus the existing tests; no code
was changed.

## What was run

| Check | Result |
| --- | --- |
| `cargo test -p arke-app --bin arke tests::preview_video` | 81 passed, 0 failed (1.13 s) |
| `cargo test -p arke-app --bin arke video_host::tests` | 20 passed, 1 ignored (`host_child`), 0 failed |
| `cargo fmt` / build | test binary compiled; 9 `trivial_numeric_casts` warnings in `vlc.rs` tests (pre-existing) |
| `TODO` / `FIXME` in video sources | none |

Verdict: the feature is healthy at the unit/UI-contract level. The findings below are behavior and
polish defects that the current tests do not cover, not failing tests.

## Findings (ranked)

### A1 — Any window growth restarts playback; dragging the edge restarts it per pixel

Evidence: `explorer_view.rs:3822-3828` refreshes the frame size on every viewport change;
`explorer_preview.rs:2009-2047` stops the session and opens a new host whenever the stage needs one
more pixel than the open box; `tests_preview_video.rs:2936-2948` codifies "any growth re-opens".

Impact: dragging a window edge (or a staged maximize) closes and respawns the video host many times
per second. Audio cuts, the picture may never appear until the drag stops, and each reopen re-seeks
to the old position. This is the most user-visible defect.

Direction: debounce growth until the size has been stable for a short moment (e.g. 250–350 ms)
and/or require meaningful growth (e.g. ≥15 % longer side) before reopening; keep the current box
while the drag is in flight. Test that a burst of growth events produces one reopen.

### A2 — Controls never hide while the pointer rests on the picture (fullscreen is worst)

Evidence: the whole card's hover sets `hovered` (`explorer_preview.rs:5299-5302`), hover shows the
controls (`6793-6800`), and the hide countdown refuses to start while `hovered` (`6814-6817`,
`6827`). `CONTROLS_LINGER` is 1.5 s.

Impact: in fullscreen the pointer is always on the card, so the bar stays over the picture and the
subtitles indefinitely. A video player is expected to hide its chrome after a moment of stillness
even when the pointer is parked on the picture.

Direction: run an idle timer on pointer movement over the picture; hide after ~2.5 s while playing
even if hovered, but keep the bar while the pointer is over the bar/volume panel/menu, while paused,
or while dragging. Fullscreen cursor hiding is a separate framework limitation (GPUI only hides the
cursor on typing/action), so at minimum hide the bar.

### A3 — A video that cannot open loses the explanation and becomes a generic empty state

Evidence: `video_failed` (`explorer_preview.rs:2539-2552`) replaces the body with
`PreviewBody::Nothing` when no frame was decoded; `video_look` only shows `video_notice` for a
`PreviewBody::Video` in `Unsupported` (`6213-6243`); `Nothing` renders the ordinary icon, type,
size and Open button (`9623-9633`). `tests_preview_video.rs:840-859` asserts this fallback.

Impact: for an unsupported codec or damaged container the user sees "MP4 video · 12 MB" and an Open
button, with no "cannot play this format internally" notice and no error reason. The localized
`preview.video_unsupported` string is never reached in this path.

Direction: keep the body as `Video` with state `Unsupported` even without a frame (the existing
placeholder + notice then render), or add an explicit notice row to the `Nothing` state for video
kinds; optionally offer "Open with default app" in the notice. Adjust the test.

### A4 — Automatic subtitle sidecars match only the exact file stem

Evidence: `video_host.rs:260-300` accepts only `<stem>.ass` / `<stem>.srt` (case-insensitive), ASS
first; `video_host.rs:1558` tests that rule.

Impact: the common release naming `movie.en.srt`, `movie.zh-CN.srt`, `movie.forced.srt`, and
`.vtt` sidecars are not picked up at all. Users must load them by hand every time.

Direction: also accept `<stem>.<tag>.srt/ass/vtt` (tag as the remaining suffix), rank the exact stem
first and then a deterministic tag order; keep the list bounded. Add a test with language-tagged
and `.vtt` sidecars.

### A5 — The new playback keys are undiscoverable

Evidence: the footer hints only cover P/K and ←/→ (`explorer_preview.rs:8330-8344`, `8389-8395`);
the video menu rows carry no key labels (`6641-6688`, `6735-6787`); there are no locale strings for
L, `.`/`,`, `[`/`]`.

Impact: loop, frame stepping and finer speeds exist but are only found by reading release notes.

Direction: right-align the key in the menu row label (Loop · L, rates · [ / ], etc.) or append a
compact hint group; add the strings to all seven locales. This is cheap and makes the previous
iteration visible.

### A6 — Resume is silent

Evidence: `handle_video_event` seeks to the remembered position at `Ready`
(`explorer_preview.rs:2240-2248`); `video_positions.rs` stores up to 500 entries. Nothing on screen
says the video did not start at 0:00.

Impact: a video opening in the middle looks like a bug; users may not know how to start over.

Direction: a transient pill over the picture ("Resumed at 12:34 · Start over") that seeks to 0 when
clicked, dismissed on any key/click or after a few seconds. Needs locale strings and a small state
flag.

### A7 — The wheel over the picture does nothing

Evidence: the veil swallows the wheel (`explorer_preview.rs:5340-5342`); the volume wheel listener
exists only on the speaker and its panel (`7087`, `7138`).

Impact: the most common video gesture (wheel = volume, or wheel = seek) is dead over the picture.

Direction: handle the wheel on the video stage: volume by default with a brief percentage OSD, or
seek when a modifier is held; never let the list scroll underneath. Test both directions.

### A8 — Raising the volume while muted keeps silence

Evidence: `set_video_volume` (`explorer_preview.rs:2837-2843`) only stores and sends `SetVolume`;
`prefs.rs:329-343` never clears `video_muted`.

Impact: after M, dragging the slider or scrolling the wheel changes the number but nothing is heard
until the speaker is clicked again.

Direction: any volume raise above 0 clears mute and sends `SetMuted(false)`; add a test.

### A9 — No manual next/previous video in theater or fullscreen

Evidence: the footer's previous/next buttons exist only outside immersive modes
(`explorer_preview.rs:5305-5307`, `7696-7707`); the control bar has no such buttons
(`6878-7025`).

Impact: mouse-only users cannot move to another video in theater/fullscreen; only ↑/↓ or auto-next
work.

Direction: add previous/next buttons to the video bar (or the header) when the item has neighbours,
wired to the same `look_step`; keep the existing footer buttons.

### A10 — Click-to-pause waits 300 ms

Evidence: `PICTURE_CLICK_DELAY` is 300 ms (`explorer_preview.rs:776-779`), because a second click
is the theater toggle (`6331-6355`).

Impact: single-click pause feels sluggish compared with a player.

Direction: shorten the window (e.g. 220 ms) or make the second click compensate instead of delaying
the first. Low priority; changing it affects the double-click test.

### A11 — Fullscreen never hides the mouse cursor

Evidence: no cursor-hide path in the app; GPUI's `CursorHideMode` is typing/action based only
(`third_party/gpui-pre/src/app.rs:541`, `window.rs:6313-6317`).

Impact: a white arrow floats over the movie in fullscreen.

Direction: framework-level; out of scope unless the user wants a patched-gpui change.

## Strengths worth keeping

- One host process per session with protocol/version handshake, 4K/60 frame ring, clean close.
- Position state machine holds the asked spot until the picture lands; held-arrow seeks coalesce.
- Menu keyboard navigation and scroll bounding; track snapshots are revisioned.
- Resume rules (skip <3 s, skip finished, skip removed files) and per-window loop/auto-next.
- Strong test coverage of lifecycle, layout, controls, tracks and resume.

## Candidate scope for this iteration

Recommended (fits one task, mostly behavior fixes):
1. A1 resize reopen storm.
2. A2 idle hide of controls while hovered.
3. A3 unsupported-video explanation.
4. A9 next/previous in immersive modes.
5. A5 key discoverability in the menu (cheap).

Optional stretch: A4 language-tagged sidecars, A6 resume pill, A7 wheel gesture, A8 unmute on raise.

Not planned here: playlist/A-B loop/screenshot/PiP, cursor hiding (framework), lint debt.
