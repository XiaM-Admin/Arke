# Implement — Quick Look video seek key repeat

## Ordered steps

1. **Fields & constants**
   - `explorer.rs`: add `video_seek_ask`, `video_key_seek_pending`,
     `video_key_seek_inflight`, `video_key_seek_at` (`Rc<Cell<...>>`) next to the drag
     sampler fields, and `video_key_seek_flush: Option<Task<()>>` next to `video_click`;
     initialise them in `Explorer::new`.
   - `explorer_preview.rs`: add `KEY_SEEK_INTERVAL`, `KEY_SEEK_TRAIL`, `SEEK_TARGET_HOLD`
     beside `SEEK_SAMPLE` / `SEEK_SETTLE` / `SEEK_LANDED_MS`.

2. **`seek_video_to`** — set `video_seek_ask` after the clamp; leave the drag fields ending
   `None` as now.

3. **`seek_quick_look_video`** — compute target, set `view.position_ms` and the ask; if the
   last **send** (`video_key_seek_at`) is inside `KEY_SEEK_INTERVAL`, store the newest target
   as pending and schedule a `KEY_SEEK_TRAIL` flush; otherwise cancel the trailing task, clear
   pending, send through `seek_video_to`, and record the target in `video_key_seek_inflight`
   and now in `video_key_seek_at`. The gate uses the send time, not a landing, because a fast
   seek can land between two repeats.

4. **`flush_video_key_seek`** — take the pending target, validate the session/quick look/drag,
   send through `seek_video_to`, record the target in `video_key_seek_inflight` and
   `video_key_seek_at`.

5. **`handle_video_event`**
   - `Frame`: clear the ask and the inflight when the sampled position is within
     `SEEK_LANDED_MS` of them; clear the pending only when it equals the landed target; keep
     `view.position_ms` on the ask while it is fresh and the frame is elsewhere, but always
     replace `view.live`.
   - `State`: skip the position write while the ask is fresh, in addition to `scrubbing`.

6. **Clearing** — `stop_video_session` clears all five new fields/task; `flush_video_seek`
   clears the pending, the inflight, the send time and the trailing task before sending the
   release target.

7. **Tests** (`tests_preview_video.rs`)
   - Update `arrow_keys_seek_within_the_video`: advance the clock by
     `KEY_SEEK_INTERVAL + 50 ms` between the five simulated keystrokes so each is a distinct
     tap; keep the five `Seek` expectations.
   - Add `rapid_arrow_seeks_coalesce_into_the_last_target`: five keys with no clock advance →
     one immediate `Seek(10_000)`, position/time at `0`, one pending target; advance
     `KEY_SEEK_TRAIL + 1 ms` → `Seek(0)` and pending cleared.
   - Add `the_bar_keeps_the_asked_spot_until_its_picture_lands`: after a seek, feed `State` and
     `Frame` reports at the old spot; the shown time stays on the ask; a frame at the ask
     clears the ask and writes the frame's time.
   - Keep `dragging_the_seek_bar_seeks_the_picture` as is (release must still end with
     `video_seek_sent/sample == None`).
   - Run the existing footer hint test; it asserts the shown time, not the command count.

8. **Validation**
   - `cargo fmt --all --check`
   - `cargo check -p arke-app --all-targets` (package is `arke-app`; the test target is
     `--bin arke`). Clippy on this tree already fails on existing `-D`/pedantic diagnostics;
     check that the touched files add none.
   - `cargo test -p arke-app --bin arke -- tests::preview_video::<name> -- --nocapture`
   - Re-run the manual hold: `hold-drive.ps1 -Key left -HoldMs 1500` and `-Key right`; expect
     progressive colour changes during the hold and no long settle after release. On the
     long-GOP colour video a single ← must change the picture within ~200 ms.

## Review gates

- The drag release test must still see `video_seek_sent` and `video_seek_sample` as `None`
  after letting go.
- A single arrow press from rest still produces exactly one `Seek`, immediately.
- No new field may hold a strong `Entity`/`Window` reference.

## Rollback

Revert the five fields and the changes to the three functions; the tests are additive. No
protocol or payload change, so a build rollback is enough.

## Result (2026-12-09)

- `cargo check -p arke-app --all-targets` passes. `clippy` on this tree already fails on
  existing `-D`/pedantic diagnostics; the edited files add none.
- The three seek tests pass: distinct taps still seek, a burst is one `Seek` plus a trailing
  one, and the bar holds the asked spot until a frame lands there.
- Manual hold on `seekcolor_hd60_longgop.mp4` (1080p60, GOP 600): during a 1.5 s ← hold the
  picture changed at ~182/336/530/695 ms and reached the start, instead of freezing. A single ←
  from ~21.9 s showed the ~16.8 s picture at 169 ms. On release the picture follows playback
  from the target; the earlier long settle is gone.
- Longer run on a generated 10-minute 1920×1080 60 fps H.264 video (GOP 10 s, 5 MB, ten
  concatenated colour loops), opened at 5:16: a single ← put the bar at 5:10 after 149 ms and
  the picture played on from 5:11 at 0.78 s. A 2 s ← hold walked 5:16 → 5:11 → 5:02 → 4:54 →
  4:50 → 4:45 → 4:36 → 4:29 → 4:24 → 4:20 → 4:11, a frame on every step, with no frozen
  stretch; after release it kept playing around 4:07–4:12. The same build still passes the
  three tests.
- Real-file run on the user's 2-hour 1280×720 H.264 file (7133 s, 1.08 GB, opened from a
  temporary hard link so the original was untouched): paused at 25:00, the picture hash
  changed from `24AFC06D` to `11204CD4` by the first sample 154 ms after one ← and then stayed
  at that frame; the bar read 24:57. Playing, a 2 s ← hold read 25:02 → 24:32 at 0.6 s →
  24:17 at 1.2 s → 23:52 at 1.85 s, a new frame on every step. The temporary folder and
  screenshots were removed afterwards.
- Whole `tests::preview_video` + `tests::quick_look`: 94–97 passed, 3–6 failed, all pre-existing
  flaky/known: the three blur-close tests against `keep_quick_look_on_blur`, `pdf_zoom` (unrelated
  PDF work), and the resume tests seeing a global `SetRate(1.5)` from a parallel speed test.
- Not addressed: a short non-monotonic picture wobble right after a backward seek, seen on the
  colour video. It is upstream of the UI: the host's `playback_position_ms` is a sampled position,
  not frame PTS, and VLC can publish pre-seek pictures under the new epoch. The command flood is
  gone; a remaining single-seek wobble is engine preroll, not queued commands.
