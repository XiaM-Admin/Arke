# Out-of-Process Media Hosts & Player Contracts

> Executable contracts for features that play or decode media in a separate process
> (`thumb_host.rs`, `video_host.rs` + `win_video.rs`) and hand results to the UI through the
> `Shell` trait. Learned from the Quick Look video preview task
> (`.trellis/tasks/11-30-quick-look-video-preview/`).

## Scenario: Quick Look video preview / media host integration

### 1. Scope / Trigger

- Trigger: new cross-layer contract (UI ↔ Shell trait ↔ child process ↔ Media Foundation) plus
  new public trait methods. Any change to `Shell::open_video_player`, `video_host.rs` protocol,
  or the frame ring needs this spec kept in sync.
- Applies to `crates/app`: `shell.rs`, `win.rs`, `video_host.rs`, `win_video.rs`,
  `explorer_preview.rs`, `explorer.rs`, `prefs.rs`, `slider.rs`, `video_positions.rs`, `tests.rs`.

### 2. Signatures

```rust
// crates/app/src/shell.rs
pub(crate) trait VideoPlayerHandle: Send + 'static {
    fn control(&self, command: VideoCommand);
    fn close(&mut self); // idempotent
}

fn open_video_player(
    &self,
    path: &Path,
    options: VideoOpenOptions,
) -> Result<(Box<dyn VideoPlayerHandle>, flume::Receiver<VideoEvent>), ShellError>;
// Default impl: Err(ShellError::Unsupported)

pub(crate) enum VideoEvent {
    Ready(VideoMeta),
    State { playing: bool, ended: bool, position_ms: u64 },
    Frame { image: Arc<gpui::RenderImage>, position_ms: u64 },
    /// The speed the engine settled on: the only source the controls show.
    Rate(f64),
    Error(String),
}

// VideoCommand also has `SetRate(f64)`; VideoOpenOptions also has `rate: f64`.

// crates/app/src/slider.rs
pub(crate) type OnRelease = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) fn slider(fraction, dragging, on_slide) -> impl IntoElement + Styled; // release = no-op
pub(crate) fn slider_with_release(fraction, dragging, on_slide, on_release) -> ...;
```

### 3. Contracts

- **Thread rule**: `Shell::open_video_player` is called on a spawned background thread, never the
  UI thread (same as `video_thumbnail`). Fakes in `tests.rs` must `assert!(!arke_core::fs::is_ui_thread())`.
- **Host process**: `arke.exe --video-host` (`video_host::run`). Parent↔child speak JSON lines on
  stdin/stdout (`Command`/`Event`, serde default field names, snake_case fields). First command is
  `Open` carrying the shared-memory section name; a second `Open` is ignored.
- **File URL**: `video_host::file_url` keeps non-ASCII characters raw (a BSTR is UTF-16); only the
  ASCII characters that break a URL (`%`, `#`, `?`, space, controls) are percent-encoded. Media
  Foundation decodes percent-escapes in the system ANSI code page, so UTF-8 escapes garble a CJK
  path and the open fails with `the video could not be played`.
- **Shared frames**: `MappedFrames` = header (`write_seq: AtomicU64`, `active_slot: AtomicU32`,
  width/height/stride/pts) + 2 slots. Writer: write slot, then `active_slot.store(Release)`,
  then `write_seq.fetch_add(1, Release)`. Reader: read seq (Acquire) → slot → copy → re-read seq;
  retry once, then skip the frame. `read_frame` returns `None` until the first publish.
- **Frame size limit (area, not a box)**: a frame fits a slot when `width × height ≤ 1920 × 1080`
  and each side is in `2..=1920` (`video_host::fits`). The limit is an area so a 1080 × 1920
  portrait frame passes at full size; `MAX_W`/`MAX_H` only size the slots. `fit_size` never
  scales up, keeps odd sides when the video already fits, and always returns a size that `fits`
  (it steps both sides down by 2 if rounding overshoots the area). `Command::Open` clamps
  `max_w`/`max_h` to `2..=1920` each, so the UI may send the stage's long side on both axes
  (`Explorer::video_frame_size`): the video's orientation isn't known when the host starts, and
  `fit_size` bounds a landscape video by the box's width in practice and a portrait one by its
  height.
- **Timeouts**: local 5 s / UNC 8 s (`OPEN_TIMEOUT`, `OPEN_TIMEOUT_NETWORK`); both 1500 ms under
  `cfg(test)`. Watchdog posts `VideoEvent::Error` if no `Ready` before the deadline. Child EOF
  (crash or exit) posts `Error("the video host stopped")`.
- **Process lifetime**: reuse `thumb_host::end_with_arke(&child, "video")` (Job Object
  `KILL_ON_JOB_CLOSE`). `close()` = drop stdin, kill + wait; `Drop` delegates to `close()`.
- **UI lifecycle**: the single start/stop entry is `Explorer::sync_video_session`; call it from
  `toggle_quick_look`, `handle_preview`, and `set_preview`. A stop clears an in-flight seek drag
  and closes the handle; every `RenderImage` replaced or discarded goes through
  `crate::media::drop_image_later` on the UI thread.
- **Start is the UI's, not the host's**: Quick Look opens the player with `autoplay: false`; the
  host reports `Ready` (Media Foundation fires `LOADEDMETADATA` on `Load`, whatever `Play` does)
  and the UI answers with `Seek(p)` + `Play` when the video has a remembered spot `p`, else
  `Play`. Opening still is what lets a resumed video never show its first frames first. Tests of
  keys and the bar use `FakeShell::video_commands_after_start`, which skips that answer.
- **Remembered spots (`video_positions.rs`)**: `stop_video_session` is where playback ends, but
  the preview's `VideoView` is gone by the time `set_preview` reaches it (`self.preview.take()`
  runs first), so the stop is read by `Explorer::remember_video_stop`, called at the top of
  `set_preview` AND from `stop_video_session` (close, error). It is keyed on
  `video_session.path`, never on whatever is on screen: once the preview has moved on there is
  nothing to read, and the next video's `Starting`/0 state must not be taken for the one that
  stopped. Keys: absolute path, case-folded, not a server path (`video_positions::key`). A stop
  under `RESUME_MIN_MS` (3 s) or at/after 95% of the length, or with `Ended`, removes the entry
  instead of writing one. `MAX_ITEMS` = 500, oldest `last` dropped first. The file is
  `%APPDATA%\Arke\video_positions.json` (`FILE_VERSION`, `#[serde(default)]` table, `replace_file`
  atomically, `loaded` guard so a save never clobbers an unread file), never in the settings
  export. `resume_at` returns `None` until the file is read: better from the start than a guess.
  `Ready` clamps the remembered spot against the real `duration_ms` too (the file may have shrunk).
- **Generation guard**: `AppEvent::VideoStarted { generation, path, player }`; a stale generation
  or path closes the new player immediately and drops frames with `drop_image_later`.
- **Prefs**: `crate::prefs::video_volume` (`AtomicU32` f32 bits, default 1.0), `video_muted`
  (`AtomicBool`, default false), `video_last_nonzero` (`AtomicU32` f32 bits, default 0.5) and
  `video_rate` (`AtomicU64` f64 bits, default 1.0, clamped to `VIDEO_RATE_RANGE` 0.25–4.0) are
  session-scoped (no settings.json persistence); they are read at open time and applied live via
  `VideoCommand::{SetVolume,SetMuted,SetRate}`. `set_video_volume` snaps below 0.1% to 0 and above
  99.9% to 1, and every volume at or above `VOLUME_STEP` (5%, one wheel notch) is remembered as
  `video_last_nonzero`: unmuting (`toggle_video_mute`, the M key and the speaker) restores it,
  whether the silence came from a mute or from a drag to 0. A volume of 0 without a mute is not
  the mute icon: it shows the speaker with no waves and restores the same way.
- **Playback speed**: the host applies `Command::Open.rate` right after `Load` (a speed set
  before the load is reset to 1× by it; opened still, it still lands before the first `Play`; a
  speed the engine refuses logs and leaves the engine's own — never fatal). Media Foundation
  reports 1× as the session starts when a pending speed meets `Play` while playing at the speed
  asked for, and never corrects the report: on `PLAYING` the host re-asks for the remembered
  speed unless `GetPlaybackRate()` already agrees, which yields the true `Rate` echo. The engine
  is the only truth for the controls: `MF_MEDIA_ENGINE_EVENT_RATECHANGE` (and one report right
  after `Ready`) is mapped to `Event::Rate`/`VideoEvent::Rate`, and `VideoView.rate` (seeded from
  the prefs at `VideoView::new`) moves only on that event — the chip and the menu check never
  show an optimistic value. A speed chosen while the host is still opening (`VideoSession.rate`
  differs from `prefs::video_rate()`) is re-sent at `Ready`, before `Seek`/`Play`, so the first
  frame never plays at the old speed. Not promised: pitch-preserving time-stretch; Media
  Foundation's own audio behavior at rates other than 1.0 applies.
- **Speed menu**: right-clicking the picture (`ql-video` stage's `on_mouse_down(Right)`, after
  the `Unsupported` early return) or clicking the `ql-video-rate-chip` opens a `RateMenu`
  (`ControlsState.menu`) at the click: a `popup::Single` window (like the text boxes' edit menu)
  with six rows `RATE_PRESETS` (0.5/0.75/1/1.25/1.5/2, labelled by `format_rate`, `×` = U+00D7)
  found by `debug_selector ql-video-rate-<number>`, checked against `VideoView.rate` within
  `RATE_EPS`. A full-window scrim (priority `RATE_MENU_PRIORITY = 10`, over Quick Look's veil)
  closes it on a left or right press; `Explorer::escape` closes the menu first and leaves Quick
  Look open. While the menu is open `controls_are_busy()` is true, so the bar does not fade;
  closing restarts the linger countdown when the pointer is off the card. `stop_video_session`
  and `set_preview` close the menu with the player. The chip always shows the current speed
  (1× included) and `video_controls_size()` includes its `scaled_px(56.)` width plus an `s_2`
  gap — enough for its widest label (`0.75×`, `1.25×`), since the bar's width is fixed before
  it is laid out.
- **Deferred seek**: the seek slider scrubs UI state while dragging; the seek command is sent
  only from `slider_with_release`'s release callback (`flush_video_seek`). Keep `slider()` for
  sliders that act on every tick.
- **Controls overlay (`ControlsState`)**: in a landscape card the bar is placed absolutely by
  `controls_placement(stage, video_controls_size(), at)`, where `at` is a share `(x, y)` of the
  room the bar has (stage minus bar, less `s_8` all round); `(0.5, 1.)` is bottom center. `at`
  comes from `ControlsState.dragged` (this session) or `Settings.video_controls_pos` (permille,
  `None` = default), and a drag saves it there. The bar's size is the fixed
  `video_controls_size()`, not a measurement, so placement and clamping need no layout pass.
  **Fading**: `Shown { Visible, Hiding, Hidden }`. The card's `on_hover(false)` starts a
  `CONTROLS_LINGER` (1.5 s) task unless `controls_are_busy()` (paused, a slider or the bar being
  dragged); the task goes to `Hiding` (a `motion::FAST` fade, or straight to `Hidden` when
  motion is off) and `on_hover(true)` or `touch_controls()` (any video key, a slider release)
  brings it back at once and restarts the linger if the pointer is off the card. `Hidden` draws
  nothing, so the click that plays or pauses reaches the picture. **Dragging**: the bar's own
  `on_mouse_down` only fires on its empty space (the sliders and buttons `stop_propagation` on
  theirs, children bubbling first); the move and release are tracked on the **stage**, because the
  pointer leaves the small bar at once and an element's `on_mouse_move` only fires while hovered
  on it. `drag` records `(pointer, bar origin)` at the press; a move adds the delta and writes
  `dragged` via `controls_share`, which clamps to the room. A press with `click_count == 2` resets
  to the default and clears the setting. The pill's background is `alpha(overlay(), 0.92)`
  (`pill_on`), letting a little of the picture through; the other pills keep `pill()`.
  **Portrait cards opt out**: the bar sits in the strip under the picture, always drawn, not
  draggable.
- **Volume panel**: the bar has no volume slider (it cost 72 px of width); `ql-video-volume`
  wraps the speaker (`ghost_button` `ql-video-mute`) and, while open or fading, an absolutely
  placed panel (`ql-video-volume-panel`, `scaled_px(28.)` wide) `s_6` above it — or `s_6` below
  it when the bar's top is within `volume_panel_room()` of the stage's top, since the card clips
  overflow; a portrait strip always opens upward. The panel holds a percentage line
  (`ql-video-volume-pct`, shown only while the slider is held) and the vertical
  `slider::volume_slider` (`ql-video-volume-slider`: 0 at the bottom, 1 at the top, press to
  jump, 3 px track, thumb 10 px → 12 px while held). `ControlsState.volume` is a `VolumePanel`:
  hovering the speaker opens it after `VOLUME_OPEN_DELAY` (120 ms); leaving both parts starts
  `VOLUME_CLOSE_DELAY` (250 ms), cancelled by `video_volume_drag` or by coming back over either
  part; the close is `motion::leave` (an inert ghost for `EXIT`, then `closing` false), the open
  is `motion::appear`, both nudged toward or away from the speaker. Reopening during the ghost,
  `begin_hiding_controls` and `stop_video_session` reset the state (dropping the tasks cancels
  them). The wheel over either part is `VOLUME_STEP` per notch (pixel wheels accumulate in
  `VolumePanel.wheel`) and stops propagation. The icon's waves follow the volume (`Volume` at
  ≥50%, `VolumeLow` below it, `VolumeOff` at 0, `VolumeMute` while muted); a click follows
  `toggle_video_mute`: audible → remember the volume and `SetMuted(true)`; muted or 0 →
  `SetVolume(video_last_nonzero)`, then `SetMuted(false)` only if it was muted. No keyboard
  volume keys: Up/Down stay with the list, and M keeps its global meaning.
- **Theater and fullscreen (`LookMode`)**: Quick Look's card is `Normal`, `Theater` or
  `Fullscreen { from_theater }`, a mode of the whole preview (it outlives the item and ends with
  Quick Look). Immersive modes draw the card as the whole viewport (no margin, square corners, no
  shadow, title bar kept, `ql-footer` gone) and `look_area()` uses `look_stage_fill` (viewport −
  `h_bar` − 2 hairlines). Entries: the bar's `ql-video-theater` / `ql-video-fullscreen` buttons
  (icons and tooltips flip with the mode), T and F as picture keys while a video is active, F11 as
  the `ToggleLookFullscreen` action, and a double click on the picture. Fullscreen is the real
  OS fullscreen via `Window::toggle_fullscreen`, restored to the mode it came from; no player is
  reopened, so frames prepared for the window may be upscaled. The picture's single click waits
  `PICTURE_CLICK_DELAY` (300 ms) before playing or pausing so a double click can switch the
  theater instead; a slow double click whose first click already acted takes that back with one
  compensating toggle. Esc unwinds fullscreen, then theater, then closes Quick Look (after the
  speed menu). Closing Quick Look while fullscreen keeps the fading ghost full-bleed, then
  `after_quick_look` sets `look_exit_pending` and `before_render` toggles the window back (the
  close paths may have no window); reopening during the ghost keeps the mode. Tests read
  `Explorer::look_mode` and `Window::is_fullscreen` (the test platform's `window_bounds()` stays
  Windowed).

### 4. Validation & Error Matrix

| Condition                                   | Result                                                        |
| ------------------------------------------- | ------------------------------------------------------------- |
| `open_video_player` on UI thread            | test fake panics; production must never do it                  |
| host exe fails to spawn / no pipes          | `Err(ShellError::Host(..))` → `VideoUiState::Unsupported` pill |
| file cannot be decoded (MF error)           | `Event::Error` → notice over poster, session stopped, no retry |
| host never sends `Ready` before timeout     | watchdog `Error` after 5 s (8 s UNC), no retry                 |
| host crashes / pipe closes                  | reader EOF → `Error("the video host stopped")`                 |
| second `Open` while playing                 | ignored (host keeps the current file)                          |
| video fell back to icon (`PreviewBody::Nothing`) and QL reopened | no player started (`video_target` requires Loading/Video) |
| audio-only stream                           | plays; `Ready` reported; no `0 × 0` dimensions row             |
| `video_positions.json` missing / broken / another `version` | empty table (warn for broken); next save replaces it |
| remembered spot ≥ new `duration_ms − 3 s`  | ignored, starts from 0                                       |
| pointer off the card 1.5 s while playing | controls fade to `Hidden`; a click on the picture plays/pauses and shows them |
| pointer off the card while paused / dragging | controls stay                                           |
| bar dragged past the stage's edge         | clamped to the room (`s_8` inside the stage)                  |
| double click on the bar's empty space     | back to bottom center, `video_controls_pos = None`            |
| volume dragged to 0                       | volume 0, unmuted, `VolumeOff`; the speaker restores `video_last_nonzero` |
| pointer off the speaker and the panel 250 ms | the panel closes; a held slider or a mute click never closes it |
| bar near the stage's top                  | the volume panel opens below the speaker instead              |
| T / double click on the picture           | the theater card: the whole window, title bar kept, key hints gone; again gives it back |
| F11 / F / the fullscreen button           | real fullscreen; coming back lands on normal or theater, wherever it started |
| Esc in fullscreen / theater               | out one level per press; a third Esc closes Quick Look; a fullscreen no preview owns (left behind by another tab) is left by Esc too, and F11 outside Quick Look does the same |
| Quick Look closed while fullscreen        | the ghost stays full-bleed, then the window leaves fullscreen |
| `SetPlaybackRate` refused or corrected    | plays at the engine's speed; the `Rate` report shows it       |
| speed menu open + Esc                     | the menu closes; Quick Look stays (a second Esc closes it)    |

### 5. Good/Base/Bad Cases

- Good: Space on `clip.mp4` → one host spawn on a background thread (opened still) → `Ready` →
  the UI sends `Seek(p)` + `Play` if a spot is remembered, else `Play` → ≤30 fps frames → Esc
  remembers where it stopped and kills the host synchronously; seek drag sends exactly one
  `Seek` on release.
- Base: QL opens on a video whose poster is still loading; the player's first event converts the
  `Loading` body to `Video` without losing the poster.
- Bad: constructing `win_video::Player` with the COM guard as the first field (shutdown before the
  engine releases), or calling `open_video_player` from `cx.spawn` on the foreground executor.

### 6. Tests Required

| Test | Assertion point |
| ---- | --------------- |
| `tests_preview_video::quick_look_starts_a_player_for_the_video` | one open recorded, `autoplay == false` (opened still), prefs carried, FakeShell on background thread |
| `tests_preview_video::a_video_resumes_where_it_stopped` / `a_finished_video_starts_over` / `a_barely_started_video_starts_over` / `stepping_away_records_the_position` / `a_spot_past_the_end_of_a_shorter_file_is_ignored` | `Ready` answered `[Seek(60_000), Play]` vs `[Play]`; 95%/3 s rules; a step away records; the real duration clamps the spot |
| `video_positions::tests::*` | key folding + remote refusal; 3 s / 95% / `ended` forget (and drop a stale entry); 500-item LRU; round-trip, BOM, bad JSON, foreign `version`, save→load |
| `p_and_k_play_and_pause_the_video` / `m_toggles_the_mute...` | `VideoCommand::Play/Pause` order; M mutes with `SetMuted(true)` and restores with `SetVolume(last)`, then `SetMuted(false)`; case-insensitive keys |
| `arrow_keys_seek_within_the_video` | `Seek` clamped to `[0, duration]`; cursor unchanged |
| `closing_quick_look_stops_the_player_at_once` / `switching_items_stops_the_played_video` | `close` observed once; stale frames dropped later |
| `a_damaged_video_falls_back_to_its_icon` / `a_player_that_cannot_start_is_not_retried` | `Unsupported`/icon fallback; no second open |
| `video_host::tests::a_host_plays_a_file` / `a_crashing_host_is_reported` / `a_host_that_never_opens_is_given_up_on` | end-to-end protocol, EOF classification, watchdog timing (player handle kept alive!) |
| `video_host::tests::a_frame_read_while_it_is_replaced_is_never_half_written` | ring seq guard: never a torn frame |
| `video_host::tests::frames_fit_the_stage_without_upscaling` / `a_portrait_frame_keeps_its_height` / `fit_size_never_exceeds_the_slot` | `fit_size` never upscales, keeps 9:16, and the result always `fits` (exhaustive grid) |
| `video_host::tests::a_portrait_frame_fits_a_slot` | a 1080 × 1920 frame writes and reads back; one over the area is refused without disturbing the last frame |
| `tests_preview_video::a_portrait_video_gets_a_tall_card` / `a_landscape_video_keeps_the_wide_card` / `stepping_between_portrait_and_landscape_resizes_the_card` | `max_w == max_h` (the long side); the card is tall only after `Ready` with a portrait size, the controls sit in a strip under the picture; landscape and pictures keep the plain card |
| `tests_preview_video::the_controls_fade_when_the_pointer_leaves` / `paused_video_keeps_its_controls` / `dragging_the_seek_bar_keeps_the_controls` / `a_key_brings_the_controls_back` | linger then gone; pause / a real hold on the seek bar / a key keep or bring them back |
| `video_host::tests::a_windows_path_becomes_a_file_url` | CJK path stays raw in the URL (no UTF-8 percent escapes); `%`/`#`/space still escaped |
| `tests_preview_video::the_controls_can_be_dragged_out_of_the_way` / `a_dragged_bar_stays_inside_the_stage` / `a_dragged_bar_stays_where_it_was_put` / `a_double_click_puts_the_bar_back` / `a_portrait_video_keeps_its_controls` | the fixed size is the drawn size; the handle drags, clamps to the room, is remembered across close/open, resets on a double click; portrait never fades |
| `tests_preview_video::hovering_the_speaker_opens_the_volume_panel_above_it` / `dragging_the_volume_slider_keeps_the_panel_open` / `the_volume_panel_drops_below_a_bar_at_the_stages_top` | 120 ms hover opens a 28 px panel 6 px from the speaker (centered, above it), leaving closes after 250 ms + fade, a held slider survives the linger, a bar at the stage's top makes the panel drop below |
| `tests_preview_video::clicking_the_speaker_mutes_and_restores_the_volume` / `dragging_to_zero_and_clicking_brings_the_volume_back` / `wheel_on_the_speaker_turns_the_volume_by_five_percent` | `SetMuted(true)` then `SetVolume(last)` + `SetMuted(false)`; 0 is silence without a mute and the speaker restores the last audible volume; one wheel notch is 5% |
| `tests_preview_video::t_fills_the_window_and_gives_the_card_back` / `f_and_f11_toggle_the_system_fullscreen` / `the_mode_buttons_toggle_theater_and_fullscreen` / `escape_unwinds_fullscreen_then_theater` / `double_click_switches_theater_without_playing_or_pausing` / `closing_quick_look_in_fullscreen_leaves_it` | the card becomes the viewport with no `ql-footer`; `is_fullscreen` follows F/F11/buttons and returns to the entry mode; Esc unwinds fullscreen, theater, close; a double click switches theater with no net play/pause, a single click acts after 300 ms; closing while fullscreen leaves it after the ghost |
| `settings::tests::video_controls_pos_round_trips` | `Some([500, 1000])` through save/load and export; a file from before has `None` |
| `video_host::tests::set_rate_round_trips` | `Command::SetRate` / `Event::Rate` / `Open.rate` serde round-trip |
| `tests_preview_video::right_click_shows_the_speed_menu` | six rows, current speed checked, right-click on the picture opens a popup window of its own |
| `tests_preview_video::choosing_a_speed_sends_it_and_is_kept` | `SetRate` sent, prefs kept, menu closed, chip moves only on `VideoEvent::Rate`, next open carries `options.rate` |
| `tests_preview_video::changing_speed_while_starting` | speed chosen before `Ready` precedes `Play` (at `Ready`, before Seek/Play) |
| `tests_preview_video::rate_event_moves_check_and_chip` | the engine's report moves the chip and the menu check; prefs untouched |
| `tests_preview_video::escape_closes_the_menu_first` | Esc closes the menu only; Quick Look and its player stay |
| `tests_preview_video::a_press_beside_the_menu_closes_it` | the scrim (priority 10) takes the press over Quick Look's veil: the menu closes, the card stays, nothing plays or pauses |
| `tests_preview_video::unsupported_video_has_no_speed_menu` | no popup, no rows over the notice |
| `tests_preview_video::a_portrait_video_takes_a_speed` / `the_chip_opens_the_menu` | portrait picture right-click works, the chip sits in the strip and opens the menu without playing/pausing |
| `explorer_preview::rate_tests::*` | `format_rate` labels 0.5×–2×, engine-tweaked floats read as the chosen speed |

### 7. Wrong vs Correct

#### Wrong

```rust
// 1. COM guard first: MFShutdown runs before the engine/textures are released.
pub(crate) struct Player { _com: Com, engine: IMFMediaEngine, /* ... */ }

// 2. Seeking on every slider tick floods the host and stutters the picture.
slider(pos, drag, Rc::new(move |f, _, cx| seek(cx, f)));

// 3. Dropping the handle right after open() kills the host (Drop = close).
let (_, events) = open(&path, &options)?;
```

#### Correct

```rust
// 1. RAII guard is the LAST field: fields drop in declaration order, so the engine and
//    textures are released before MFShutdown/CoUninitialize.
pub(crate) struct Player { engine: IMFMediaEngine, /* ... */, _com: Com }

// 2. Scrub while dragging; send Seek once on release.
slider_with_release(pos, drag, on_scrub, on_release_flush);

// 3. Keep the player alive as long as events are of interest.
let (_player, events) = open(&path, &options)?;
```

## Conventions from this feature

- **Host-side test double**: `#[cfg(test)] use fake::Player;` in `video_host.rs` keeps the same
  `open/command/pump/idle` surface as `win_video::Player`; the out-of-process path is exercised by
  spawning the test binary itself (`video_host::tests::host_child`, `#[ignore]`d, selected with
  `--exact --ignored` and `ARKE_VIDEO_HOST_CHILD=1`).
- **FakeShell fixtures by file name**: `unavailable*` → `Err(ShellError::Host(..))`, `broken*` →
  degraded result, anything else plays; mirror this for any new media fake.
- **Quick Look card shape**: `explorer_preview::look_card_for(viewport, fit)` returns the plain
  landscape card for everything except a portrait video whose size the player has reported
  (`portrait_fit`: `Video` body, `meta.height > meta.width > 0`). A portrait card is as tall as
  the plain one, the picture's width plus `pdf_pad()` on both sides, floored at
  `look_hints_min_w()` (the key hints' width, which also fits the controls), capped at the plain
  width. The size switches on the frame after `VideoEvent::Ready` with no animation (the `Open`
  command is sent once, before the size is known, so the frame box is the stage's long side on
  both axes). In a portrait card the stage is a column: the picture (`ql-video-picture`,
  `flex_1`) over a strip of `video_bar_room()` holding the controls (`ql-video-bar`); the plain
  card keeps `floating()`. `video_bar_room()` is the one number both the card width and the
  stage layout use — change it in one place. Pills share their style through `pill()`; `floating()`
  is `pill()` plus absolute placement at the stage's bottom. The video controls in a plain card
  are the exception: placed and draggable (`Controls overlay` above), not `floating()`.
- **Windows interop lints**: workspace lints deny `undocumented_unsafe_blocks`; use `&raw mut` /
  `&raw const` for out-pointers, `.cast_signed()` for `u32 → i32` FFI casts, and keep
  `#[allow(.., reason = "..")]` attributes justified.
