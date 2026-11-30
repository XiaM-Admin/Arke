# Quick Look Video Preview

## Goal

Enable real, interactive video playback inside Arke's built-in Quick Look overlay when the user presses Space on a video file, instead of showing only a single static thumbnail frame.

## Confirmed Facts & Constraints

- **Space trigger**: `Explorer::on_list_key_down` (`crates/app/src/explorer.rs:4187-4191`) routes Space to `Explorer::space_preview` (`crates/app/src/explorer_preview.rs:1225-1266`). When `settings.external_preview` is unset, remote, or fails, Arke opens its built-in Quick Look overlay (`toggle_quick_look`).
- **Video classification & current preview**: `arke_core::filetype::kind_for_extension` (`crates/core/src/filetype.rs:65-67`) classifies `mp4`, `mkv`, `mov`, `avi`, `wmv`, `webm`, `flv`, `m4v`, `mpg`, `mpeg` as `FileKind::Video`. Previously, `load()` (`crates/app/src/explorer_preview.rs:742-755`) only fetched a single static frame via `shell.video_thumbnail` (`crates/app/src/thumb_host.rs`, `IShellItemImageFactory`) as `PreviewBody::Image`.
- **Platform & safety boundaries**:
  - Windows-only (`windows = "0.62"`), GPU-rendered via GPUI (`gpui-pre = "0.3.11"`), AGPL-3.0 licensed (`deny.toml` forbids GPL dependencies); Arke keeps a small single-exe footprint without bundling third-party media binaries.
  - `crates/app/src/thumb_host.rs:1-18` isolates video decoders out-of-process because damaged files or third-party codecs can crash or hang.
  - Online-only cloud placeholders (`entry.is_cloud_placeholder()`) never trigger downloads on preview (`PreviewBody::Cloud`, `crates/app/src/explorer_preview.rs:946-957`).
  - Remote paths (`arke_core::remote::is_remote` in `crates/core/src/remote.rs:89`: `sftp://`, `dav://`/`https://`, `mtp://`) are not direct local OS paths and avoid full-file downloads on preview.

## Requirements

### R1. Quick Look Video Playback & Audio
- Pressing Space on an eligible local or UNC/SMB (`\\server\share\...`) `FileKind::Video` file opens Quick Look and **autoplays** the video with **synchronized audio** via Windows-native media APIs (`IMFMediaEngine` / Media Foundation), isolated out-of-process so codec hangs or crashes cannot terminate Arke.
- When playback finishes, stop on the final frame (no automatic loop) and allow replaying from the beginning via Play/Pause controls or `P`/`K`/stage click.
- Default audio state starts unmuted at full volume, and remembers user mute/volume changes across videos.

### R2. Playback Controls & Metadata
- Provide floating playback controls at the bottom of the Quick Look video stage:
  - Play / Pause / Replay button
  - Current timestamp, seekable progress bar, and total duration
  - Mute toggle and volume slider
- Display video resolution (`width × height`) and duration in Quick Look header metadata (`look_meta`) and details when known.

### R3. Keyboard Shortcuts & Quick Look Consistency
- `Space` always closes Quick Look (matching all other preview types in `tests_quick_look.rs`), as do `Esc`, backdrop click, and the header close button.
- `P`, `K`, or clicking the video stage toggles play/pause (without triggering file list typeahead).
- `←` and `→` seek backward and forward by 5 seconds (intercepted before file grid navigation, matching `turn_pdf_page` in `crates/app/src/explorer.rs:3469-3485`).
- `M` toggles mute (without triggering file list typeahead).
- `↑` and `↓` continue moving to the previous/next item in the folder while Quick Look stays open.
- Display video shortcut hints (`↑ ↓`, `P / K`, `← →`, `Enter`, `Esc`) in the Quick Look footer when width permits.

### R4. Lifecycle & Resource Cleanup
- Closing Quick Look (`Space`, `Esc`, backdrop click, close button, folder navigation, window deactivation) immediately stops playback and silences audio (not waiting for the exit fade animation to finish), while keeping the last frame visible during the fade-out.
- Switching items (`↑`/`↓`), closing a tab, or closing the window stops/terminates the active playback session and frees frame GPU textures.

### R5. Graceful Degradation & Side Preview Pane Behavior
- Side preview pane remains static: it displays the static thumbnail frame and video details (including dimensions/duration if known) without starting playback.
- Empty (`size == 0`), unsupported-codec, or corrupted/timed-out video files never freeze or crash Arke; they fall back cleanly to the static poster frame (with a non-blocking unsupported-playback notice and existing Open / Open with actions) or `PreviewBody::Nothing`.

## Out of Scope

- Bundling FFmpeg or third-party cross-platform codec packs.
- Inline video playback in the side preview pane (`preview_pane`).
- Automatic downloading or streaming playback for SFTP/WebDAV/MTP (`arke_core::remote::is_remote`) or online-only cloud placeholders (`entry.is_cloud_placeholder()`).
- Picture-in-picture, playback speed controls, subtitle track selection, or audio-only file player UI.

## Acceptance Criteria

- [ ] **AC1 (R1, R2)**: Pressing Space on a supported local video file opens Quick Look, autoplays video and audio, renders live frames on the Quick Look stage, and displays resolution and duration.
- [ ] **AC2 (R1, R2)**: Play/pause/replay button, seekable progress bar, mute toggle, and volume slider work smoothly; mute and volume settings persist across subsequent video previews; reaching the end stops on the last frame and supports replay.
- [ ] **AC3 (R3)**: Pressing Space or Esc closes Quick Look immediately; clicking the video stage or pressing `P`/`K` toggles play/pause without triggering list typeahead; `←`/`→` seek ±5s without moving grid selection; `M` toggles mute; `↑`/`↓` switch items cleanly.
- [ ] **AC4 (R4)**: Closing Quick Look, switching items, navigating folders, deactivating the window, or closing the tab/window stops audio immediately and releases the playback session and frame textures (including when the side preview pane is open).
- [ ] **AC5 (R5)**: Side preview pane shows static thumbnail + metadata without autoplaying; cloud placeholders stay `PreviewBody::Cloud`; `is_remote` and empty/unsupported/crashed videos degrade gracefully without crashing or freezing Arke.

## Related Planning Artifacts

- Research notes: `research/windows-media-gpui.md`
- Technical design: `design.md`
- Execution plan: `implement.md`
