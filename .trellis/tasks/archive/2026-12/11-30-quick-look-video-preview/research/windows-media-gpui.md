# Research: Windows-Native Video Playback in GPUI

## 1. GPUI Rendering Constraints (Verified in `third_party/gpui-pre`)

- `gpui-pre` `0.3.11` `Surface` element (`third_party/gpui-pre/src/elements/surface.rs:1-41`) is `#[cfg(any(target_os = "macos", target_os = "ios"))]` (`CVPixelBuffer` only) and is a no-op on Windows.
- On Windows, GPUI renders pixel images via `Arc<gpui::RenderImage>` (`crates/app/src/media.rs:392-399` converts RGBA -> BGRA into `image::RgbaImage` + `image::Frame`, passed to `RenderImage::new`).
- Replacing an image frame requires retiring the previous `Arc<RenderImage>` with `crate::media::drop_image_later(old, cx)` (`crates/app/src/media.rs:895`) so GPU atlas textures do not leak across frames.
- Keeping video rendering inside GPUI via `RenderImage` avoids Win32 child-HWND airspace conflicts, preserving Quick Look's rounded modal card, backdrop dim/fade animations (`Leaving::start`), and floating GPUI overlay controls (`floating()`, `slider.rs`), while also keeping headless `#[gpui::test]` coverage intact.

## 2. Windows-Native Media APIs Available in `windows = "0.62.2"`

Verified in `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/windows-0.62.2/`:

- **`Win32_Media_MediaFoundation` (`IMFMediaEngine`)**:
  - `MFStartup`, `IMFMediaEngineClassFactory`, `IMFMediaEngine`, `IMFMediaEngineEx`, `IMFMediaEngineNotify`.
  - Supports hardware-accelerated playback, A/V sync, audio output via system audio session, seeking (`SetCurrentTime`), mute (`SetMuted`), volume (`SetVolume`), natural video dimensions, and duration.
  - `IMFMediaEngine::TransferVideoFrame` renders the current video frame into an `IWICBitmap` (`Win32_Graphics_Imaging`) or `ID3D11Texture2D` (`Win32_Graphics_Direct3D11`), producing BGRA pixels ready for shared memory / `RenderImage`.
  - Works in standard Win32 desktop processes on arbitrary local and UNC (`\\server\share`) paths without WinRT `StorageFile` path-broker restrictions.
- **`Media_Playback` (`Windows.Media.Playback.MediaPlayer`)**:
  - `IsVideoFrameServerEnabled`, `VideoFrameAvailable`, `CopyFrameToVideoSurface`, `PlaybackSession`.
  - Also backed by Media Foundation on Windows 10/11; requires `IDirect3DSurface` (D3D11 + WinRT interop) to extract frame pixels.
- **Conclusion**: `IMFMediaEngine` (with `ID3D11Texture2D` + staging readback or `IWICBitmap` fallback) inside an isolated child host process (`arke.exe --video-host`) gives direct desktop Win32 compatibility, native Windows 10/11 codec usage, and zero extra third-party binaries or GPL/LGPL dependencies (`deny.toml`).

## 3. Crash / Hang Isolation & Frame Transport

- Existing `crates/app/src/thumb_host.rs:1-18` runs video decoding out-of-process because damaged files or third-party Windows codecs can hang or crash.
- Running the playback engine in `arke.exe --video-host` (assigned to a Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, mirroring `thumb_host.rs:375`) ensures:
  - Audio plays natively in the host process with zero audio IPC latency.
  - A codec crash/hang only terminates the `--video-host` child; Arke detects pipe disconnect / open timeout and degrades cleanly to the static poster frame or `Nothing` + Open button.
  - Decoded BGRA frames (capped to stage resolution, e.g., max 1920x1080 or viewport size) transfer over a double-buffered Windows shared-memory mapping (`CreateFileMappingW` / `MapViewOfFile`) rather than base64/hex JSON lines, avoiding serialization bottlenecks and frame queues (UI always reads the latest sequence slot).

## 4. Existing Codebase Integration Anchors

- `crates/core/src/filetype.rs:65-67`: `FileKind::Video` covers `mp4`, `mkv`, `mov`, `avi`, `wmv`, `webm`, `flv`, `m4v`, `mpg`, `mpeg`.
- `crates/core/src/remote.rs:89`: `is_remote` covers `sftp://`, `dav://`/`https://`, `mtp://`.
- `crates/app/src/explorer.rs:4160-4204`: `on_list_key_down` routes `" "` to `space_preview`, and feeds character keys to `self.typeahead.input(...)` — video shortcuts (`p`/`k`/`m`) MUST be intercepted before `typeahead.input` while Quick Look video playback is active.
- `crates/app/src/explorer.rs:3469-3495`: `move_left`/`move_right` already check Quick Look PDF page turns before grid/column navigation.
- `crates/app/src/explorer_preview.rs:1270-1304`: `toggle_quick_look` keeps `self.preview` alive during the ~150 ms exit fade (`Leaving::start`), then calls `after_quick_look`; audio/playback must stop immediately on close (`!self.quick_look`), not after the fade timer.
- `crates/app/src/slider.rs:23-100`: Reusable horizontal slider widget (`slider(fraction, dragging, on_slide)`).
