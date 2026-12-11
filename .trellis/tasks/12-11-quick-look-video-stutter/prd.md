# Quick Look video playback stutters the window

## Goal

Playing a video in Quick Look — especially a long one — stutters the whole window, not just the
picture: the UI falls behind the video's frame rate. Make playback cost only what is on screen,
and stop the GPU atlas from rebuilding a texture for every frame.

## Requirements

### Observed

- A 16-hour 1080p30 recording (≈6.7 GB, ≈930 kbps) in Quick Look: the video stutters and the
  window does too — menus, list and controls all lag, in the plain card and in theater/fullscreen.
- The picture itself is decoded by the video host in its own process (`vlc.rs`, `video_host.rs`);
  what runs on the UI thread per frame is the handoff: shared-memory copy → `RenderImage` →
  sprite-atlas tile → paint.

### What the UI does per frame today (the cost)

1. `handle_video_event(Frame)` replaces the live picture and calls `cx.notify()`, so the **whole
   window** re-renders at the video's frame rate, including everything the Quick Look card covers.
2. In theater/fullscreen the card is the window (`LookMode::immersive`, opaque `theme::overlay()`),
   so the file list, the preview pane, the tab strip and the sidebar are all rebuilt and painted
   under an opaque layer — work nobody can see.
3. Every frame is a new `ImageId`; the sprite atlas has no update path, so each frame is a
   first-insert: allocate a tile, upload, and free the previous tile. The old picture is dropped
   before the next frame is painted, which leaves its texture empty — so the driver creates a
   ~15 MB texture and frees another **for every frame of playback**.
4. A burst of queued `Frame` events (the UI behind) is applied one picture at a time: every one
   copied, uploaded and dropped, though only the last can still be on screen.

### What this task changes

- While the card fills the window, the list body and the preview pane are not built. The paper,
  the list's own element (its focus and key handlers) and the toasts stay: keys keep working and
  the list keeps its scroll position.
- What the hidden list wanted from the media cache stays wanted (`MediaCache::keep`), so its
  thumbnails are not evicted during playback and are still decoded when the card goes.
- A frame burst is coalesced: only the newest frame of a batch is built, the rest are dropped
  before anything is copied or uploaded.
- A large tile gets an atlas texture tall enough for the two pictures that are in the air at
  once (the one being drawn and the one that replaced it), so consecutive frames take turns in
  one texture instead of the driver creating and freeing one per frame.

### Constraints

- No new dependency; no hardware decode (D3D11VA) and no zero-copy path in this task.
- The video host protocol (`PROTOCOL`, frame layout) does not change.
- The list's focus, key bindings, scroll position and thumbnails must survive entering and
  leaving theater/fullscreen.
- The atlas change must degrade to today's behaviour if the allocator refuses the taller
  texture.

## Acceptance Criteria

- [ ] In theater/fullscreen with a video playing, `row-*` elements are not in the drawn tree;
      with the plain card they are (`theater_stops_building_the_list_it_hides`).
- [ ] The media cache keeps a hidden view's wishes: `keep` then `end_frame` reports no change and
      pins stay (`a_view_kept_without_drawing_keeps_its_wishes`).
- [ ] Leaving Quick Look (or theater) brings the list back with its scroll position and focus
      (`t_fills_the_window_and_gives_the_card_back`, `escape_unwinds_fullscreen_then_theater`).
- [ ] All `tests::preview_video` tests pass (98 with the new one).
- [ ] `cargo check -p arke-app --all-targets` and `cargo check -p gpui-pre-windows` are clean.
- [ ] The atlas serves a whole video from one texture:
      `test_video_frames_share_the_texture_they_alternate_in` (WARP; the `gpui-pre-windows` test
      target does not build on this toolchain — pre-existing recursion-limit error in
      `directx_renderer.rs`, unrelated to this task).

## Notes

- Measured numbers are still missing: the frame probe (`ARKE_FRAME_LOG=<file>`, per-frame
  `interval_ms`/`cpu_ms`) has not been run against a real window in this session (GUI automation
  needs the main desktop, which was not authorised). Verify on a real window before claiming a
  number.
- Out of scope, for a later task: updating an atlas tile in place (`AtlasBackend::update`) instead
  of inserting a new tile; a custom video element; D3D11VA hardware decode with a shared texture.
