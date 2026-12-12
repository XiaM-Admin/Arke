# Player integration — results (2026-12-08)

What was implemented, and what was verified. The parent PRD owns the requirements; the rendering
proof (`../../12-07-video-vlc-rendering-proof/evidence/rendering-proof.md`) owns the route decision,
and `../../12-07-video-vlc-runtime-delivery/evidence/runtime-delivery.md` the runtime contract.

## What changed

| Area | Change |
| --- | --- |
| Engine | `crates/app/src/win_video.rs` (Media Foundation) deleted; `crates/app/src/vlc.rs` is the new host engine: pinned libVLC 3.0.24 loaded from the prepared directory, `vmem` output straight into the shared ring, engine events, track descriptions, subtitle slaves. |
| Runtime | `crates/app/src/vlc_runtime.rs`: embedded payload, manifest with per-file SHA-256, per-user identity directory, lock + staging + atomic publish, re-hash before every use, leases, bounded cleanup, `ARKE_VLC_RUNTIME_DIR` for a user-supplied runtime. |
| Protocol | `video_host.rs`: `PROTOCOL = 2`, runtime version/manifest in the `Open` message, `TrackKind`/`Track` types, `Command::{SelectAudio,SelectSubtitle,AttachSubtitle}`, `Event::{Tracks,TrackError}`, ring grown to UHD (3840×2160 visible, 2176 addressable lines) with `publish` for a writer that draws in place. |
| Shell boundary | `shell.rs`: `VideoTrack`, `VideoTrackList` (with `selected_subtitle`), the three new commands and the two new events; `VideoCommand` is no longer `Copy` (it carries a path). |
| UI | `explorer_preview.rs`: the speed menu became the video menu (speeds, **Audio** rows, **Subtitles** rows, Off, "Load subtitle file…"), a subtitle chip (`CC`) in the bar, the engine's snapshot as the only source of check marks, a nonfatal subtitle notice, `refresh_video_frame_size` (re-open at a bigger stage, resuming), and `video_frame_size` asking the current mode's stage. |
| Packaging | `tools/xtask`: `cargo xtask vlc-payload --runtime <dir> --arch x64|arm64` builds the embedded payload + manifest + inventory; `build.rs` embeds `assets/vlc/<arch>/payload.zip` when present. |
| Notices | `THIRD_PARTY_NOTICES.md` gained the libVLC/plugin section (LGPL, the components, the replacement right); Settings › About › Licenses writes it after the generated crate texts. |
| Locales | 8 new keys in all 7 languages (`preview.video_subtitle_*`, `preview.video_audio_track`). |

What did **not** change: the Quick Look card, the floating/draggable/fading bar, the volume panel,
the speed chip's behaviour, portrait layout, resume spot rules, the keys (Space/P/K/M/←→/T/F/F11/Esc),
process isolation (still one `--video-host` process per file under a Job Object) and the shared-frame
transport.

## Behaviour that the engine now decides

- **Tracks**: `Event::Tracks` is built from `libvlc_audio_get_track_description` /
  `libvlc_video_get_spu_description` and the engine's own selected ids, and is republished on
  `ESAdded`/`ESDeleted`/`ESSelected`/`LengthChanged`. The menu's check mark and Off row follow it
  only; a `set_track`/`set_spu` return code is never treated as confirmation. A refusal becomes
  `Event::TrackError` and the picture keeps playing.
- **Adjacent subtitles**: `video_host::sidecar_subtitles` takes the video's exact stem plus
  `.ass`/`.srt` (either case, ASS first, no recursion, no download, no network); `vlc.rs` attaches
  them at `start()` and stops as soon as a user choice exists. A new media session starts from the
  deterministic default; no per-file preference is written.
- **Manual load**: Windows' file picker (`*.srt;*.ass;*.ssa`, local or UNC) on a background thread,
  then `AttachSubtitle`; cancelling does nothing, a rejected file keeps picture/sound/subtitle and
  shows the notice. `add_slave` returning 0 only means the request was taken, so `pump` waits
  (1.5 s) for the engine to actually produce a subtitle track: a file that is not a subtitle is
  reported instead of the menu silently doing nothing (found by attaching a binary `.srt` in the
  real window).
- **Rate/volume/mute/resume**: unchanged commands; the engine's own `Rate` report still drives the
  chip, and `:start-paused` keeps the "open still, then Seek + Play" ordering that resume relies on.
- **Stage size**: the frame box is the current mode's stage, and a stage that grew by more than a
  quarter re-opens the same file at the new box, resuming at the current position — how a 4K display
  or fullscreen gets the full picture instead of an upscaled preview.

## Verification

Automated (all on this machine, `--test-threads=1`):

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | clean |
| `cargo clippy -p arke-app --all-targets` | no errors; only the two pre-existing `too_many_lines` warnings |
| `cargo test -p arke-app --bin arke video_host` | 15 passed |
| `cargo test -p arke-app --bin arke preview_video` | 56 passed (3 new: subtitle chip, audio selection waits for the engine, off + refused subtitle) |
| `cargo test -p arke-app --bin arke vlc_runtime` | 6 passed (payload paths, damaged runtime, concurrency, identity, manifest hash) |
| `cargo test -p arke-app --bin arke` (full) | 1843 passed, 12 failed — **the same 12 that fail on an untouched `HEAD` in this environment** (7 in the folder/UI group, plus `win_cloud` etc.), verified by running the suite in a clean worktree of `7527778` with a separate `CARGO_TARGET_DIR` |
| `cargo xtask build stable --arch x64` | 85.6 MB EXE (`dist/arke-0.27.0.exe`) |

Real Arke window (isolated `APPDATA`/`LOCALAPPDATA`, `--no-resident --ppid-relaunched`,
`ARKE_NO_FOLDER_HANDLER=1`), on the release build:

- `fhd_h264_60.mp4` → plays; adjacent `fhd_h264_60.ass` loads by itself and its CJK text is drawn
  in the picture.
- `multi.mkv` → embedded SRT drawn; the CC chip opens the menu with 3 audio rows (with language) and
  2 subtitle rows; clicking Off clears the subtitle and the chip's highlight; clicking
  `AC-3 commentary` moves the check mark there (the engine's snapshot, not the click) — the picture
  keeps playing throughout.
- A sidecar file that is not a subtitle shows `无法加载该字幕` centred over the picture while the
  video keeps playing.
- UHD HEVC Main10 59.94 → plays at the stage's size; entering fullscreen re-opens at the bigger box
  and resumes (`the stage grew to 1920x1920; opening the picture again at 7434 ms`), PresentMon over
  the app's presents: 970 presents, median 16.66 ms = 60.02 fps, `Composed: Flip`.
- Empty/garbage/truncated files → Quick Look's own "cannot preview" card; the file manager stays
  usable.
- 20 predetermined seeks (engine display-callback timing, `vlcprobe --seek-test`): UHD HEVC Main10
  median 67 ms / p95 643 ms / max 702 ms; 1080p60 median 15 ms / p95 61 ms / max 213 ms — all under
  the parent's 1.5 s p95 budget.

## Known limits of this child

- **Hardware decoding is off on this route** (libVLC's documented `vmem` behaviour): 4K HEVC Main10
  costs ~2.1 cores here. It stays inside the drop budget on the recorded machine but is the reason a
  GPU-decode route would be a separate project.
- **No physical 4K display and no ARM64 machine** in this environment: the picture is proven to be
  negotiated, carried and dumped at 3840×2160 and 59.94/60 fps, and the window presents at 60.02 fps,
  but "watched on a 4K panel" and "native ARM64" remain pending (see the parent report).
- **UNC playback and manual-load-from-UNC were not exercised**: no file share was available here.
  The code path is the same validated path/URI handling with a network path, but it is **pending**.
