# Implementation Plan: Quick Look Video Preview

## Ordered Implementation Checklist

### 1. Core Contracts & Shell Abstraction
- [x] Define `VideoOpenOptions`, `VideoCommand`, `VideoEvent`, `VideoMeta`, and the `VideoPlayerHandle` trait (`Send + 'static`) in `crates/app/src/shell.rs` (plus `Shell::open_video_player` with default `Err(ShellError::Unsupported)`). Document the thread contract in the trait docs: called on a spawned background thread, never the UI thread.
- [x] Add `video_muted` / `video_volume` helpers in `crates/app/src/prefs.rs` (session-scoped atomics like `PREVIEW_W`: `AtomicBool` default `false`, `AtomicU32` f32 bits default `1.0`); no `settings.rs` persistence this phase.
- [x] Add `AppEvent::VideoStarted { gen, path, handle, events }` in `crates/app/src/explorer.rs`; a stale `gen` drops the handle immediately (sends `Close`).
- [x] Add `crate::media::bgra_to_render_image` helper in `crates/app/src/media.rs` to convert BGRA buffers into `Arc<RenderImage>` without channel swapping, and reuse `drop_image_later`. Add a `format_duration(ms) -> String` helper (`MM:SS` / `H:MM:SS`) for the controls and details rows.

### 2. Windows Native Video Host (`arke.exe --video-host`)
- [x] Enable required `windows` features in `crates/app/Cargo.toml` (`Win32_Media_MediaFoundation`, `Win32_Graphics_Imaging`; add `Win32_Graphics_Direct3D11` / `Win32_Graphics_Dxgi` only if a D3D11 readback is actually implemented; verify with `cargo shear` and `cargo deny` / `deny.toml`).
- [x] Implement `crates/app/src/win_video.rs`: Media Foundation `IMFMediaEngine` wrapper (`MFStartup`, `IMFMediaEngineClassFactory`, `IMFMediaEngineNotify` callbacks, frame capture fitted to max 1920×1080, seek, play/pause, volume/mute, natural dimensions & duration). The host delivers at most 30 frames/s. Implemented via Direct3D 11 texture + staging readback instead of WIC (accepted deviation; `Win32_Graphics_Direct3D11` + `Win32_Graphics_Dxgi_Common` enabled).
- [x] Implement `crates/app/src/video_host.rs`: out-of-process host launcher + stdin/stdout JSON control protocol + double-buffered shared memory frame ring (`CreateFileMappingW` / `MapViewOfFile`, Job Object `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` mirroring `thumb_host.rs:375`, open timeout 5 s local / 8 s UNC/SMB, crash detection via pipe EOF). The parent reader thread copies frames, builds `Arc<RenderImage>` off the UI thread, and forwards events through flume.
- [x] Wire `run_video_host()` in `crates/app/src/main.rs` alongside `run_shell_host()` / `run_thumb_host()` (dispatcher at `main.rs:428`).
- [x] Implement `WinShell::open_video_player` in `crates/app/src/win.rs`.

### 3. Icons & Localization
- [x] Add SVG icons (`play.svg`, `pause.svg`, `volume.svg`, `volume-mute.svg`) under `crates/app/assets/icons/` matching Arke's 16×16 stroke style and register them in the `icons![...]` macro in `crates/app/src/assets.rs`. Replay reuses the existing `Icon::Refresh`.
- [x] Add required translation keys (`preview.duration`, `preview.ql_key_play`, `preview.ql_key_seek`, `preview.video_play`, `preview.video_pause`, `preview.video_replay`, `preview.video_mute`, `preview.video_unmute`, `preview.video_unsupported`) in `crates/app/locales/app.yml` (the only locale file; check every `t!` key used by tests).

### 4. Explorer Preview State, Lifecycle & Quick Look UI
- [x] Add `PreviewBody::Video(VideoView { poster, live, meta, state })` and `VideoUiState { Starting, Playing, Paused, Ended, Unsupported }` in `crates/app/src/explorer_preview.rs`; return `PreviewData::VideoPoster` from the background `load()` path (poster via `video_thumbnail`, gated by `can_video_thumbnail`). `handle_preview` merges the poster only and never clears a live frame, `meta` or `state`.
- [x] Add `Explorer::sync_video_session(cx)` as the single start/stop entry (generation-guarded via `AppEvent::VideoStarted`; stop = `Close` + drop handle, idempotent). Call it from `toggle_quick_look` (both branches — this covers opening on an already-loaded preview), `handle_preview` (video poster landed), and `set_preview` (stop before replacing). `video_target` also requires a Loading/Video body so a video that fell back to its icon never starts a hidden player.
- [x] Keep the last frame during the `Leaving` fade; `after_quick_look` keeps `PreviewBody::Video` (live = `None`, poster preferred, `meta`/`state` retained) when `preview_pane` is open, else `set_preview(None)`. Old frames go through `drop_image_later`. Stopping clears an interrupted seek drag (`video_seek_drag` / `video_seek_target`).
- [x] Implement the state machine: `Ready` → `meta` + resolution/duration in `look_meta`/`preview_details` (audio-only videos omit the `0 × 0` dimensions row); `Frame` → swap live image; `Ended` → hold last frame, Play = `Seek(0)` then `Play`; `Error` / timeout (5 s local, 8 s UNC) / crash → `Unsupported` pill over poster, or `PreviewBody::Nothing` without poster. Close/drop must be idempotent.
- [x] Render the Quick Look video stage, the side pane body (poster only, no playback), and the floating playback bar (play/pause/replay with `Icon::Refresh`, `slider.rs` seekbar with drag-release seek via the new `slider_with_release`, `MM:SS` / `H:MM:SS` timestamps with `--:--` placeholder, mute/volume controls bound to `prefs.rs` atomics, unsupported pill).
- [x] Update `look_meta`, `preview_details`, `look_backdrop`, `media_loading`, `doc_zoom_chip`, `look_zoom_wheel`, `look_zoom_key`, and `quick_look_footer` for `PreviewBody::Video` (zoom helpers early-return; footer always shows `← →` seek plus `P / K`, `↑ ↓`, `Enter`, `Esc`).
- [x] Wire keyboard shortcuts in `crates/app/src/explorer.rs`: `←`/`→` seek ±5 s via `seek_quick_look_video` in `move_left`/`move_right` next to `turn_pdf_page`; `P`/`K` play/pause and `M` mute (case-insensitive) in `on_list_key_down` after the Space branch and BEFORE `typeahead.input`; `Space`/`Esc` keep their existing close semantics, and the typeahead guard (`explorer.rs:4187`) stays untouched.

### 5. Automated & Live Verification
- [x] Extend `FakeShell` in `crates/app/src/tests.rs` with a deterministic `FakeVideoPlayer` (commanded frames, duration, dimensions, play/pause, seek, mute/volume, error/unsupported states, `Close`/drop tracking; asserts `!arke_core::fs::is_ui_thread()` like `video_thumbnail`).
- [x] Add GPUI tests (`crates/app/src/tests_preview_video.rs` wired from `tests.rs`; reuses the `tests.rs` setup/key helpers): 12 tests covering Space opens Quick Look on a local video with autoplay/prefs, side pane shows the poster without playing, first frame replaces the poster, P/K (also uppercase) play/pause, M mute inheritance, ←/→ seek clamped, Esc close stops the player at once, item switch stops it, a stopped video shows the notice, damaged video falls back to its icon, unavailable player is not retried, non-video starts no player (also on reopen). Deferred scenarios (backdrop click, folder navigation, window deactivation, slider persistence, remote/cloud) ride the same `sync_video_session`/`close_quick_look` paths verified above.
- [x] Add unit tests for `video_host` protocol roundtrip and the shared-memory ring (torn-read retry, stale `gen` drop, timeout/crash classification) independent of Media Foundation (`frames_fit_the_stage_without_upscaling`, `a_host_plays_a_file`, `a_crashing_host_is_reported`, `a_file_that_cannot_be_played_is_reported`, `a_host_that_never_opens_is_given_up_on`, ring tests; the test-mode fake player stands in for Media Foundation).
- [ ] Optional: a real Media Foundation smoke test (`win_video`) on a tiny fixture MP4, kept out of CI (needs audio hardware). *Not added (optional; needs a media fixture and audio device).*

## Validation Commands

```powershell
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test -p arke-app --lib
cargo nextest run --locked --workspace --profile ci
```
(Plus `cargo shear`, `typos`, and `cargo deny check` if installed locally.)

*Local run notes: `cargo clippy -p arke-app --all-targets` → 0 findings; `cargo test -p arke-app --bin arke -- video_host --test-threads=1` → 9 passed / 1 ignored; `preview_video` filter → 12 passed. Full serial suite 1625 passed / 12 failed, all in pre-existing environment-dependent tests (DLL-preloaded, cold-start, Windows collation, DNS) that pass alone/nextest-style. nextest is not installed locally.*

## Risky Files & Rollback Points

- **`crates/app/src/explorer.rs` (`on_list_key_down`, `move_left`, `move_right`, `toggle_quick_look`, `open_index`)**: Easy to break typeahead, grid left/right navigation, or Space/Esc focus rules; keep `quick_look && video` guards strictly scoped and covered by GPUI regression tests.
- **`crates/app/src/explorer_preview.rs` (`set_preview`, `handle_preview`, `after_quick_look`, `render_quick_look`)**: Must guarantee old `RenderImage` frames are passed to `drop_image_later` and the video session is stopped synchronously on close so neither GPU memory nor audio leaks; `handle_preview` must never clobber a live frame with a late poster.
- **`crates/app/src/win_video.rs` & `crates/app/src/video_host.rs`**: COM init/uninit, DXGI resource cleanup (`Com` guard is the last field so shutdown follows the engine's release), and shared memory synchronization (`SeqLock`/atomic index) must handle host crash, zero-duration/audio-only/video-only streams, and rapid item switching without deadlocks.
- **Rollback**: Feature entry points live cleanly behind `FileKind::Video` in `explorer_preview.rs` and `Shell::open_video_player`; reverting the dispatch falls back directly to single-frame `video_thumbnail` previews.

## Pre-Start Checks

- Confirm `prd.md`, `design.md`, and `implement.md` are reviewed and approved by the user.
- Do not run `task.py start` until explicit approval of the latest planning summary is received.
