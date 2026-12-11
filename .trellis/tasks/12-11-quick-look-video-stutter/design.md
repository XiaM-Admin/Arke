# Design — Quick Look video playback stutters the window

## Boundary

Three layers, three independent costs; each is addressed where it lives.

| Layer | Cost per frame | Where the fix is |
|---|---|---|
| Element tree | Whole window re-rendered on every `cx.notify()` | `Explorer` skips the content under the card |
| Media cache | Wishes of a view that stops drawing are dropped | `Pins::keep` / `MediaCache::keep` |
| GPU atlas | A new tile per frame → a new texture per frame | `DirectXAtlasTextures::push_texture` sizes for two |
| Event channel | Every queued frame built, only the last shown | `consume_video_events` coalesces |

## 1. What is not built under the card

`LookMode::immersive()` draws the card at the window's size with an opaque `theme::overlay()`
background, and `Anchored` positions it at the window's origin, so it covers the pane's paper, the
tab strip and the frame's sidebar. Two subtrees are the expensive ones and are dropped:

- `Explorer::list_body` — the rows/tiles, and with them `media_for`'s `want` calls for the visible
  range and a page either side.
- `Explorer::render_preview_appearing` — the preview pane (an image or a poster, plus its panel).

Deliberately kept:

- The `#file-list` element itself. It carries `track_focus(&self.list_focus)` and ~40
  `on_action` handlers (selection, open, Escape, the look keys). Removing it drops the focus with
  it, and every key in the window stops matching — the first version of this patch did exactly
  that and `t_fills_the_window_and_gives_the_card_back` caught it (the second `t` did nothing).
- The paper, the pane row, the column header and the toast stack: a few dozen small boxes, no
  text shaping, no images. Toasts still land.
- The title row, tab strip and sidebar in `Workspace`: they are above/beside the card and small;
  skipping them needs a "no page is open" condition that is not worth the risk here.

Predicate: `Explorer::look_fills_window()` = `quick_look && preview.is_some() && look_mode
.immersive()`. `quick_look` is already `false` while the card fades out (`closing_quick_look`), so
the list is drawn again for the fade — the veil is translucent and the list must be under it.

## 2. Keeping the hidden list's pictures

`Pins::end_frame` unpins a view that drew and asked for nothing; the hidden list asks for nothing,
so its thumbnails would be evicted mid-playback and re-decoded when the card goes (visible flash).

`MediaCache::keep(window, view)` marks the view as drawing and copies **last frame's wishes**
verbatim (`Pins::keep`, `Wishes: Clone`). `same_lists` then reports no change, so nothing is
re-pinned, nothing evicted, and `keep` costs a clone of two `Vec<Vec<MediaKey>>` per frame — a few
hundred keys at most, no pixels.

`drawing` and `keep` share `mark_drawn`; `keep` with no previous wishes behaves like a view that
asked for nothing (harmless).

`keep` is only correct while **nothing else in that view's frame asks for media**. That is why the
preview pane is dropped in the same change: while filled, the only other `want` caller is gone.

## 3. One texture for a video

`RenderImage` is immutable and every frame is a new `ImageId`, so the atlas insert path is taken
for every frame. The tile for the frame being replaced is freed before the next frame is painted
(`drop_image_later` → `cx.defer` → end of the update that received the frame), which leaves its
texture with `live_atlas_keys == 0`; `remove` then drops the texture and `push_texture` creates
another. Creating and freeing a ~15 MB texture per frame is the most expensive thing on the UI
thread during playback.

Fix, in the platform layer only: a tile of at least `BIG_TILE_PIXELS` (1 MP) gets a texture twice
its height (clamped to 16384). Two consecutive frames then occupy the two halves of one texture:
at `remove` time the other tile is still referenced, so the texture survives and the next
`UpdateSubresource` writes into the free half. Steady state: one texture, one upload per frame.

Why not `AtlasBackend::update` (tile in place)? It needs a new trait method, `AtlasState::update`,
`SpriteAtlas::update`, `Window::update_image_tile` and `RenderImage` with a stable id — a far
larger change in vendored code with no way to look at the result here. Recorded as follow-up.

Why not keep unreferenced textures around? A parked texture would be visible to `allocate`, and
thumbnails would carve tiles out of the video's texture, fragmenting it. Sizing for two keeps the
texture fully used by the two frames.

Fallback: if the taller texture does not take the tile (`etagere` refusal), `allocate` retries
with a one-tile texture, i.e. today's behaviour. Worst case is a wasted texture, never a missing
picture.

## 4. Frame bursts

`consume_video_events` drains the channel per wakeup and applies the batch in one entity update:
all non-frame events in order, and only the **last** `Frame` (`rposition`). Earlier frames of the
batch are handed to `drop_image_later` without ever being turned into a `RenderImage` by the atlas
— they are dropped before `paint_image` can insert them.

Side effect: one `cx.notify()` per batch instead of one per event, so a backlog cannot queue more
renders than there are frames to show.

## Compatibility / rollback

- Protocol and host untouched: a user can run an old host with a new UI.
- Each part is independent: reverting `directx_atlas.rs` alone returns to per-frame textures;
  reverting `media.rs` / `media_budget.rs` / the two `Explorer` gates restores full rendering.
- Changeset: `patch`.
