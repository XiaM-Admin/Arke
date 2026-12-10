# Quick Look video playback controls

## Goal

Make Quick Look's video preview keep playing on its own and give the keyboard the controls a
video player is expected to have: loop the picture, go on to the next video, step one frame at a
time, and reach finer speeds without opening a menu.

The current preview already has play/pause (P/K), 5-second seeks (←/→), mute (M), volume, 0.5×–2×
speed, subtitles and audio tracks, resume, theater and fullscreen. This task adds the playback
controls around them; it does not replace the existing keys or the engine.

## Requirements

- **R1 — Loop.** A `Loop` row in the video menu, checked while on, and the `L` key toggle it. The
  choice lasts for that window's session (like volume and speed), and a new video in the same
  window opens with it. When the
  engine reports the end while loop is on, the player seeks to 0 and plays again without showing
  `Ended`; the restart happens once per end, not once per repeated state report. Turning loop off
  lets the current video end normally.
- **R2 — Play the next video.** An `Auto-next` row in the video menu, off by default, scoped to
  that window's session. When a video ends (and loop is off) it selects the next playable video after the cursor
  in the current listing and opens it in Quick Look. Non-videos, folders, remote and cloud
  placeholders are skipped; at the last video the preview stays on `Ended`. Loop wins over
  auto-next. The advance happens once per end.
- **R3 — Frame stepping.** `.` shows the next frame and `,` the previous one; both pause playback
  first. The forward step uses libVLC's `libvlc_media_player_next_frame`; the backward step is a
  seek of one frame's duration (libVLC 3 has no previous-frame call). The bar follows the picture.
  Frame duration comes from the selected track's frame rate, with the player's own fps and a
  30 fps fallback; it is a media-time frame, unaffected by playback speed. At the first frame a
  backward step stays at 0.
- **R4 — Finer speeds.** The menu offers `0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2` instead of the
  six current presets, and `[` / `]` step one preset slower / faster. The engine's `Rate` report
  remains the only source of the chip and the check mark.
- **R5 — Menu and text.** The menu lists the two toggles first, then a `Playback speed` heading
  with the presets, then the existing audio and subtitle sections with `Off` and `Load subtitle…`
  pinned at the bottom. New strings exist in all seven locales; `×` stays U+00D7.
- **R6 — Protocol.** The host gains `NextFrame`, and `Ready` carries `frame_ms`; both sides bump
  their protocol version together. The fake host (30 fps) and FakeShell must follow. Existing
  pause/seek/volume/speed/track/subtitle behavior is unchanged.

## Acceptance Criteria

- [ ] `L` and the menu row toggle loop; an `Ended` report with loop on sends exactly one
      `Seek(0), Play` pair, the state returns to `Playing`, and further `Ended` reports send nothing.
- [ ] With loop off and auto-next on, a finished video selects the next playable video and opens
      its player; with a text file or a folder next it skips to the video after it; at the last
      video nothing moves; loop on suppresses the advance.
- [ ] `.` sends `Pause` then `NextFrame`, `,` sends `Pause` then a one-frame `Seek`; the position
      bar moves by `frame_ms` and never below 0; values outside Quick Look's video are untouched.
- [ ] `[` / `]` move through the eight presets, send `SetRate`, and update the session preference;
      at either end the key does nothing; the chip still waits for `VideoEvent::Rate`.
- [ ] The menu has the two toggles, eight speed rows, the audio and subtitle sections and the two
      pinned footer rows; the checks follow the engine and the session preferences; `Esc` still
      closes the menu before Quick Look.
- [ ] `cargo test -p arke-app --bin arke tests::preview_video` and the video-host protocol tests
      pass; `cargo fmt --check` is clean; the media-host spec and a changeset are updated.

## Notes

- Loop and auto-next live on the `Explorer` window, not in the global preferences: two windows can
  choose differently, and parallel UI tests cannot leak the choice into each other. libVLC's
  `input-repeat` media option is fixed when the media is created and could not be toggled live, and a
  loop that never reports `Ended` would hide the replay control.
- No persisted per-file preferences, no playlist panel, no A-B loop, no exact previous-frame
  guarantee beyond one frame's seek, no new settings-file entries in this task.
