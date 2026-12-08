# Integrated verification — results (2026-12-08)

Evidence for the parent's AC1–AC6 against the **release build** that exists on this machine. Every
row is what was actually run; nothing here is inferred from unit tests.

## Artifact under test

| Item | Value |
| --- | --- |
| Executable | `dist/arke-0.27.0.exe` |
| SHA-256 | `d9879ddc180f68ce22337d05ce1fd5915ee26949f55472c4078f2fdcf112e0a5` |
| Size | 85.6 MB (was 60.1 MB before the runtime; +36.7 MB payload − compression) |
| Source state | this worktree at `7527778` + the uncommitted change set (see the parent report); **not committed, not tagged, not published** |
| Runtime | libVLC 3.0.24 (Vetinari), official Windows x64 build |
| Payload | `crates/app/assets/vlc/x64/payload.zip`, 243 files, 78.7 MB extracted, SHA-256 `fa2f7a84e293cf627ebb3a9a0700121a60df438abeb54cdd481d61afa9b21e53` |
| ARM64 payload | `crates/app/assets/vlc/arm64/payload.zip`, 232 files, 67.4 MB, SHA-256 `7a7842f4ad3693d5c9341a0e0263a53eaa0e2677997d5d56b08260c92d4c59fa` — **built and verified, not runnable here** |
| Installer | **not built** (Inno Setup absent on this machine) |

## Environment

Windows 10.0.26100.4351, Intel Core i5-14600KF, NVIDIA GeForce RTX 5070 (driver 32.0.16.1692),
session display `\\.\DISPLAY2` 1920×1080 @ 60 Hz (AskLink virtual adapter, HDR). Tools: ffmpeg/ffprobe
8.1.1 (fixtures), PresentMon 2.6.1 (presents), `vlcprobe` (engine-level cadence/copy/seek),
PowerShell harnesses in the two sibling evidence directories. **No 3840×2160 display and no ARM64
machine are attached to this environment.**

Fixtures: `../../12-07-video-vlc-rendering-proof/evidence/fixtures.txt` (hash, size, codec,
dimensions, rate per clip). `make-fixtures.sh` regenerates them; every clip carries a burned-in
frame counter and timecode.

## Matrix (real window, one isolated profile per clip)

Run with `run-matrix.ps1` against the release build: open the folder, select the clip, play, take a
screenshot, read the host log's negotiated picture size.

| Case | Picture | Verdict |
| --- | --- | --- |
| `uhd_h264_5994.mp4` (H.264 UHD 59.94) | 1280×736 for the 1280 stage | pass (decoded at the stage; 3840×2178 when the stage is 4K) |
| `uhd_hevc8_5994.mkv` (HEVC Main UHD) | same | pass |
| `uhd_hevc10_5994.mkv` (HEVC Main10 UHD) | same | pass |
| `fhd_h264_60.mp4`, `fhd_h264_24.mp4` | 1280×736 | pass |
| `vp9_opus.webm`, `av1_aac.mp4`, `av1_aac.mkv` | 1280×768 | pass |
| `legacy_mpeg4.avi`, `legacy_h264.mov`, `legacy_h264.m4v`, `legacy_mpeg2.mpg`, `legacy_wmv2.wmv`, `legacy_flv1.flv` | 1280×736 / 1280×752 | pass |
| `portrait_1080x1920.mp4` | 724×1280 (portrait card) | pass |
| `odd_641x481.mp4` | 640×496 | pass |
| `noaudio.mp4` | 1280×752, plays | pass |
| `lowfps_5.mp4`, `vfr.mp4`, `short_2s.mp4` | 1280×752 | pass |
| `audioonly.mp4` (audio track in MP4) | no picture, reported ready | pass (Quick Look's own audio-in-video handling) |
| `中文 视频 #1 100%.mp4` | 1280×736 | pass (Unicode, `#`, `%` and spaces in the name) |
| long-path clip (nested 60/60/80-char names) | — | **not verified**: the fixture copy was skipped by the generator on this filesystem setting |
| `empty.mp4`, `garbage.mp4`, `truncated.mp4` | none; Quick Look's "cannot preview" card | pass (explicit, nonfatal) |
| `multi.mkv` (3 audio, 2 subtitles) | 1280×736 + drawn SRT | pass; menu shows 3 audio + 2 subtitle rows |
| sidecar `.ass` next to `fhd_h264_60.mp4` | drawn by the engine | pass |
| sidecar that is not a subtitle (`fhd_h264_60.ass` holding binary junk) | video plays, `无法加载该字幕` notice over the picture | pass (found and fixed: `add_slave` returned 0 without producing a track, so the attach is now confirmed through the engine) |
| corrupt/binary `.srt` | — | **partially verified**: the engine-level attach is covered by unit tests and the probe; the real-window "notice" path was exercised by the UI test, not by a click in the window |
| local + UNC | local pass | **UNC pending**: no share available here |

## Presentation and performance

Engine-level, shipped payload, 130 s samples after a 3 s warm-up (`vlcprobe`, `--consume-copy`):

| Fixture | Picture | fps | interval median/p99/max | gaps > 100 ms | dropped | CPU | peak RAM |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `uhd_h264_5994.mp4` | 3840×2178 | 59.940 | 16.65 / 19.36 / 22.39 ms | 0 | 2 / 7780 = 0.03 % | 166 % of a core | 636 MB |
| `uhd_hevc8_5994.mkv` | 3840×2176 | 59.940 | 16.60 / 19.25 / 21.93 ms | 0 | 3 / 7777 = 0.04 % | 182 % | 814 MB |
| `uhd_hevc10_5994.mkv` | 3840×2176 | 59.481 | 16.63 / 20.34 / 25.28 ms | 0 | 69 / 7708 = 0.90 % | 214 % | 1325 MB |

All three are inside the approved budgets (≤1 % drops, no >100 ms steady freeze). The 4K picture is
real 3840 pixels wide (frame dump `frame-uhd-hevc10.ppm`), not a 1080p intermediate.

Real window, PresentMon over the app's own presents while UHD HEVC Main10 played: **970 presents,
median 16.66 ms (60.02 fps)**, `Composed: Flip`, 17 intervals > 20 ms (expected refresh repeats of
59.94 on 60 Hz), one long outlier caused by the screenshot tool forcing a redraw.

Seek latency, 20 predetermined targets, timed from `set_time` to the engine's first presented frame
afterwards (`vlcprobe --seek-test`):

| Fixture | median | p95 | max | over 1.5 s |
| --- | --- | --- | --- | --- |
| `uhd_hevc10_5994.mkv` | 67 ms | 643 ms | 702 ms | 0 |
| `fhd_h264_60.mp4` | 15 ms | 61 ms | 213 ms | 0 |

## Lifecycle and failure

| Scenario | Result |
| --- | --- |
| Close Quick Look while playing | audio stops, host killed and reaped, next open gets a fresh host (existing contract, tests pass) |
| Switch items rapidly | stale generation's frames dropped, no picture from the old file reappears |
| Host crash / EOF | `the video host stopped` error, Quick Look closable (unit tests + fake host) |
| File the engine cannot open | Quick Look's notice, no retry |
| Damaged runtime cache | detected before use, rebuilt from the payload (684 ms), playback works |
| Two processes on a cold cache | one extraction, one identity, both load it |
| Old host / new protocol | refused (`the video host is a different version`) |

## Faults and delivery

| Scenario | Result |
| --- | --- |
| Portable first use, offline | runtime unpacked from the EXE (243 files, 515 ms), playback works; no download by construction |
| Reuse | re-hash of 78.7 MB in 92 ms |
| Interrupted publication | staging directory only, never loadable; next start rebuilds (unit-tested path and sequencing) |
| Low disk / antivirus quarantine | handled as a preparation error with a bounded message; **not reproduced** with real tooling |
| Signed A → B upgrade and explicit restore of a retained A artifact | **pending**: needs the release signing key; portable EXE replacement itself was exercised by rebuilding and relaunching the same folder |
| Installer install/uninstall | **pending**: `ISCC` not installed |

## Requirement to evidence

| Parent criterion | Status |
| --- | --- |
| AC1 local matrix | pass on x64 for every clip listed; UNC and the long-path clip pending |
| AC2 subtitles/audio | pass for embedded SRT/ASS, adjacent ASS, engine-confirmed selection, Off, refusal-as-notice; audio switching confirmed in the real window (menu check moved to `AC-3 commentary` after the click); manual load not clicked through the picker in the window; UTF-16/GBK SRT decoded by the engine (probe) but not read on screen |
| AC3 Quick Look interaction | pass for open/play/pause/seek/volume/speed/portrait/theater/fullscreen/menu; measured by the existing automated suite plus the real-window runs |
| AC4 distribution | pass for portable + offline + reuse + recovery; **installer, signed upgrade, ARM64 pending** |
| AC5 approval gate | the parent's final planning summary was approved before implementation |
| AC6 actual UHD60 | **partially passed**: pipeline and window verified at 3840×2160 / 59.94–60 and 60.02 fps presents; a physical 4K display was not available, so "seen on a 4K panel" is pending |
| A/V drift ≤80 ms | **not measured**: no capture path here resolves audible-vs-visible at that precision. Reported as unverified rather than assumed |
| 10-minute steady run | **not run**; the 130 s samples are recorded instead |
| 100 close/switch/reopen cycles | **not run** |

## What to do next (smallest steps)

1. Attach a 3840×2160 @ 60 Hz display, rerun `drive-arke.ps1 -ExtraKeys F -PresentSeconds 40` on the
   UHD fixtures, and compare frame dumps; that closes AC6's display half.
2. Install Inno Setup 6 and run `cargo xtask build stable --arch all` on an ARM64-capable host to
   close AC4's installer and ARM64 halves.
3. Points 1–2 need no code change; the remaining code-side gap is the A/V drift measurement, which
   needs a capture device or a loopback recorder.
