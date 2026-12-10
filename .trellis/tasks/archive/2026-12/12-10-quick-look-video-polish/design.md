# Design

## 1. Stepping in immersive modes (A9)

- `Explorer::quick_look_header` gains two buttons at the start of its action row, drawn only when
  `self.look_mode.immersive()` (theater or fullscreen). They are `ghost_button_turned` siblings of
  Open/Close, not children of `ql-header-drag`: the platform answers with the first caption area
  under the pointer, so a control inside the drag area would never get its click.
- Icons: `Icon::ChevronRight` turned `-90°` (previous) and `+90°` (next), the footer's own glyphs.
  Ids `ql-header-prev` / `ql-header-next`; tooltips reuse `preview.prev_item` / `preview.next_item`
  with the `(↑)` / `(↓)` suffix the footer uses.
- Enabled from `current_cursor()` and `list_len()` exactly like the footer's buttons; the click is
  `look_step(forward, window, cx)`, which already ends a title edit, cancels type-to-select and
  clamps at both ends. No new navigation path.
- Why the header and not the video bar: `video_controls_size()` is a fixed width that must fit a
  portrait card's strip, and the header exists in both immersive modes for every item kind, not
  only videos.

## 2. Wheel over the picture (A7)

- `video_look`'s stage gets `.on_scroll(cx.listener(Self::video_stage_wheel))`, before the click
  handler, for both layouts (portrait strip included). The handler converts the delta to notches
  the way `volume_wheel` does (lines = y, pixels = y / 48), accumulates fractions in
  `ControlsState.stage_wheel`, and on whole notches calls `set_video_volume(volume ± n · VOLUME_STEP)`.
- The OSD is `ControlsState.volume_osd: Option<f32>`: a pill centred on the stage, id
  `ql-video-volume-osd`, speaker icon plus `55%`, `occlude` (so a click on it never plays or
  pauses). Every change replaces `volume_osd_task`, which clears the value after `VOLUME_OSD`
  (1.2 s). `stop_video_session` / closing Quick Look drop the task with the rest of the controls.
- `cx.stop_propagation()` at the end, so the wheel never reaches the list under the veil. The
  speaker and its panel already stop their own wheel, so the stage handler never sees those.

## 3. A raised volume lifts the mute (A8)

- `set_video_volume` sends `SetVolume` first, then, when the new volume is above 0 and
  `prefs::video_muted()` is set, clears the pref and sends `SetMuted(false)`.
- `toggle_video_mute`'s restore branch drops its own `SetMuted(false)`; `set_video_volume` owns it.
  Command order for the speaker click stays `SetVolume(last)`, `SetMuted(false)` (existing test).
- A volume of 0 never clears the mute (silence is not the same as muted), matching the existing
  icon rules.

## 4. Resume pill (A6)

- `VideoView.resumed_from: Option<u64>` is set only when `Ready` resumes from
  `video_positions::resume_at` (not from `VideoSession.resume_ms`, the re-open for a bigger stage).
- The pill is drawn in the stage's top-centre notice column: `ql-video-resume` (text
  `Resumed at {time}`) with a `ql-video-start-over` action. The existing subtitle-refused notice
  moves into the same column under it, so the two never overlap.
- `VideoSession.resume_notice: Option<Task<()>>` clears the pill after `RESUME_PILL` (8 s) if the
  session generation and path still match.
- `dismiss_video_resume(cx)` clears the field and the task. Called from `toggle_video_playback`,
  `seek_quick_look_video`, the frame-step path, `video_picture_clicked`, `start_video_over` and
  `stop_video_session`.
- `start_video_over` dismisses, `seek_video_to(0)`, and keeps playing (the video opens playing).

## 5. Language-tagged sidecars (A4)

`video_host::sidecar_subtitles` ranks candidates instead of keeping two exact-stem lists:

| key | value |
| --- | --- |
| exact stem | 0 when `file_stem == video stem`, else 1 |
| tag | the remainder after `<stem>.` for a tagged match, case-folded |
| extension | `ass`/`ssa` 0, `srt` 1, `vtt` 2 |

Sort by `(exact, extension, tag, file name)`; keep at most `MAX_SIDECARS` (8). This keeps the old
exact-stem order (ASS/SSA, then SRT) and appends `movie.en.srt`, `movie.zh-CN.srt`,
`movie.forced.ass`, `movie.de.vtt` in a deterministic order. A tag must be non-empty. Only the
video's own folder is read; no recursion.

## Risks

- The stage's wheel also fires while the pointer is over the seek bar (its slider does not stop
  scroll). Accepted: the bar floats over the picture, and a wheel there changing the volume is
  what a player does.
- `ql-header-prev/next` in fullscreen sit next to Close; the title shrinks by two buttons. Checked
  against the 1200 px test window and the narrowest card.
- `SetMuted(false)` moving into `set_video_volume` must keep the exact command order the existing
  speaker-click test asserts.
