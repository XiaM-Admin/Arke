# Implement

## Checklist

1. **Locales** — add `preview.video_resumed` (`Resumed at {time}`), `preview.video_start_over`
   (`Start over`) and `preview.video_volume_pct` (`Volume {percent}%`) in all seven languages of
   `crates/app/locales/app.yml` (en, zh-TW, zh-CN, de, es, pt-BR, ja).
2. **Header stepping** — `quick_look_header`: when `look_mode.immersive()`, two
   `ghost_button_turned` buttons (`ql-header-prev` / `ql-header-next`) before `ql-open`, enabled by
   `current_cursor()` / `list_len()`, calling `look_step`.
3. **Volume model** — `set_video_volume`: `SetVolume` then, above 0 and muted, clear the pref and
   send `SetMuted(false)`; simplify `toggle_video_mute` accordingly.
4. **Wheel + OSD** — `ControlsState` gains `stage_wheel`, `volume_osd`, `volume_osd_task`;
   `VOLUME_OSD` const; `video_stage_wheel` handler; stage `.on_scroll` in `video_look`; an OSD pill
   (`ql-video-volume-osd`) centred on the stage; reset on session stop.
5. **Resume pill** — `VideoView.resumed_from`, `VideoSession.resume_notice`, `RESUME_PILL`,
   set in `Ready` only for `video_positions` resumes; `dismiss_video_resume` from
   `toggle_video_playback`, `seek_quick_look_video`, frame step, `video_picture_clicked`,
   `stop_video_session`; notice column with `ql-video-resume` and `ql-video-start-over`.
6. **Sidecars** — rewrite `video_host::sidecar_subtitles` with the `(exact, extension, tag, name)`
   rank, `ssa`/`vtt` extensions and `MAX_SIDECARS`.
7. **Tests** — update `sidecars_are_the_videos_own_stem`; add:
   - `language_tagged_sidecars_follow_the_exact_stem` (order, cap, `.vtt`, `.ssa`, no subfolder).
   - `the_header_steps_items_in_immersive_modes` (theater: buttons present, footer gone, next moves,
     disabled at ends; normal: no header buttons).
   - `wheel_over_the_picture_turns_the_volume` (5 % a notch, pixel fraction, OSD drawn, OSD gone
     after the delay, list did not scroll).
   - `raising_the_volume_lifts_the_mute` (mute, wheel up: pref false, `SetMuted(false)`).
   - `a_resumed_video_says_so_and_can_start_over` (pill text/position, `Seek(0)`, pill gone).
   - `the_resume_pill_goes_when_playback_moves` (P/K or ←, click on picture, timeout).
   - `a_video_from_the_start_has_no_resume_pill`, `a_resize_reopen_has_no_resume_pill`.
8. **Docs** — update `.trellis/spec/arke-app/backend/media-hosts.md` (sidecar ranking, wheel/OSD,
   resume pill, immersive header buttons, unmute-on-raise).
9. **Changeset** — one `minor` changeset describing the four user-visible changes, with zh-TW and
   zh-CN text.

## Validation

```powershell
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test -p arke-app --bin arke tests_preview_video
cargo test -p arke-app --bin arke video_host::tests
```

Full suite before finishing: `cargo test -p arke-app` (or `cargo nextest run -p arke-app` when
available).

## Review gates

- Command-order test for the speaker click must stay byte-for-byte equal.
- Portrait card layout: the bar keeps its fixed width; the header gains buttons only in immersive
  modes.
- Resume pill and subtitle notice never overlap; both stay out of the click-to-pause path.
