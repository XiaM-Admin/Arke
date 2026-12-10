# Implement — Quick Look video preview iteration

## Order

Do the four requirements as four independently testable steps, each with its tests, then update the
spec and run the full slice. Stop and report if a step changes a contract beyond this plan.

### Step 1 — Coalesced resize re-open (R1)

Files: `crates/app/src/explorer.rs`, `crates/app/src/explorer_view.rs`,
`crates/app/src/explorer_preview.rs`, `crates/app/src/tests_preview_video.rs`.

1. Add `video_resize_task: Option<Task<()>>` to `Explorer` near `video_key_seek_flush`; initialize
   `None` with the other video fields.
2. Add `VIDEO_RESIZE_SETTLE` (320 ms) beside `CONTROLS_LINGER`.
3. Add `schedule_video_frame_size_refresh` (see `design.md`); make it `pub(super)`.
4. `refresh_video_frame_size`: clear `video_resize_task` first. Keep the existing growth guard and
   carry logic untouched.
5. `stop_video_session`: clear `video_resize_task` before/after stopping (one true cancellation
   point for close, switch, failure and a new open).
6. `explorer_view.rs` `before_render`: replace the direct refresh with the scheduler.
7. Test hooks:
   - `#[cfg(test)] pub(crate) fn schedule_video_resize_for_test(&mut self, cx)` calls the scheduler.
   - `#[cfg(test)] pub(crate) fn before_render_for_test(window, cx)` runs the real `before_render`
     so `self.screen` follows `simulate_resize`.
   - `video_frame_size_for_test`, `video_resize_pending_for_test`, `video_open_box_for_test`.
8. Tests:
   - `a_resize_burst_reopens_once_when_it_settles`: open at 900×700; grow height through four
     sizes, running `before_render_for_test` after each; no new open while resizing; the timer is
     pending; advance `320 + 40 ms`; exactly two opens; the second `max_w` equals the settled
     `video_frame_size_for_test().0`. The fake player opens on a background thread, so wait for the
     second open instead of asserting its count synchronously.
   - `closing_quick_look_cancels_a_pending_resize`: schedule, `space` close, advance clock, still
     one open.
   - Keep `a_slightly_larger_stage_reopens_for_the_real_size` green (it uses the immediate test
     hook).

Validation: `cargo test -p arke-app --bin arke tests::preview_video` (only the new tests first if
iteration is slow).

### Step 2 — Idle hide for floating controls (R2)

Files: `crates/app/src/explorer_preview.rs`, `crates/app/src/tests_preview_video.rs`.

1. Add `bar_hovered: bool` to `ControlsState` (default false); add `CONTROLS_IDLE` (2500 ms).
2. Add `restart_idle_countdown`, `video_pointer_moved`, `controls_bar_hovered`; update
   `controls_hovered`, `start_hide_countdown`, `begin_hiding_controls`, `controls_are_busy`,
   `touch_controls` and `close_video_rate_menu` as designed.
3. Extend `controls_are_busy` with `Starting`, `Ended`, `volume.open` and `volume.closing`.
4. After the volume panel fully closes (motion-off path and after the fade), restart the idle
   countdown; there is no other timer to re-arm the controls.
5. Wire `on_mouse_move` on the video stage and `on_hover` on the bar (`pill_on` result).
6. Guard all timer entry points with `portrait_fit(&preview.body).is_some()` so a portrait bar never
   hides.
7. Tests:
   - `controls_hide_while_the_pointer_rests_on_the_picture`: idle window hides, 1 px move shows,
     another window hides.
   - `the_bar_keeps_the_controls_visible`: pointer on bar, both timers pass, still drawn; back on
     the picture, idle, gone.
   - `a_paused_video_keeps_the_controls_when_idle`: pause, idle, still drawn.
   - `a_portrait_video_keeps_its_controls`: advance the idle window, bar still drawn.
   - Existing fade/linger/drag/volume/menu tests must stay green; adjust only if the new expected
     timing genuinely changed (document why).

Validation: focused tests plus the whole `tests::preview_video` slice.

### Step 3 — Unsupported video keeps its body (R3)

Files: `crates/app/src/explorer_preview.rs`, `crates/app/src/tests_preview_video.rs`.

1. `video_failed`: stop the session, then `video_view(path)` (converts `Loading`), set
   `Unsupported`, clear `track_error`, notify. Do not replace the body with `Nothing`.
2. `video_target`: return `None` for `PreviewBody::Video` with `state == Unsupported`.
3. Keep `video_look`'s early `Unsupported` return; it already draws the placeholder + notice
   (`ql-video-unsupported`).
4. Tests:
   - Rename `a_damaged_video_falls_back_to_its_icon` to `a_damaged_video_shows_the_unsupported_notice`;
     wait for `Unsupported`; assert body `Video`, `image().is_none()`, notice bounds present, one
     stop and no session.
   - Update `a_player_that_cannot_start_is_not_retried` to the same state and still one open after
     close/reopen.
   - Add `a_failure_before_the_first_frame_keeps_the_video_state`: open Quick Look on a video, send
     `VideoEvent::Error` before `Ready`/poster, assert `Video`+`Unsupported` and the notice (not
     `Loading`/`Nothing`).
   - `a_video_that_stops_playing_shows_the_notice` and `unsupported_video_has_no_speed_menu` must
     stay green (frame retained path).

Validation: focused tests plus the whole slice.

### Step 4 — Menu key hints (R4)

Files: `crates/app/src/explorer_preview.rs`, `crates/app/locales/app.yml`,
`crates/app/src/tests_preview_video.rs`.

1. `VideoMenuRow` gains `hint: Option<&'static [&'static str]>`; loop row `Some(&["L"])`, all other
   constructors `None`.
2. `video_menu_row`: label `flex_1().min_w_0().truncate()`, then a flex-none key group with
   `debug_selector("<selector>-keys")`.
3. `menu_heading(text, keys, selector)`: trailing caps; speed heading `["[", "]"]` +
   `ql-video-speed-keys`; other headings empty/no selector.
4. After the last rate row, render the static `video_frame_step_hint()` inside the same row wrapper:
   localized label + `.`/`,` caps, `ql-video-frame-step`. It must not be a `VideoMenuRow`.
5. Add `preview.video_frame_step` to all seven locale files (values in `design.md`).
6. Test `the_video_menu_labels_its_keys`: open the menu, assert the three debug bounds; Enter on the
   loop row still toggles loop; the frame line is not selectable (highlight skips it).

Validation: focused test + locale completeness test.

### Step 5 — Spec, formatting, full verification

1. Update `.trellis/spec/arke-app/backend/media-hosts.md`:
   - "Same-media re-open": any growth → after the resize settles (320 ms), once; immediate for mode
     changes.
   - Controls overlay: idle hide at 2.5 s with the pointer on the picture; bar/volume/menu/paused
     keep; portrait opt-out.
   - Validation matrix: failed video no longer falls back to icon; it keeps `Video`+`Unsupported`.
   - Tests table: new test names and changed ones.
2. Run:
   - `cargo fmt`
   - `cargo test -p arke-app --bin arke tests::preview_video`
   - `cargo test -p arke-app --bin arke video_host::tests`
   - the existing locale test command used by the project
   - `cargo check -p arke-app --bin arke`
3. Optional native smoke if the user is at the machine: resize while playing, park pointer in
   fullscreen, open a damaged file, open the speed menu.

## Guardrails

- Do not touch `video_host.rs`, `vlc.rs`, the wire protocol or prefs.
- Do not change the 1.5 s leave linger, the 300 ms click delay, the menu row count or the loop/
  auto-next semantics.
- No new dependencies, icons or persisted settings.
- If a test exposes a different behavior than this plan, stop and report rather than widening the
  scope.

## Done when

- R1–R4 acceptance criteria in `prd.md` are met.
- All focused and existing video tests pass; locale completeness passes.
- The spec matches the new behavior.
- A commit is prepared on a task branch per the Trellis workflow (no commit until the user asks or
  the workflow's finish step is run).
