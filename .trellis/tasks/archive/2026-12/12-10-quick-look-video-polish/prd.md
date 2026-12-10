# Quick Look video polish: immersive stepping, wheel volume, resume pill, tagged sidecars

## Goal

Finish the Quick Look video iteration started by `12-10-quick-look-video-preview-audit`. The audit's
A1, A2, A3 and A5 are already in code; this task takes the rest of its recommended scope: A9
(stepping in immersive modes), A7 (wheel over the picture), A8 (a raised volume lifting the mute),
A6 (a silent resume made visible) and A4 (language-tagged subtitle sidecars).

## Requirements

- **R1 — Previous/next where the footer is gone.** In theater and fullscreen Quick Look has no
  footer, so a mouse-only user cannot move to another item. The header carries a previous and a
  next button in those two modes (the normal card keeps the footer's), disabled at the first and
  last item, stepping through the same `look_step` the ↑/↓ keys use. They must work in fullscreen
  too, where the header has no drag area.
- **R2 — The wheel over the picture turns the volume.** One notch is one `VOLUME_STEP` (5 %), up for
  louder; pixel wheels accumulate fractions. A small percentage pill (`ql-video-volume-osd`) shows
  over the picture for a moment after each change. The wheel never reaches the list under the card.
- **R3 — Raising the volume from silence is heard.** Setting a volume above 0 while muted clears
  the mute (`prefs::video_muted` and `VideoCommand::SetMuted(false)`), whether the raise comes from
  the wheel, the slider or the menu. A volume of 0 stays silence without a mute.
- **R4 — A resumed video says so.** When a video opens at a remembered spot, a pill over the
  picture says where it resumed (`Resumed at 12:34`) and offers `Start over`, which seeks to 0. It
  goes away on its own after a moment, and at once when the user plays, pauses, seeks, steps a
  frame or clicks the picture. A same-media re-open for a bigger stage (explicit resume) does not
  show it.
- **R5 — Language-tagged subtitles are found.** Adjacent sidecars: the exact stem first, then
  `<stem>.<tag>.srt/ass/ssa/vtt` (`movie.en.srt`, `movie.zh-CN.srt`, `movie.forced.ass`), ranked
  deterministically and capped. WebVTT is supported by the bundled runtime
  (`libwebvtt_plugin.dll`). Nothing from another folder, no recursion.

## Non-goals

- Audio-file preview (a player UI for mp3/flac/wav): separate task.
- Hiding the mouse cursor in fullscreen (GPUI framework limitation, audit A11).
- Shortening `PICTURE_CLICK_DELAY` (audit A10): changes the double-click contract for little gain.
- Playlists, A-B loop, screenshots, PiP.

## Acceptance Criteria

- [x] Theater/fullscreen shows `ql-header-prev` / `ql-header-next`; the first is disabled on the
      first item and the second on the last; a click on next previews the following item and a new
      player starts for a following video. The normal card still has no header step buttons and
      keeps `ql-prev-item` / `ql-next-item` in the footer.
- [x] Wheel over the picture: +1 notch raises the volume by 5 %, -1 lowers it, a pixel-wheel
      fraction accumulates to a whole notch, `ql-video-volume-osd` is drawn with the new
      percentage and disappears after the OSD delay; the wheel does not scroll the list.
- [x] With the video muted, a wheel notch up (or a slider raise) unmutes: `video_muted()` false and
      `SetMuted(false)` sent after `SetVolume`; the existing speaker-click command order
      (`SetVolume(last)`, `SetMuted(false)`) is unchanged.
- [x] `Ready` at a remembered spot draws `ql-video-resume` with the spot's `MM:SS`; `Start over`
      sends `Seek(0)`, clears the pill and shows 0:00; the pill also clears on P/K, ←/→, `.`/`,`,
      a click on the picture and after its timeout; a video starting at 0 has no pill; a resize
      re-open has no pill.
- [x] `sidecar_subtitles` returns the exact stem first (ass/ssa before srt before vtt, either
      case), then tagged files in a deterministic order, at most the cap; a `.vtt` sidecar is
      included; nothing from a subfolder or another stem.
- [x] `cargo fmt --all --check` passes; the touched files add no clippy warning; `tests::preview_video`
      (96) and `video_host::tests` (22) pass. The workspace `-D warnings` gate is red on
      pre-existing lints outside this change (e.g. `print_stderr` in `main.rs`), and the full
      `arke-app` suite has 52 unrelated environment failures (window insets, density, recycle bin,
      DNS) on this desktop — both were so before the change.
- [x] New strings exist in all seven locales.
