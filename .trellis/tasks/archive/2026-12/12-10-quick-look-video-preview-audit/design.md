# Design — Quick Look video preview iteration

## Overview

Four independent changes in `crates/app/src/explorer_preview.rs` (plus the `before_render` hook in
`explorer_view.rs`, the locale file, tests and the media-host spec):

1. Coalesce stage-growth re-opens behind a settle timer; keep immediate re-opens for mode changes.
2. Add an idle timer for the floating controls; track bar hover so the bar itself keeps them alive.
3. Keep a failed video as a `Video` body with `Unsupported`, convert a `Loading` body first, and
   stop `video_target` from retrying an unsupported view.
4. Add key hints to the video menu rows/headings and a static frame-step line.

No player-protocol, host (`video_host.rs` / `vlc.rs`) or persistence changes.

## R1 — Coalesced resize re-open

### State

- `Explorer::video_resize_task: Option<Task<()>>` (next to `video_key_seek_flush`).
- `const VIDEO_RESIZE_SETTLE: Duration = Duration::from_millis(320);` in `explorer_preview.rs`,
  beside `CONTROLS_LINGER`.
- `before_render` currently calls `refresh_video_frame_size(cx)` on every `self.screen` change
  (`explorer_view.rs:3822-3828`). Change it to `schedule_video_frame_size_refresh(cx)`.

### Methods

```rust
/// A viewport change while a video may be open: wait until the size stops changing, then re-open
/// once for the settled stage. Every call replaces the previous timer.
pub(super) fn schedule_video_frame_size_refresh(&mut self, cx: &mut Context<Self>) {
    self.video_resize_task = None; // cancels the previous timer
    if self.video_session.is_none() {
        return;
    }
    self.video_resize_task = Some(cx.spawn(async move |this, cx| {
        cx.background_executor().timer(VIDEO_RESIZE_SETTLE).await;
        let _ = this.update(cx, |this, cx| {
            this.video_resize_task = None;
            this.refresh_video_frame_size(cx);
        });
    }));
}
```

- `refresh_video_frame_size` gains `self.video_resize_task = None;` at its top. It is still called
  directly by `toggle_look_theater`, `toggle_look_fullscreen` and the fullscreen-unwind path
  (`explorer_preview.rs:3643/3675/3685`), so a deliberate mode change re-opens at once and cancels
  any pending settle timer.
- `stop_video_session` gains `self.video_resize_task = None;` so closing, switching items, a
  failure or a new video cancels the pending re-open. `start_video_session` does not need it because
  callers go through `refresh`/`stop`; `stop` is the single cancellation point.
- The existing growth tests (`want > have`, `have < MAX_W`) stay unchanged; only the *when*
  changes.

### Tests

- New `a_resize_burst_reopens_once_when_it_settles`: open a video on a small 900×700 stage (one
  open); resize through four taller viewports (820/880/940/1000 px), running a real render pass
  (`before_render_for_test`) after each; assert the open count is still 1; assert the settle timer
  is pending; advance `VIDEO_RESIZE_SETTLE + 40 ms`; wait for the second open (the fake player opens
  on a background thread) and assert its `max_w` equals the settled `video_frame_size()`.
- `before_render_for_test` runs the real `before_render`, so `self.screen` follows
  `simulate_resize` without the test mutating the field directly. Keep
  `refresh_video_frame_size_for_test` for the existing immediate test.
- Existing `a_slightly_larger_stage_reopens_for_the_real_size` (manual
  `refresh...for_test`) stays green.
- Add `closing_quick_look_cancels_a_pending_resize`: schedule, close, advance the clock, assert no
  second open.

## R2 — Idle hide for floating controls

### State

- `ControlsState::bar_hovered: bool` (new).
- `const CONTROLS_IDLE: Duration = Duration::from_millis(2500);`.
- Existing `hovered` means "pointer anywhere on the card"; `bar_hovered` means "pointer on the
  floating bar/volume panel". A portrait card's bar is not subject to fading.

### Show/hide rules

- `controls_hovered(true)`: set `hovered`, `show_controls_now`, `restart_idle_countdown`.
- `controls_hovered(false)`: set `hovered`, `start_hide_countdown` (1.5 s linger, unchanged).
- New `video_pointer_moved(cx)` bound to the stage's `on_mouse_move`: if Quick Look is on a
  floating (non-portrait) video, show and restart the idle timer. (A portrait bar is always drawn;
  the handler can return early.)
- New `controls_bar_hovered(hovered)`: set `bar_hovered`; on true show and cancel the countdown; on
  false restart the idle timer when the card is still hovered, else start the leave linger.
- `start_hide_countdown`: no longer refuses because `hovered` is true. It refuses when
  `bar_hovered || controls_are_busy() || portrait`.
- `restart_idle_countdown`: drops any existing `hide_task`, then (unless the same guards hold)
  spawns a `CONTROLS_IDLE` timer that calls `begin_hiding_controls`.
- `begin_hiding_controls`: refuses when `bar_hovered || controls_are_busy() || portrait`.
- `controls_are_busy` adds `Starting` and `Ended` to the paused case, and treats an open/closing
  volume panel as busy. The menu and all three drags stay busy as today. Playing is the only state
  that may idle-hide.
- `touch_controls` (keys, slider release) always restarts the idle timer after showing, instead of
  only when the pointer is off the card.

### Wiring

- In `video_look`, after the stage `div` is created, add
  `.on_mouse_move(cx.listener(|this, _: &MouseMoveEvent, _, cx| this.video_pointer_moved(cx)))`.
  The handler is only attached to the video stage.
- In `video_controls`, after `pill_on(...)`, add
  `.on_hover(cx.listener(|this, hovered: &bool, _, cx| this.controls_bar_hovered(*hovered, cx)))`.
  The volume panel is a child of the bar/its wrapper, so bar hover plus `volume.open/closing` keeps
  the bar alive while the panel is used.
- Portrait `video_controls(view, false)` is drawn unconditionally today; guard all new timers with
  `portrait_fit(&preview.body).is_some()` so a portrait bar's `Shown` state never matters.

### Tests

- New `controls_hide_while_the_pointer_rests_on_the_picture`: `controls_shown`, pointer onto the
  card, controls drawn; advance `CONTROLS_IDLE + FAST + 60 ms`; controls gone. Move the pointer 1 px
  on the stage; controls back; advance the idle window again; gone again.
- New `the_bar_keeps_the_controls_visible`: pointer onto the bar; advance both timers; controls
  still drawn; move back onto the picture; advance idle; gone.
- New `a_paused_video_keeps_the_controls_when_idle`: pause, pointer on picture, advance idle; still
  drawn (existing paused test plus this).
- Existing `a_portrait_video_keeps_its_controls`: advance the idle window; the portrait bar is still
  drawn.
- Existing `the_controls_fade_when_the_pointer_leaves`, drag, volume and menu tests stay green.

## R3 — Unsupported video keeps its body

### State machine

`video_failed(path, cx)` becomes:

```rust
self.stop_video_session(cx);
let Some(view) = self.video_view(path) else { return; };
view.state = VideoUiState::Unsupported;
view.track_error = None;
cx.notify();
```

- `video_view(path)` already converts `PreviewBody::Loading(since)` into
  `PreviewBody::Video(VideoView::new(None, since))`, so a failure before the poster/first event no
  longer leaves a spinner or `Nothing`.
- A failure after a frame leaves `live`/`poster` untouched; `video_look` draws the picture and the
  notice.
- `video_target` adds the tombstone guard: a `PreviewBody::Video` whose `state` is `Unsupported`
  returns `None` (with the existing "not a video" check). Closing and reopening Quick Look on the
  same preview therefore starts no second player.
- `video_look` already early-returns for `Unsupported` and draws the placeholder + `video_notice`
  (`ql-video-unsupported`); no rendering change is needed.
- `after_quick_look` keeps a `Video` body for the preview pane (existing path), so the tombstone
  survives when the pane is on.

### Tests

- Rewrite `a_damaged_video_falls_back_to_its_icon` to
  `a_damaged_video_shows_the_unsupported_notice`: wait for `video_state == Unsupported`, assert
  body is `Video`, `image()` is none, `ql-video-unsupported` is drawn, and `video_session` is none.
- Rewrite `a_player_that_cannot_start_is_not_retried`: same end state; reopening Quick Look still
  has one open.
- New `a_failure_before_the_first_frame_keeps_the_video_state`: open Quick Look, wait only for the
  player to attach (not for a picture), send `VideoEvent::Error`, assert `Video`+`Unsupported`
  (not `Loading`/`Nothing`), no live frame, and the notice. A thumbnail may have loaded in
  parallel, so the test does not require the poster to be absent.
- Existing `a_played_video_that_fails_keeps_its_frame` (if present) stays green.

## R4 — Menu key hints

### Data/UI

- `VideoMenuRow` gains `hint: Option<&'static [&'static str]>`.
  - Loop row: `Some(&["L"])`; every other row: `None`.
- `video_menu_row` keeps the check mark and label, then right-aligns the caps in a flex-none group
  with `debug_selector("<row-selector>-keys")`. The label gets `flex_1().min_w_0().truncate()` so a
  long track name still truncates before the caps.
- `menu_heading(text, keys, selector)` gains a trailing key-cap group. The `Playback speed` heading
  passes `&["[", "]"]` and selector `ql-video-speed-keys`; the Audio/Subtitles headings pass
  `&[]`/no selector and render exactly as today.
- After the last rate row, the row's wrapper also renders a static
  `video_frame_step_hint()`: localized `preview.video_frame_step`, then `.` and `,` caps,
  `debug_selector("ql-video-frame-step")`, muted 12 px text. It is inside the last rate row's
  scrolling child, not a `VideoMenuRow`, so `VIDEO_MENU_TOGGLES`/rate/audio indices and keyboard
  highlight indices do not change.
- `key_cap` is reused; no new icon assets.

### Locale

Add `preview.video_frame_step` to all seven locales:

- en: `Step one frame`
- zh-CN: `逐帧`
- zh-TW: `逐格`
- ja: `コマ送り`
- de: `Einzelbild`
- es: `Fotograma a fotograma`
- pt-BR: `Quadro a quadro`

### Tests

- New `the_video_menu_labels_its_keys`: open the speed menu on a playing video; assert
  `ql-video-loop-keys`, `ql-video-speed-keys` and `ql-video-frame-step` bounds exist; assert the
  loop row still activates with Enter and the highlight index does not land on the static line.
- Locale completeness test (existing) must pass with the new key in all seven files.

## Risks and mitigations

| Risk | Mitigation |
| --- | --- |
| Debounce leaves a 320 ms blurry frame after a resize | The player keeps playing at the old box; one re-open after settle. Mode changes stay immediate. |
| A pending timer runs after close/switch | `stop_video_session` and `refresh_video_frame_size` both clear the task; test the close path. |
| Idle timer hides the bar while the user reaches for a control | Hovering the bar cancels it; any stage mouse move restarts it; paused/starting/ended are busy. |
| Portrait bar disappears | Explicit portrait guard in all three timer entry points; existing portrait test extended. |
| Keeping `Video` on failure retries | `video_target` refuses `Unsupported`; the reopen test asserts one open. |
| Menu hints shift keyboard indices | Hints are inside existing rows; the frame line is static inside the last rate row. |
| Test clock flakiness | Use `cx.executor().advance_clock` with a margin (`FAST + 60 ms`); existing helpers follow the same pattern. |

## Validation

- `cargo fmt`
- `cargo test -p arke-app --bin arke tests::preview_video`
- `cargo test -p arke-app --bin arke video_host::tests`
- `cargo test -p arke-app --bin arke locale` (or the existing locale test target)
- `cargo check -p arke-app --bin arke`
- Manual smoke (optional, if the user is at the machine): resize a window while a video plays;
  park the pointer in fullscreen; open a damaged `.mp4`; open the speed menu and check the caps.
- Update `.trellis/spec/arke-app/backend/media-hosts.md` in the same change (resize, fade, failure,
  menu and tests table).
