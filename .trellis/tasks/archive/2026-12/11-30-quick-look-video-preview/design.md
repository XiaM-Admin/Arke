# Technical Design: Quick Look Video Preview

## 1. Architecture & Boundaries

```
  Explorer (UI Thread, GPUI)
    ├── preview_pane (static poster frame + video metadata only)
    └── Quick Look overlay (Space)
          ├── PreviewBody::Video (poster + live frame + meta + VideoUiState)
          ├── Controls UI (play/pause, slider.rs seekbar, time, mute/volume, fallback pill)
          └── Keyboard/Mouse routing (Space closes, P/K play/pause, Left/Right ±5s, M mute)
                   │
                   ▼ (Shell::open_video_player trait boundary; FakeShell in tests)
  WinShell -> video_host client (`crates/app/src/video_host.rs`)
    ├── Spawns `arke.exe --video-host` inside JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    ├── Control channel: stdin/stdout JSON lines (commands & status/metadata events)
    ├── Reader thread: copies frames + builds Arc<RenderImage>, forwards events via flume
    └── Pixel transport: double-buffered named/inherited Windows File Mapping (BGRA32)
                   │
                   ▼
  `arke.exe --video-host` (`crates/app/src/win_video.rs` + host runner)
    ├── Windows Media Foundation (`IMFMediaEngine` + `IMFMediaEngineNotify`)
    ├── WIC `IWICBitmap` frame copy (PBGRA, capped <= 1920x1080, <= 30 fps)
    └── Native Windows audio session inside child process (zero audio IPC)
```

### Layer Responsibilities

1. **`arke-app` Shell Boundary (`crates/app/src/shell.rs`, `crates/app/src/win.rs`, `crates/app/src/tests.rs`)**
   - Add a `VideoPlayerHandle` trait (`Send + 'static`; `control(&self, VideoCommand)`, `close(&mut self)`) and `Shell::open_video_player(&self, path: &Path, options: VideoOpenOptions) -> Result<(Box<dyn VideoPlayerHandle>, flume::Receiver<VideoEvent>), ShellError>`.
   - **Thread contract**: `open_video_player` is called on a spawned background thread, never the UI thread (same contract as `video_thumbnail`; `FakeShell` asserts `!arke_core::fs::is_ui_thread()`). Explorer spawns it via `spawn_thread("video-session", ...)`; the result comes back to the UI thread as a generation-tagged `AppEvent::VideoStarted { gen, path, handle, events }` through the existing `events_tx` channel, and a stale `gen` drops the handle immediately (sends `Close`).
   - `WinShell` delegates to `video_host::open(...)` (out-of-process). `RemoteShell` keeps the trait default (`Err(ShellError::Unsupported)`).
   - `FakeShell` returns a deterministic in-memory `FakeVideoPlayer` so all Quick Look interaction, lifecycle, shortcut, and fallback behaviors are testable under `#[gpui::test]` without Windows media codecs. The fake records commands and drop order for assertions.

2. **Isolated Host Process (`crates/app/src/video_host.rs`, `crates/app/src/main.rs`)**
   - Mirror `thumb_host.rs`: add `--video-host` CLI flag in `main.rs` (`run_shell_host() || run_thumb_host() || run_video_host()`; dispatcher at `main.rs:428`).
   - One active playback host process per active Quick Look session, killed cleanly on close/switch, bound to a Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) so no orphaned audio/decoder process survives if Arke exits.
   - `video_host` runs `IMFMediaEngine` on an MTA worker thread in the child process, handles decode/A-V sync/audio output/seek/volume/mute, and writes latest scaled BGRA32 frames into shared memory.

3. **Explorer Preview & Quick Look UI (`crates/app/src/explorer_preview.rs`, `crates/app/src/explorer.rs`)**
   - Introduce `PreviewBody::Video(VideoView)` with `poster: Option<Arc<RenderImage>>`, `live: Option<Arc<RenderImage>>`, `meta: Option<VideoMeta>` and `state: VideoUiState` (`Starting | Playing | Paused | Ended | Unsupported`), plus `PreviewData::VideoPoster { poster }` for the background load result.
   - **Session ownership**: the live session (`gen`, `Box<dyn VideoPlayerHandle>`, event receiver) lives on `Explorer` (`video_session: Option<...>`), never inside `Preview`. `Explorer::sync_video_session(cx)` is the single start/stop entry: stop (drop handle → immediate `Close`, audio silenced) whenever `!self.quick_look` or the preview is no longer an eligible video; start (spawn thread → `open_video_player`) when `self.quick_look` is true for an eligible local/SMB, non-cloud, `size > 0` `FileKind::Video` and no session/start is in flight. It is called from `toggle_quick_look` (both branches), from `handle_preview` after `PreviewData::VideoPoster` lands, and from `set_preview` (stop before replacing the preview).
   - Side Preview Pane reads only static `poster` and `meta` (when already known from a playback earlier in this preview session), never starting playback.
   - Quick Look shows the static poster (or pulsing placeholder) until the first live frame/metadata arrives; a late `poster` result never overwrites a live frame, `meta` or `state`.

---

## 2. Data Flow & Contracts

### 2.1 Video Source Eligibility Contract

Evaluated in `explorer_preview.rs` (`load` / `sync_video_session`):

| Condition | Behavior |
|---|---|
| `entry.is_cloud_placeholder()` | `PreviewBody::Cloud` (never read/download) |
| `arke_core::remote::is_remote(path)` (`sftp://`, `dav://`, `https://`, `mtp://`) | `PreviewBody::Nothing` (unchanged: `RemoteShell::video_thumbnail` already returns `Ok(None)`) |
| `entry.size == 0` | `PreviewBody::Nothing` |
| Local / UNC (`C:\...`, `\\server\share\...`) `FileKind::Video` | Side pane: `PreviewBody::Video` with static `video_thumbnail` poster and `meta` only if known from an earlier playback. Quick Look: `sync_video_session` starts the host and shows the poster until the first live frame. |

**Metadata decision (resolved)**: no separate property probe this phase. `VideoMeta` (`width`, `height`, `duration_ms`, `has_audio`) is learned only from the host's `Ready` event and cached on the current `VideoView`; `look_meta`/`preview_details` show resolution/duration only when `meta` is present (PRD's "when known"). A side pane opened on a fresh item therefore shows no dimensions/duration.

### 2.2 Host Control & Shared-Memory Protocol (`video_host.rs`)

- **Shared Memory Buffer**:
  - Header + 2 frame slots (`SLOT_COUNT = 2`), sized for max `1920 * 1080 * 4` bytes per slot (~16.6 MB total), created once per host session via `CreateFileMappingW(INVALID_HANDLE_VALUE, ...)`.
  - Header fields (atomic): `write_seq: u64`, `active_slot: u32`, `width: u32`, `height: u32`, `stride: u32`, `pts_ms: u64`.
  - Writer writes into `1 - active_slot`, publishes `width/height/stride/pts_ms`, fence + updates `active_slot` and increments `write_seq`. The host delivers at most 30 frames/s (coalescing source frames; typical sources are 24–30 fps anyway).
  - The parent's **reader thread** (spawned when the session starts) checks `write_seq`, copies from `active_slot`, verifies `write_seq` did not change during the copy (retries once on a torn read), and converts the BGRA buffer with `media::bgra_to_render_image` **off the UI thread**. Straight from WIC `PBGRA`, no channel swap is needed.
- **Control Commands (Parent stdin -> Child)**:
  - `Open { path, max_w, max_h, autoplay: true, volume: f32, muted: bool }`
  - `Play` | `Pause` | `Seek { position_ms: u64 }` | `SetVolume { volume: f32 }` | `SetMuted { muted: bool }` | `Close`
- **Status Events (Child stdout -> Parent)**:
  - `Ready { duration_ms: u64, width: u32, height: u32, has_audio: bool }`
  - `State { playing: bool, ended: bool, position_ms: u64 }`
  - `Frame { seq: u64, position_ms: u64 }` (≤ 30 fps, coalesced: the reader thread always reads the latest slot and forwards `VideoEvent::Frame { image: Arc<RenderImage>, position_ms }` to the UI; the UI thread only swaps the `Arc` and retires the old frame via `drop_image_later`)
  - `Error { reason: String }` (codec missing, invalid container, I/O error)

### 2.3 Video Frame Sizing & Memory Management

- `IMFMediaEngine::TransferVideoFrame` scales the video directly onto a target `IWICBitmap` (`GUID_WICPixelFormat32bppPBGRA`, the primary path — plain COM/WIC, no D3D11 device manager) fitted inside `(max_w, max_h)` capped at `1920x1080` (keeping aspect ratio, even dimensions when possible). A D3D11 `ID3D11Texture2D` staging readback is a later optimization only if the WIC path misses the frame budget; it is not part of this phase.
- Each new `Arc<RenderImage>` handed to `VideoView.live` replaces the previous frame, and the old frame is immediately passed to `crate::media::drop_image_later(old, cx)` (`crates/app/src/media.rs:895`) so GPU texture memory stays bounded (~1 frame in the GPU atlas).
- Note on `RenderImage` creation: `media::to_render_image` swaps R/B for RGBA->BGRA; since `TransferVideoFrame` already outputs BGRA, we add a direct `bgra_to_render_image(width, height, bgra)` helper in `media.rs` to avoid redundant per-frame R/B swapping.

### 2.4 Playback State Machine & Lifecycle

1. **Open Quick Look on video (`Space`)**:
   - `toggle_quick_look` sets `self.quick_look = true` and calls `sync_video_session(cx)`. If the preview is still loading, `handle_preview` calls it again once `PreviewData::VideoPoster` lands (generation-guarded, so playback starts exactly once per open).
   - `sync_video_session` spawns `spawn_thread("video-session", ...)` → `shell.open_video_player(path, VideoOpenOptions { autoplay: true, muted: prefs::video_muted(), volume: prefs::video_volume(), max_w, max_h })`; the result returns as `AppEvent::VideoStarted { gen, .. }` (see 1.1). The poster loads through the existing `load()` background path in parallel.
   - Opening on an item whose preview is already loaded (the common case: side pane was showing it) must still start playback — that is exactly the hook above; `toggle_quick_look` triggers no implicit reload.
2. **Playing / Paused / Ended**:
   - `Ready { duration_ms, width, height, has_audio }` fills `VideoView.meta`; `look_meta`/`preview_details` show them from then on.
   - While playing, the host emits `Frame` events (≤ 30 fps, coalesced to the latest slot); the UI updates the stage image and the progress bar (not while scrubbing).
   - `State { playing, ended, position_ms }` drives the button/timeline. On `Ended`, playback holds the last frame; Play (`P`, `K`, stage click, button) sends `Seek { 0 }` then `Play`.
3. **Scrubbing (`slider.rs`)**:
   - Reuses `crate::slider::slider`: while dragging, the slider thumb follows the pointer and UI-side position updates are paused; on release, one `Seek { position_ms }` is sent (no throttled mid-drag seeks this phase). A click on the track seeks once.
4. **Immediate Stop on Close / Switch / Deactivate**:
   - `toggle_quick_look(cx)` on `true -> false` calls `sync_video_session(cx)` **immediately**, which sends `Close` and drops the handle (audio silenced at once) before the `Leaving` fade starts; the last `live` image stays in `VideoView` so the ghost fades without popping. The fade is 120 ms (`motion::EXIT`) + 40 ms grace.
   - `after_quick_look(cx)` (post-fade): if `!self.preview_pane`, `set_preview(None, cx)`; otherwise keep `PreviewBody::Video` with `live: None`, the `poster` for display (poster when present; else keep the last frame as a one-off still that is dropped on the next preview change), and `meta`/`state` retained so the pane keeps its details.
   - Switching item (`↑`/`↓` → `set_preview`), navigating (`navigate` → `close_quick_look`), window deactivation (`observe_window_activation` at `explorer.rs:1229` → `close_quick_look`), or closing tab/window (`Drop` on the session struct) all stop the session synchronously; `Drop` sends `Close` best-effort and the job object guarantees child exit.
   - Keyboard `Enter` keeps the existing `open_selected` path (opens the item; playback then stops through the window-deactivation close path). Footer `Enter` keeps `look_open`, which closes Quick Look first.
5. **Fallback on Error / Hang / Crash**:
   - Open timeout (5 s for local paths, 8 s for UNC/SMB), child crash (pipe/stdout EOF before `Ready`), or an `Error { reason }` event:
     - Stops and drops the failed session; sets `VideoView.state = Unsupported` (drop is idempotent, `Close` may be skipped when the pipe is already gone).
     - If `poster` exists, the stage shows the poster with a subtle unsupported-playback pill (localized `"Cannot play this video format internally"`) and the usual Open button semantics.
     - If there is no poster either, degrade to `PreviewBody::Nothing` (large video icon + type/size + Open button).

---

## 3. UI Layout & Keyboard Integration

### 3.1 Quick Look Video Stage & Controls (`explorer_preview.rs`)

- **Stage (`quick_look_body`)**:
  - Uses the existing dark stage (`look_backdrop` returns `theme::stage()` for `PreviewBody::Video`, like images/PDF).
  - Draws the `live` frame (else `poster`, else the pulsing `media_loading` placeholder) fitted centered with aspect ratio preserved; **no image click-zoom** — clicking the stage toggles Play/Pause (or replays when ended). The stage click handler lives on the non-occluded area; the control bar `.occlude()`s its own clicks.
- **Floating Playback Control Bar (`floating(...)` style at bottom of stage)**:
  - Play / Pause / Replay button (Replay reuses the existing `Icon::Refresh`; only `play.svg`, `pause.svg`, `volume.svg`, `volume-mute.svg` are new).
  - Current time (`MM:SS` / `H:MM:SS`) + seekable progress slider (`slider.rs`) + total duration, with `--:--` placeholders until `meta` arrives.
  - Mute button (`M`) + compact volume slider (`0.0..=1.0`). **Decision (resolved)**: both live in session-scoped `prefs.rs` atomics (`video_volume` as `AtomicU32` f32 bits defaulting to `1.0`; `video_muted: AtomicBool` default `false`), exactly like `PREVIEW_W`/`PREVIEW_SPLIT`; no `settings.json` persistence this phase (PRD only requires remembering across videos, and the existing split is: `settings.rs` = saved to disk, `prefs.rs` = per-run UI state).
  - Zoom projections must exclude `PreviewBody::Video`: `doc_zoom_chip` (`explorer_preview.rs:2810`) returns `None` for it, and both `look_zoom_wheel` (`explorer_preview.rs:3888`) and `look_zoom_key` (`explorer_preview.rs:3927`) early-return for Video so the wheel / Ctrl± neither changes document zoom nor shows the zoom chip.
- **Header Metadata (`look_meta`) & Details (`preview_details`)**:
  - With `meta` known: add `width × height` and `duration` (formatted `MM:SS` / `H:MM:SS`) to `look_meta` and `preview_details` (new `preview.duration` locale key, new `format_duration` helper).
  - Without `meta`: no dimensions rows (the thumbnail frame's size is not the video's — keep the existing suppression in `look_meta`/`preview_details`).
- **Footer Key Hints (`quick_look_footer`)**:
  - For Video show `↑ ↓` Move, `P / K` Play/Pause, `← →` Seek (always, not only when paged), `Enter` Open, `Esc` Close (subject to `width >= look_hints_min_w()`, reusing `key_cap`; labels from `preview.ql_key_*` keys).

### 3.2 Keyboard Handling (`explorer.rs`)

- **`Space`**: `on_list_key_down` -> `space_preview` -> `toggle_quick_look`. When `self.quick_look` is `true`, `Space` closes Quick Look immediately and stops video playback. The existing typeahead guard at `explorer.rs:4187` (`!self.typeahead.is_typing(..)`) applies to every preview type; do not change it. Tests use `simulate_keystrokes("down space")`.
- **`Esc`**: `escape` (`explorer.rs:3757`) closes Quick Look via `toggle_quick_look` before filter/search handling; playback stops through the same close path.
- **`Enter` (resolved)**: keyboard `Enter` is `open_selected` (`explorer.rs:3774`) → `open_index` → `open_file`; it does **not** close Quick Look today for any preview type. No change: the opened app takes focus and window deactivation (`explorer.rs:1229` → `close_quick_look`) stops playback. The footer `Enter` button keeps `look_open`, which closes Quick Look first.
- **`←` / `→`**: In `move_left` / `move_right` (`explorer.rs:3469` / `:3482`), add `if self.seek_quick_look_video(-5_000, cx) { return; }` / `+5_000` right alongside `turn_pdf_page(...)`, so `←`/`→` seek ±5 s instead of moving the grid/tree selection while Quick Look shows a video. The seek helper returns `false` (key passes through) when Quick Look is closed, the body isn't Video, or no session is active.
- **`P` / `K` / `M`**: In `on_list_key_down` (`explorer.rs:4160`), after the Space branch and BEFORE `self.typeahead.input(...)`:
  - When `self.quick_look && self.has_active_video_preview()` (the handler already returns early for Ctrl/Alt/Platform modifiers):
    - `"p"` / `"k"` (case-insensitive) -> toggle play/pause (replay when ended), `cx.stop_propagation(); return;`
    - `"m"` (case-insensitive) -> toggle mute, `cx.stop_propagation(); return;`

---

## 4. Compatibility, Trade-offs & Rollback

- **Preferences Persistence (resolved)**: `video_volume` (`f32`, default `1.0`) and `video_muted` (`bool`, default `false`) live only as session-scoped `prefs.rs` atomics (same tier as `PREVIEW_W`). They persist across videos, items and tabs for the run; they are not written to `settings.json` this phase.
- **New SVG Icons (`crates/app/assets/icons/` + `assets.rs`)**: Add minimal 16×16 stroke icons matching `close.svg` (`stroke-width="1.3"`): `play.svg`, `pause.svg`, `volume.svg`, `volume-mute.svg`. Replay reuses the existing `Icon::Refresh`. Register them in the `icons![...]` macro in `assets.rs`.
- **i18n (`crates/app/locales/app.yml`, the only locale file)**: Add keys for video tooltips, footer play/seek hints, the duration detail label, and the unsupported-playback pill: `preview.duration`, `preview.ql_key_play`, `preview.ql_key_seek`, `preview.video_play`, `preview.video_pause`, `preview.video_replay`, `preview.video_mute`, `preview.video_unmute`, `preview.video_unsupported`.
- **Frame path performance**: a 1920×1080 BGRA frame is ~8.3 MB; a full cycle is a shared-memory copy plus `image::Frame`/`RenderImage` construction (both on the reader thread) plus a GPU upload on the UI thread. At 30 fps that is ~500 MB/s of memory traffic, so the design caps the host at 30 fps, fits the render target to the stage (≤ 1920×1080), and always reads only the latest slot (no queue). A dedicated D3D11 zero-copy path is out of scope.
- **Trade-offs**:
  - Out-of-process `IMFMediaEngine` + shared-memory frames instead of a zero-copy DirectComposition swapchain inside GPUI: isolated crashes/hangs, full GPUI rounded-card compositing, and headless testability — at the cost of the per-frame copies above.
  - Because no third-party codecs are bundled, containers/codecs missing Windows Media Foundation decoders (e.g., DTS audio or exotic MKV/FLV codecs on clean Windows) gracefully fall back to the static thumbnail + Open button.
- **Rollback**:
  - Video playback is isolated behind `PreviewBody::Video`, `video_host.rs`, and `Shell::open_video_player`. Reverting the `FileKind::Video` branch in `load()` back to `PreviewData::Image` via `video_thumbnail` immediately restores prior behavior without touching thumbnails, file ops, or other preview types.
