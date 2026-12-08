# Remediation evidence — 2026-12-08

What the approved repair changed, what was observed afterwards, and what is still open. Every
number below comes from a command run on this machine in this checkout; file hashes identify the
binaries that were actually exercised. Test doubles do not certify native decoder behavior, and
nothing here certifies physical-display presentation.

## 1. Frame output safety (`crates/app/src/vlc.rs`, `crates/app/src/video_host.rs`)

- FFI now matches the pinned 3.0.24 headers: `libvlc_event_detach`, `libvlc_audio_set_mute` and
  `libvlc_video_set_callbacks` return `void`; the fictional return-code branch is gone from
  production and from the diagnostic probe.
- One release owner per native pointer, including partial construction: `Player` owns
  instance/media/player and releases each once in `Drop`; only successfully attached events are
  detached; shared callback state and output buffers live through `player_stop` AND
  `player_release`.
- Visible geometry, coded geometry and aligned storage are separate: the selected track's
  dimensions/SAR/orientation come from `libvlc_media_tracks_get` + `libvlc_video_get_track`;
  `vmem_setup` returns the visible size with 32-byte-aligned pitch/lines and checked byte
  capacity (UHD landscape, UHD portrait, odd sizes).
- Slots are real leases: per-slot CAS writer/reader ownership, immutable per-picture
  layout+generation, seek-epoch invalidation, reader lease released only after the copy, and
  `vmem_lock` always returns valid aligned backing (owned discard buffer when stopping or when no
  transport slot is free — never null planes, never a UI wait).
- Publication failures are controlled session errors; frame wakeups are bounded
  (`request_notification` CAS + reader ack). Display-callback counts are separated from successful
  publication counts. The polled playback position is named as a sample, not frame PTS.
- New: a picture track that reaches 5 s of playback position with zero output callbacks reports
  "the video engine produced no picture" instead of a silent poster (see §3, rotation).

Regression tests (`cargo test -p arke-app video_host -- --test-threads=1`, 24 passed, 1 ignored;
the production engine is compiled and tested as `video_host::production_vlc`):

- `every_constructor_fault_releases_each_acquired_resource_once` (13 fault stages + bad name)
- `close_keeps_callback_memory_through_stop_return_and_player_release`
- `visible_geometry_is_not_coded_height_or_aligned_storage`
- `stopping_and_exhausted_transport_always_return_aligned_backing`
- `old_pictures_keep_their_layout_and_retire_on_seek_or_reconfiguration`
- `a_bad_publication_becomes_a_session_error_not_a_frame`
- `a_picture_track_with_no_output_callback_is_a_session_error`
- `a_slow_reader_keeps_exclusive_pixels_across_many_publications`,
  `aligned_storage_covers_uhd_portrait_and_odd_visible_edges`,
  `publication_errors_and_layout_mismatches_are_explicit`,
  `frame_wakeups_are_bounded_until_reader_acknowledges`, and the existing frame-copy, protocol,
  sidecar and host-process tests.

## 2. Private runtime boundary (`crates/app/src/vlc_runtime.rs`, `tools/xtask`, `build.rs`)

- Archive and manifest are validated before anything is written: canonical Windows-relative paths,
  reserved names, duplicate/case/ancestor collisions, per-file and aggregate byte budgets, entry
  count, declared sizes, compression methods, link/reparse/special-type attributes, header
  consistency, and exact payload↔manifest inventory.
- Publication: unique staging directory, contents hashed from opened handles, rename by handle that
  cannot replace an existing target. A damaged or unexpected existing identity is **retained** with
  a controlled error (no destructive "rebuild in place"), and unknown/staging trees are never
  garbage-collected in this slice.
- One legacy shape migrates: top-level `inuse-<pid>.lock` written by the previous delivery is
  removed only when its pid is dead; live pids and every other unexpected entry keep the tree
  untouched (`legacy_stale_markers_migrate_but_live_or_odd_ones_are_retained`).
- Usage markers now live outside the loadable tree (`.<hash>.inuse-<pid>.lock`); the per-identity
  prepare lock is `.<hash>.prepare.lock` with no sharing.
- Tests: 21 passed, 5 ignored by default; all five privilege tests run explicitly and pass on this
  machine (`windows_junction_*` and `windows_*_symlink_*`: cache ancestor, inventory entries,
  retained target, file symlink, lock reparse entry — 5/5). The concurrency test now starts four
  children, gates them on stdin (CHILD READY barrier), then releases them: exactly one
  `prepared=true`, one identity directory, extras never present.
- `build.rs`: release/stable/rc/nightly builds fail closed without a nonempty embedded runtime;
  dev builds keep the "no engine" fallback. Verified by compiling the actual build script as a
  standalone probe: 6/6 gate cases (`build-gate-regression-20261208-1/results.json`).
- `cargo xtask vlc-payload` now requires `libvlc.dll`, `libvlccore.dll` and a nonempty
  `COPYING.txt`, and verifies PE machine type/PE32+ DLL flags of every DLL against `--arch`
  (27 xtask tests pass, including truncation/malformed-header cases).

## 3. Native host replay (the original failures, repaired binary)

Driver: `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/remediation-native-20261208/host-audit-v3.py`
(protocol 3 slot layout, isolated runtime extracted from the embedded payload and hash-checked,
stdin kept open, per-case exit code, no force-kill unless wedged).
Binary under test (final, after both repair rounds): `target/debug/arke.exe`, SHA-256
`93cd05fecad0745b904e4a351e5780fb9bcc22947f0a41241a4a5acbce88b5a2`. The §3 table was first
observed on `fe0b9f7e…`/`9a75c35a…`; the §6b second-round checks (11-case driver v4, ALL PASS,
`host-audit-v4-results.json`) were observed on `1adfdefa…`, `d39e5822…` and this final binary.
Fixtures: `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/remediation-fixtures-20261208-1/`
with `fixture-manifest.json` (per-file SHA-256, ffprobe stream facts, VFR intervals).

| Case | Ready visible | Slot layout | write_seq | Close |
| --- | --- | --- | --- | --- |
| fhd-720p-identity (stage 1280×1280) | 1920×1080 | 1280×720, pitch 5120, 736 lines | 132 | exit 0 |
| uhd-hevc-full-stage (stage 3840×3840) | 3840×2160 | 3840×2160, pitch 15360, 2176 lines | 138 | exit 0 |
| uhd-h264-full-stage (stage 3840×3840) | 3840×2160 | 3840×2160, pitch 15360, 2176 lines | 131 | exit 0 |
| uhd-portrait-full-stage | 2160×3840 | 2160×3840, pitch 8640, 3840 lines | 69 | exit 0 |
| odd-641x481 | 641×481 | 641×481, pitch 2592, 512 lines | 74 | exit 0 |
| sar-720x576-anamorphic | 1024×576 | 1024×576, pitch 4096 | 61 | exit 0 |
| rotated-90 (display matrix) | 720×1280 | 720×1280, pitch 2880, 1280 lines | 71 | exit 0 |
| wrong-protocol-2 | — | — | 0 | Error "different version", exit 0 |

All eight behave as recorded. Rotation first appeared as a vmem/orientation gap; §6b shows it was
the trimmed payload missing `libtransform`/`librotate`, and after restoring them the independent
probe and this host both publish the rotated stream continuously.

## 4. Player/UI slice (`explorer_preview.rs`, `explorer.rs`)

- Subtitle picker results are session/request scoped: a late (or cancelled, or failed) dialog can
  never attach to replaced media, clear a newer picker, close a newer menu or steal focus; a
  picker error shows the existing nonfatal notice; releasing the tab drops the session and the
  fake player records its stop after the app flushes the release queue.
- The video menu is bounded by the popup's supplied height and scrolls; Off and "Load subtitle…"
  stay in a fixed footer; Up/Down/Home/End/Enter/Esc drive highlight, reveal and actions.
- A new host generation resets displayed track ids/revisions, so a reopened host's revision 0
  wins while late snapshots from the retired generation are rejected.
- `cargo test -p arke-app preview_video -- --test-threads=1`: 66 passed (includes the previous 56
  plus the new picker/menu/revision regressions).

## 5. Build inputs, notices and licensing honesty

- Both payloads still match their recorded SHA-256; PE inspection: x64 239 DLLs (machine 0x8664),
  ARM64 228 DLLs (0xaa64). Both contain `plugins/codec/libfaad_plugin.dll`, and the payload's
  `COPYING.txt` is GPLv2 text. `THIRD_PARTY_NOTICES.md` now records this contradiction and does not
  claim blanket LGPL compliance; the native component/source/build audit remains a distribution
  gate. No license policy exception was taken.

## 6. Baselines and full suites

- Unchanged HEAD `7527778` in a detached worktree (`remediation-baseline-7527778`): app 1838
  passed / 12 failed / 42 ignored, core 587 passed / 3 failed / 10 ignored.
- Repaired worktree after both rounds: app **1892 passed / 12 failed / 47 ignored** (the +54
  passes are the new regression tests; the ignored +5 are the native privilege tests), core
  **587 / 3 / 10**. A machine comparison of the failure-name sets is identical (12/12 common,
  zero new, zero removed) — environment-dependent DLL/order/sort tests, not this change.
- Final targeted suites: video_host 27 (+1 ignored host-child), vlc_runtime 22 (+5 ignored
  privilege tests that pass when run explicitly, 5/5), preview_video 71, xtask 27.
- `cargo fmt --all --check` passes. `cargo clippy -p arke-app --bin arke` reports exactly one
  pre-existing warning (`explorer_details.rs` line count); `cargo clippy -p xtask --all-targets`
  reports zero. `cargo test -p xtask` 27 passed.
- Logs: `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/{full-app-tests,full-core-tests,
  final-host-tests,final-runtime-tests,final-preview-tests,final-symlink-tests}.log` and
  `remediation-baseline-*.log`.

## 6b. Second repair round (same day, after the first ALL-PASS)

The first native pass still had five defects from the audit list open; they are now repaired and
re-verified with the extended driver (`remediation-native-20261208/host-audit-v4.py`, 11 cases,
`host-audit-v4-results.json`):

- **Rotation was a payload defect, not an engine limit.** The trimmed payload had excluded
  `libtransform_plugin.dll`/`librotate_plugin.dll` as "visual effects"; 3.0.24's video output
  inserts them to apply a display matrix. Both payloads were regenerated with them
  (x64 245 files / 78.8 MB, SHA-256 `ad8f399f47b584c1f0d3c55b9e171c1219e1bca6fe1e5f1985623fffa26672c1`;
  ARM64 234 files / 67.5 MB, SHA-256 `3c8afaf581fe15c98c7278f147b4b45310c28faafdc74badbc04231585a62eba`).
  The rotated 90° fixture now negotiates 720×1280 (pitch 2880, 1280 lines) and publishes
  continuously; the independent probe reproduces the same recovery. The 5 s no-picture session
  error remains as the safety net (unit-tested), just no longer reached by this media.
- **Runtime identity handshake.** `Prepared` now carries the prepared `libvlc.dll` SHA-256; the
  host verifies that hash of the configured directory before opening media (protocol 3 already
  enforced) and the engine refuses a loaded version that does not match the expected prefix.
  `user-supplied` remains an explicit, documented replacement. Driver: wrong manifest →
  "does not match the one this build prepared"; wrong version → "is 3.0.24 Vetinari, but this
  build prepared 9.9.9"; both exit 0 without opening the file.
- **User runtimes are never loaded in the file-manager process.** The old in-process
  `version_of` probe was removed; only the DLL's bytes are hashed at prepare time.
- **`prepare()` retries failures.** Success is cached once; a failed attempt (disk, permission,
  AV) is not remembered and the next open retries (`a_failed_preparation_is_retried_not_cached`).
- **Subtitle confirmation is attributed to the requested file.** Sidecars are offered only after
  playback started and the embedded streams settled (baseline at attach time); a user
  Select/Attach/Off cancels an unconfirmed attach. Driver `junk-subtitle-is-a-notice`: frames
  keep publishing and a TrackError ("not a subtitle") appears, where acceptance previously saw
  silence.
- **Same-media re-open preserves the session.** Any growth that needs more pixels re-opens (the
  25 % threshold no longer leaves UHD upscaled); the exact picture resumes (near-EOF included);
  pause, user-loaded subtitle files, explicit Off, and audio/subtitle track choices (by
  description, never raw ids) are restored. UI tests: paused reopen command sequence
  `[Seek, Play, Pause, AttachSubtitle]`, Off survives, audio restored by name across renumbered
  ids, near-EOF seek sent, +10 px growth re-opens.
- **Update quiescence.** While an update is applied, `update::is_replacing()` refuses new video
  hosts (test `opening_a_video_while_an_update_replaces_the_exe_is_refused`); a failed apply
  reopens the gate.

## 6c. Third round — the full media matrix found four more real defects

Run on the repaired release build over the regenerated 39-file fixture set (30 cases; UHD
H.264/HEVC, HEVC10, VP9, AV1 ×2, MPEG-4 ASP, MOV, WMV2, FLV, M4V, MPEG-2 PS, multi-track,
sidecars/attachments/encodings, portrait/odd/SAR/rotation, audio-only/no-audio/short/low-fps/VFR,
Unicode name, truncated/empty/garbage, deep path):

- **MPEG-2 program streams** hand playback no usable track geometry (the track list reports zeroed
  or out-of-range fields), and the old setup refused them, making the decoder fail every buffer.
  `vmem_setup` now falls back to the decoder's own picture size when the track description is
  unusable (checked 2..=8192), keeping visible output = coded picture and padded storage separate.
  MPEG-2 PS now publishes 40 frames in the matrix.
- **WMV2/ASF**: the parser reports a picture track with no dimensions, and the engine doesn't spin
  the video output while paused — waiting for the vout size made `Ready` wait forever, which
  deadlocked the app's Ready→Play handshake. `Ready` now waits at most 1.5 s for that size and then
  reports sizeless so Play proceeds; the output configures and frames publish.
- **Truncated and junk containers** opened but never decoded: no output callback, no position
  movement, no error — Quick Look would wait forever. A start-stall gate (12 s after Play with no
  picture and no position) reports "the video did not start" as a controlled session error;
  garbage/truncated now end as visible failures. (The 5 s no-picture gate for playing streams is
  unchanged.)
- **Deep paths (>240 chars)**: libVLC's raw-path MRL truncates/splits them, and the system-wide
  long-path registry flag doesn't apply to an exe without a long-path-aware manifest (adding one
  collides with rustc's embedded manifest). The engine path is now resolved through the volume's
  8.3 alias, assembled component-by-component with `FindFirstFileW` (each lookup only touches
  parents that already fit), with a `file://` URI as fallback. The 290-character fixture plays
  (40 frames) and a hermetic unit test walks a real over-MAX_PATH file.
- Matrix driver expectations corrected (sidecar case needs 20 frames by construction; the
  error-cases' deadline covers the new 12 s start-stall).

## 6d. Final release artifacts and the local verification set (2026-12-08)

Shipped-configuration build (`cargo xtask build stable --arch x64`, Inno Setup 7), sources frozen:

- `dist/arke-0.27.0.exe` — 85.8 MB, SHA-256
  `e6eb5c1fb298d089572619a6ad5f74dfbc38b799e4c9832741cda4ab46495ad7`
- `dist/arke-0.27.0-setup.exe` — 50.4 MB, SHA-256
  `9bae802a7f71edb5fc77599b11c7e3ded10bbe358073a26e583b411250a1ff41`

(Three same-configuration builds were superseded while the matrix and the real-window run kept
finding defects; the artifacts above are the frozen-source build, and every number in §6c/§6d
was re-observed on them.)

Findings from the real-window run and the user report that shaped the last round:

- The original 5 s no-picture gate was position-based, so an immediate resume near the end
  tripped it before the seek's first picture. It is now wall-clock "no output callback for 8 s",
  reset by every `Seek`; a parsed file with no picture, no audio and zero length is an immediate
  "no playable streams" error (before parsing finishes, the app's own open watchdog bounds the
  wait instead). Native case `m02-resume-near-end` publishes after such a seek.
- A host's open watchdog and its "host stopped" event are now session-scoped: closing or
  replacing a session makes them silent, so a slow old open can never error into the next
  session (regression `a_closed_session_never_errors_into_the_next_one`). The real-window run's
  single stale watchdog warning is what exposed this.
- The user's "无法在 Arke 内播放此视频格式" was the installed 0.27.0 (Media Foundation) engine:
  a release `dist` exe shares the installed app's single-instance pipe (session+username), so
  double-clicking it forwarded the folder to the running old app. The new engine was never
  involved; verified by the isolated harness (`--ppid-relaunched --no-resident`) playing the
  same class of media.

The superseded (rejected) delivery artifact was preserved before rebuilding
(`release-20261208/superseded-574a9fb-arke-0.27.0.exe`).

**Seek latency (20 predetermined targets, away from EOF; p95 budget ≤ 1500 ms).** Measured on this
EXE as Seek command → next newly published frame in the shared ring (host-level, not a physical
display event):

| Media | median | p95 | max | over 1.5 s | result |
| --- | --- | --- | --- | --- | --- |
| UHD H.264 MP4 (3840×2160@59.94) | 62 ms | 453 ms | 516 ms | 0 | pass |
| UHD HEVC MKV (3840×2160@59.94) | 78 ms | 79 ms | 79 ms | 0 | pass |

Artifacts: `release-20261208/seek-v6/uhd-{h264,hevc}-seek-results.json`.

**Full media matrix on this EXE — 31/31 passed**
(`release-20261208/matrix-v6/`, driver `matrix-v1.py`; each case starts the real `--video-host`
with an isolated, hash-verified runtime, keeps stdin open, and records Ready/frames/Tracks/errors
and the close code; scope explicitly excludes audible output and physical presentation):

| Group | Cases |
| --- | --- |
| M01 UHD | H.264 MP4, HEVC8 MKV, HEVC10 MKV at 3840×2160@59.94 (40 frames each) |
| M01 FHD | H.264 60/24 (40 frames) |
| M02 containers/codecs | VP9 WebM, AV1 MP4+MKV, MPEG-4 ASP AVI, H.264 MOV/M4V, WMV2 WMV, FLV1 FLV, MPEG-2 PS |
| M02 resume | open → Seek near end → Play publishes (near-EOF resume regression) |
| M03 tracks/subtitles | 3-audio/2-subtitle MKV with engine-confirmed switch + subtitle Off; adjacent `.ass`/`.srt` autoload (ASS preferred); manual attach of binary junk (TrackError), GBK and UTF-16LE sidecars (accepted) |
| M04 shapes/rates | portrait 1080×1920, no-audio, audio-only (Ready without picture), 2 s, 5 fps, VFR |
| M05 awkward | Unicode/#/% name, 290-character path (8.3 alias), truncated/empty/garbage (controlled errors) |

**Real Arke window — 10 minutes steady + 100 close/reopen cycles on this EXE**
(`release-20261208/steady-v6/`, isolated profile, `--ppid-relaunched --no-resident`, 1500×900
window, F fullscreen before the hold; `steady-v6.log`, `resources.jsonl`, screenshots):

- 10-minute steady playback of the 630 s FHD60 clip: screenshots at 5 s (windowed), 11 s
  (fullscreen) and at the end all show live video content; 57 resource samples over 594 s with
  flat memory — main process private 155.3→155.9 MiB, decode host private 224.0→224.7 MiB.
- 100 close/reopen cycles: 100 open samples each with exactly one `--video-host` child, 100
  closed samples with zero; the host log records 102 runtime loads and 102 first displayed
  frames (the steady open, the fullscreen reopen and the 100 cycles).
- Zero session-gate reports in the whole run (no "produced no picture"/"did not start"/"no
  playable streams"/"did not open"): the wall-clock gate, the resume reset and the session-scoped
  watchdog produce no false positives across the full cycle storm. The two "invalid window
  handle" errors at final shutdown also appear with the untouched baseline harness and belong to
  window teardown after CloseMainWindow.

These are the locally verifiable items of the parent verification plan. Still open: physical
3840×2160 display cadence/drop/A-V, native ARM64, signed update/installer lifecycle, UNC
network latency, the native licence/source closure, and any remaining runtime hardening below.

## 7. Still open (explicit gates, not passes)

- Physical 3840×2160 display cadence/drop/A-V measurement and final-presentation correlation
  (PresentMon counts and host callbacks are not display proof). The 120 s steady window, ≤1 %
  drops, ≤80 ms A/V, ≤100 ms freeze gates were not re-run on repaired binaries.
- Runtime hardening left: OS-held usage leases/synchronized GC (the marker is documented as
  historical), constraining DLL/plugin search beyond `LOAD_WITH_ALTERED_SEARCH_PATH`, and the
  native component/source/license closure (payloads still contain FAAD; `COPYING.txt` is GPLv2 —
  no policy exception taken).
- Update/installer: signed A→B upgrade, rollback and a clean-profile offline installer run; the
  x64 installer was built during acceptance but not installed over the user's app.
- Native ARM64 compilation/playback (payload exists and its PE headers were checked; host
  toolchain unavailable here).
- Full media matrix on repaired binaries (codec spread, UNC, subtitle encodings/styles, menus)
  with the real window; the 20-seek latency and 10-minute/100-cycle runs were only done on the
  superseded FHD early build and must be repeated on this binary.
- OS-level widevine/drm, HDR and other excluded-by-PRD items remain out of scope.
