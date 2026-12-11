# Implement — Quick Look video playback stutters the window

Status: code written and checked; awaiting the commit gate (`3.4`).

## Checklist

- [x] `Explorer::look_fills_window()` — `quick_look && preview.is_some() && look_mode.immersive()`,
      false while `closing_quick_look` fades the card out.
- [x] `Explorer::render` — `MediaCache::keep` instead of `drawing` while filled.
- [x] `Explorer::list_body` — empty body while filled (keeps `#file-list`, its focus and handlers).
- [x] `Explorer::render_preview_appearing` — nothing while filled.
- [x] `Pins::keep` (+ `Wishes: Clone`, shared `mark_drawn`) and `MediaCache::keep`.
- [x] `consume_video_events` — one update per batch, newest frame only.
- [x] `DirectXAtlasTextures::push_texture` — a tall texture for a ≥1 MP tile, with a
      one-tile fallback in `allocate`.
- [x] Test: `theater_stops_building_the_list_it_hides` (rows gone in theater, back after).
- [x] Test: `a_view_kept_without_drawing_keeps_its_wishes`.
- [x] Test: `test_video_frames_share_the_texture_they_alternate_in` (WARP; not runnable here —
      `gpui-pre-windows`'s test target hits a pre-existing recursion-limit error).

## Validation

```
cargo check -p arke-app --all-targets
cargo check -p gpui-pre-windows
cargo test -p arke-app --bins -- tests::preview_video
cargo test -p arke-app --bins -- media_budget
```

Results in this session: checks clean (only the pre-existing `vlc.rs` `as`-cast warnings); 98
`preview_video` tests and 14 `media_budget` tests pass (112 together).

Real-window check, not run here (needs the main desktop):

```
set ARKE_FRAME_LOG=C:\temp\frames.log
arke.exe "C:\Users\14244\Downloads\🎬 视频\bandicam 2026-09-04 07-17-49-070.mp4"
:: open Quick Look, press T, compare interval_ms / cpu_ms before and after
```

Expected after the change: `interval_ms` steady near the source frame interval (~33 ms for 30 fps)
with `cpu_ms` well under it; before, both inflate and the window lags.

## Review gates

1. `tests::preview_video` green — the theater/fullscreen/focus tests are the regression net for
   "the list is not built" (they were red when the paper itself was skipped).
2. `media_budget` green — pins survive a kept view and are released when the list asks again.
3. Atlas test compiles where the test target builds; the fallback path keeps today's behaviour if
   the allocator refuses the tall texture.

## Rollback points

- `third_party/gpui-pre-windows/src/directx_atlas.rs` — revert alone: back to a texture per frame,
  everything else stands.
- `crates/app/src/{media,media_budget}.rs` + the two `Explorer` gates — revert together: back to a
  full render under the card.
- `consume_video_events` — revert alone: one picture built per queued frame.
