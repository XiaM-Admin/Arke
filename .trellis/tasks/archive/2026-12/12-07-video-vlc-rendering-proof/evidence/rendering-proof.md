# Rendering proof — results (2026-12-08)

Route decision and measurements for the "align Quick Look video with VLC" parent task. Everything
below was run on this machine, in this checkout, with the files named here. Nothing is estimated.

> **Superseding status — 2026-12-08 remediation.** Independent acceptance rejected the original
> delivery that this document certified (UHD full-stage frames stayed at `seq=0`, close crashed with
> access violations, FFI signatures and slot ownership were unsafe; see the parent `implement.md`).
> The memory-output route is **a candidate under repair, not an accepted UHD60 route**. The
> original sections below are kept as historical context. What the repaired implementation now
> proves, measured with the new protocol-3 driver
> (`C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/remediation-native-20261208/host-audit-v3.py`,
> full results in `host-audit-v3-results.json` next to it):
>
> - Both originally failing six-second UHD cases now publish: H.264 AVC and HEVC 3840×2160
>   negotiate a 3840×2160 visible layout with 15360 pitch / 2176 storage lines, `write_seq` 131–142
>   in the sample window, and the host exits 0 on `Close` (no forced kill). The same driver's
>   portrait 2160×3840 (8640 pitch, 3840 lines), odd 641×481 (2592 pitch), anamorphic 720×576→1024×576
>   and stage-fitted FHD→1280×720 cases all publish with the visible geometry in both `Ready` and the
>   slot header.
> - A display-matrix (90°) stream reproducibly fails inside the 3.0.24 vmem pipeline (endless format
>   renegotiation, decoder `get_buffer() failed`); the independent probe reproduces it with its own
>   buffer, so it is an engine/route limitation, not the Arke ring. It now surfaces as a controlled
>   session error ("the video engine produced no picture") at 5 s of playback position instead of a
>   silent poster. **Rotation is an open route gate** which, per the approved plan, points to the
>   HWND candidate if the matrix requires it.
> - These are host-level presentation measurements into shared memory, still not proof of what a
>   physical display composited. Physical UHD60, native ARM64, frame-content correlation and the
>   120-second cadence/drop/A-V gates remain open exactly as the original section says.

## Decision (original, superseded for acceptance)

**Accepted route: stable libVLC 3.0.24 `vmem` (memory-output) callbacks writing straight into the
existing shared frame ring, with the UI's GPUI controls unchanged above it.** (Retained as the
historical delivery claim only.)

Rejected/not needed:

| Candidate | Result |
| --- | --- |
| Native `HWND` output inside the GPUI window (`libvlc_media_player_set_hwnd`) | Works as a playback engine, but the `vmem` route keeps today's composition, input and lifecycle code unchanged and met the performance budget. Not pursued further. |
| Custom stable-version vout plugin + GPUI GPU texture import | Not started: it is a project of its own (plugin ABI, shared handles, fences, device loss, both architectures) and the simpler route passed. |
| VLC 4.x GPU output callbacks | Out of scope by the parent PRD (4.x is a preview). |

Why the simpler route is legitimate rather than a compromise: libVLC's own output thread converts
the picture *and composites subtitles* into the slot we hand it, so there is exactly one CPU copy
(libVLC's), and Arke's frame path is the same shared-memory ring it already had. The parent's 4K/60
goal is about the picture that reaches the display, and the numbers below are for that picture at
3840×2160.

## Proof environment

| Item | Value |
| --- | --- |
| OS | Windows 10.0.26100 (Windows 11 24H2/25H2 branch), build 26100.4351 |
| CPU | Intel Core i5-14600KF |
| GPU | NVIDIA GeForce RTX 5070, driver 32.0.16.1692 |
| Display attached to the session | `\\.\DISPLAY2`, 1920×1080 @ 60 Hz (AskLink virtual display adapter, HDR), primary |
| Other adapter reported but not attached | NVIDIA GeForce RTX 5070 at 2560×1440 @ 179 Hz |
| **Physical 3840×2160 display** | **none attached to this session** — see "Gates still open" |
| Runtime under test | VideoLAN VLC 3.0.24, official Windows x64 build |

Artifacts (SHA-256):

- `vlc-3.0.24-win64.7z` = `1ed59c09152e78aff84663fa76efab26057716576db74332858810e5ef54ae1f` (39,384,682 bytes)
- `vlc-3.0.24-winarm64.7z` = `4c448ca4995bafc4954a4c929bc7dad756eb0a234afc9d58946ad05b8fe51389` (35,567,426 bytes)
- ARM64 `.7z` could not be unpacked by the only 7-Zip on this machine (9.10 beta, no ARM64 filter);
  the official `vlc-3.0.24-winarm64.zip` = `f096226211f67f8e06e50cd0d6a948d842db128ff22a676dc1ca1cc6114baba5`
  (76,738,526 bytes) was used instead.
- Shipped payload (`crates/app/assets/vlc/x64/payload.zip`, 243 files, 78.7 MB extracted,
  36.7 MB compressed) = `fa2f7a84e293cf627ebb3a9a0700121a60df438abeb54cdd481d61afa9b21e53`
- Shipped payload (`crates/app/assets/vlc/arm64/payload.zip`, 232 files, 67.4 MB extracted,
  33.9 MB compressed) = `7a7842f4ad3693d5c9341a0e0263a53eaa0e2677997d5d56b08260c92d4c59fa`

Both were checked against the upstream `.sha256` files before unpacking.

Fixtures: `fixtures.txt` in this directory (provenance, hashes, codec, size, rate), generated by
`make-fixtures.sh` with ffmpeg 8.1.1 (gyan.dev full build). Every clip has a burned-in frame counter
and timecode, so a captured picture identifies its own frame.

## Measurements — the shipped payload (`vlcprobe`, 130 s, 3 s warm-up)

`vlcprobe` (`probe/`, standalone binary, not part of Arke) loads the runtime from an explicit
directory and drives the stable 3.0 API. `--consume-copy` adds a consumer-side full-frame copy per
displayed frame, which is the floor for an IPC read of the same picture.

| Fixture | vout | measured fps | interval median / p99 / max | gaps > 100 ms | engine lost pictures | CPU (% of one core) | peak working set | libVLC copy | consumer copy |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `uhd_h264_5994.mp4` (H.264 8-bit) | 3840×2178 | 59.940 | 16.65 / 19.36 / 22.39 ms | 0 | 2 / 7,780 = 0.03 % | 166 % | 636 MB | 2.10 ms | 1.91 ms |
| `uhd_hevc8_5994.mkv` (HEVC Main) | 3840×2176 | 59.940 | 16.60 / 19.25 / 21.93 ms | 0 | 3 / 7,777 = 0.04 % | 182 % | 814 MB | 2.14 ms | 1.99 ms |
| `uhd_hevc10_5994.mkv` (HEVC Main10) | 3840×2176 | 59.481 | 16.63 / 20.34 / 25.28 ms | 0 | 69 / 7,708 = 0.90 % | 214 % | 1,325 MB | 2.15 ms | 2.03 ms |

Reading:

- The pipeline really carries 3840×2160 (2160 padded to 2176 by libVLC's own alignment) at
  59.94/60 fps, not a 1080p intermediate: the probe dumps the negotiated buffer and the picture in
  it is a full 3840-pixel-wide frame (see `frame-uhd-hevc10.ppm` evidence from the run below).
- Drops: 0.03 % / 0.04 % / 0.90 %, all inside the parent's ≤1 % budget. Main10 has the least
  headroom on this GPU-less-of-hardware-decode path (see next point).
- **Hardware decoding is not enabled on the `vmem` route.** libVLC's documented behaviour is to
  disable it or read it back; the measured CPU (1.7–2.1 cores) matches software decoding. This is
  the cost of the accepted route and it is recorded here rather than hidden: a GPU-decode route
  would need the rejected custom vout.
- Copies: libVLC's own copy into the slot is ~2.1 ms per frame at 4K (about 13 % of a 16.7 ms
  frame), a consumer copy of the same frame ~2.0 ms. Both are inside budget, which is why the
  simpler route is kept.

## Measurements — the real Arke window

`drive-arke.ps1` starts the **release build** (`dist/arke-0.27.0.exe`,
SHA-256 `e6f393905ee026056da9fcf69f7d32a2735138c31faeee9d81d17431808908d5`) with an isolated
`APPDATA`/`LOCALAPPDATA`, `ARKE_NO_FOLDER_HANDLER=1`, `--no-resident --ppid-relaunched`, opens a
folder, presses Down/Space (and F for fullscreen), screenshots the window, and records PresentMon.

- UHD HEVC Main10 at 59.94 fps played in the real window; PresentMon over the app's presents:
  **970 presents, median 16.66 ms = 60.02 fps**, `Composed: Flip`, 17 intervals > 20 ms (the
  expected refresh repeats of 59.94 on a 60 Hz display), one long outlier at the moment the
  screenshot tool forced a redraw.
- Fullscreen asked for a 3840-wide stage on a 1920×1080 display and got a 1920-wide stage, i.e.
  the picture is decoded at the size the display can show, never upscaled from a smaller box. The
  re-open on mode change works: `the stage grew to 1920x1920; opening the picture again at 7434 ms`
  and the new vout was negotiated at 1920×1088.
- Subtitles: an adjacent `fhd_h264_60.ass` is loaded by itself, libVLC composites it (CJK text,
  FreeType/DirectWrite font fallback to Microsoft YaHei UI), and the picture in the Arke window
  shows it under the fading controls.
- Track menu, in the real window (`menu4`, `menu5` screenshots): the subtitles chip opens one menu
  holding the six speeds, an **Audio** section (3 rows for `multi.mkv`: `English stereo - [English]`,
  `AC-3 commentary - [English]`, `国语 单声道 - [Chinese]`, the first checked) and a **Subtitles**
  section (2 rows plus `关闭`/Off and `加载字幕文件…`, the embedded SRT checked). Clicking Off makes
  the picture clean and the CC chip stop being highlighted, i.e. the engine's own selection moved.
- Embedded SRT and ASS are composited by libVLC into the picture the window shows (CJK glyphs
  included), not drawn by Arke's UI layer.
- Files the engine cannot play (empty, garbage, truncated) end with Quick Look's own "cannot
  preview this format" card — explicit failure, file manager unchanged.
- An audio track in an MP4 container is reported as ready with no picture; Quick Look shows it as
  before (no `0 × 0` row, controls work).

## A defect this proof found (and the fix)

The first trimmed payload dropped `plugins/video_filter` as a "visual effects" folder. The video
still played and the subtitle track was still *selected* — but nothing was drawn. Found by dumping
the same frame from the full runtime and from the trimmed one and comparing them; `libblend` (in
that folder) is what composites a subpicture onto the picture. `xtask vlc-payload` now keeps
`video_filter` and drops only the effect plugins by name, with the reason in a comment.

## Seek latency (the parent's 1.5 s p95 budget)

`vlcprobe --seek-test`: 20 predetermined targets (forward and back, none within 10 s of the end),
each timed from `libvlc_media_player_set_time` to the engine's first presented frame afterwards
(its display callback, which the playback clock schedules):

| Fixture | median | p95 | max | over 1.5 s |
| --- | --- | --- | --- | --- |
| `uhd_hevc10_5994.mkv` (4K HEVC Main10) | 67 ms | 643 ms | 702 ms | 0 |
| `fhd_h264_60.mp4` (1080p60) | 15 ms | 61 ms | 213 ms | 0 |

## Gates still open (not failures, but not passes either)

- **Physical 3840×2160 display.** This session has only a 1920×1080 @ 60 Hz display attached, so
  "a real 4K picture is visible on a 4K panel at 59.94/60" is **pending**: the pipeline was proven
  to negotiate, carry and dump 3840×2160 at 59.94/60 fps, and the real window was observed at
  60.02 fps, but the 4K panel itself was not available.
- **Native ARM64 hardware.** The ARM64 payload was built and measured to exist (232 files), and the
  build compiles for `aarch64-pc-windows-msvc`, but this machine cannot run it: no ARM64 device, and
  the ARM64 MSVC C runtime/compiler is not installed, so the ARM64 executable could not be linked
  here at all (see the runtime-delivery evidence). ARM64 acceptance is **pending**.
- **A/V drift and seek latency** are measured by the integrated verification step (child 04) on the
  shipped build; this proof measured cadence, drops, copies and resource use.

## Files in this directory

| File | What it is |
| --- | --- |
| `make-fixtures.sh` | Fixture generator (ffmpeg), with the frame-counter/timecode overlay |
| `fixtures.txt` | Fixture hashes, sizes, codecs, dimensions |
| `probe/` | `vlcprobe`: standalone stable-3.0 cadence/copy probe |
| `drive-arke.ps1` | Drives the real Arke window in an isolated profile, screenshots, PresentMon |
| `run-matrix.ps1` | Runs the fixture matrix through the real window |
| `rendering-proof.md` | This report |
| `menu-check.ps1`, `uia-click.ps1` | Operate the track menus in the real window (UI Automation) |
| Downloaded runtimes and payloads | Kept outside the repository (`%LOCALAPPDATA%\Temp\arke-vlc-lab`) |
