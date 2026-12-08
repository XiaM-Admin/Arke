# VLC alignment design

## Status and Decision Boundaries

Planning only. The [PRD](prd.md) owns approved scope and proposed final-review defaults/thresholds. No playback experiment or native-component audit has passed. VLC 3.0.24 is the proposed pinned stable baseline; no 4.x-only API or production renderer is assumed available.

The four children separate rendering proof, private-runtime delivery, player integration and distributable verification. Child 01 uses a pinned standalone prototype runtime, not child 02's unfinished package. Child 02 may audit in parallel, but its final dependency closure follows the selected renderer. Child 03 requires both contracts; child 04 verifies their exact integrated outputs.

## Architecture and Ownership

```text
Local/UNC video + user intent
  -> Quick Look session/controller (GPUI)
  -> versioned typed host commands and surface geometry
  -> isolated --video-host (validated private runtime + libVLC)
  -> engine state / track snapshots + selected presentation route
  -> Quick Look controls + final displayed picture/audio

Verified build inputs -> per-architecture embedded runtime payload
  -> background extraction transaction -> immutable per-user runtime
  -> matching host/runtime handshake -> playback
```

- `shell.rs` owns the typed playback boundary; `video_host.rs` owns wire validation, child supervision, generation and transport. Track/UI code must not parse raw JSON or infer selected tracks from click state.
- `explorer_preview.rs` owns interaction and UI projection, not decoder callbacks, DLL discovery or extraction. Existing prefs/resume semantics stay unchanged.
- The isolated host owns libVLC objects, event callbacks, track IDs, runtime loading and audio/video lifetime. No media parsing or native decoder loads in the file-manager process.
- `xtask` owns verified build-time inputs, payload identity and release inventory; the application owns runtime preparation; installer/updater preserve the complete signed-EXE distribution contract.
- Changing file classification is unnecessary for the current matrix. Any proposed new extensions must have fixtures and core tests rather than a speculative extension expansion.

## Rendering Selection Gate

| Candidate | Proof required | Decision rule |
| --- | --- | --- |
| Stable libVLC native HWND below GPUI DirectComposition | Correct transparent aperture/clipping including opaque ancestors, overlay z-order, rounded edges, input/focus, per-monitor DPI, normal/theater/fullscreen, cross-process ownership/destruction and non-DComp behavior | First prototype; accept only with existing controls and final-display metrics intact. |
| Stable memory callbacks into Arke image presentation | Aligned buffers/stride/format, ownership through asynchronous consumption, subtitle correctness, bounded latest-frame transport and actual UHD pacing/copy costs | Measure as a control/alternative; reject or accept using evidence, not CPU-bandwidth arithmetic alone. |
| Custom stable-version VLC vout plus Windows GPUI GPU surface | Build/plugin ABI and license closure, same-adapter device handshake, real duplicated share handles, GPU synchronization, subtitles, device loss and x64/ARM64 | Not implicitly selected or authorized by prototype approval. Produce and review a concrete expanded design if simpler candidates fail. |

Windows `SurfaceSource` support is absent and `draw_surfaces` is currently empty; DirectComposition support alone does not solve embedding. Do not call VLC 4.x GPU callbacks from a 3.x design or describe custom output as a ready-made integration. Never silently fall back to 1080p/30, in-process decoding, VLC chrome or lost GPUI controls.

Surface generation, physical-pixel viewport, DPI/scale and visibility travel with the active session. Resize/mode changes replace or update the active surface without applying late callbacks to its successor. Hide/detach invalid native windows immediately; all process waits and GPU waits are bounded and off the UI thread. The proof result must select exact surface ownership and teardown ordering before production code is dispatched.

## Playback Protocol and State

- The initial handshake identifies protocol version, application build, architecture, runtime version/manifest hash, session generation and selected output route. Reject mismatches before media load; a new host accidentally launched from an updated `current_exe()` is not compatible merely because its process starts.
- Preserve Play/Pause/Seek/SetVolume/SetMuted/SetRate and engine-confirmed Rate events. Extend commands with select-audio, select-subtitle/off and attach-external-subtitle. Track IDs are opaque engine IDs scoped to a media session, not list indices.
- Publish complete typed track snapshots with kind, ID, display name, language, source and confirmed selection. Engine ES changes trigger a fresh snapshot. A successful setter call alone is not proof of audible/visible selection; query/observe the engine and publish the result or nonfatal rejection.
- Attach generation and monotonic request/intent identity where asynchronous completion can supersede user intent. Explicit subtitle choice/off wins over older automatic discovery. Changes to the track list must not reapply an obsolete default.
- Bound and validate wire messages, dimensions, lengths and path inputs at the host boundary. Track text is untrusted display text. Diagnostics go to stderr/log files, not the JSON event stream; do not dump private paths/media unnecessarily.
- Retain open-without-autoplay, Ready, clamped saved seek and then Play. Keep local/UNC media-open deadlines after runtime preparation; separate PreparingRuntime from Opening so extraction never blocks UI or spends the decoder watchdog.
- EOF, crash, hang, protocol error, failed DLL load and device loss retire the session once, stop audio and release native surfaces/handles. The next file gets a fresh host/session. Child-process isolation is crash containment, not a security sandbox claim.

## Subtitle and Track Policy

The proposed exact-stem/ASS-before-SRT policy is in the PRD and requires final-review approval; it is not an already confirmed user preference. Disable uncontrolled VLC configuration and broad subtitle discovery, and implement deterministic adjacent-file discovery off the UI thread. Do not inherit an installed VLC's subtitle, plugin or playlist preferences.

Discovery loads recognized external files into the current session, then applies the reviewed default only if no newer explicit intent exists. Manual loading uses the normal native file picker and validated local/UNC paths; failed attachments retain the last confirmed state. Test forced/default embedded tracks against the approved precedence, not an assumed VLC preference. Explicit off survives seek, speed changes, metadata refresh and late auto-discovery until a new media session.

Use existing control/menu patterns for subtitle and audio entries; preserve speed-menu behavior, fading/drag inhibition while a popup is open, keyboard focus and Esc order. No new global hotkeys or persistent track preferences. All user-facing labels and failures follow existing locale/theme conventions.

## Runtime Distribution Contract

Proposed layout: each architecture's signed Arke EXE embeds its own compressed runtime payload and manifest. The manifest pins upstream/build identity, architecture, relative file paths, SHA-256 hashes, sizes and license/source inventory. This keeps portable/setup/update assets self-contained; it does not promise zero-disk-write portable operation.

Runtime root proposal: `%LOCALAPPDATA%/Arke/runtimes/vlc/<version>/<arch>/<manifest-hash>/`. Each process uses only its matching immutable identity, never a user-installed VLC or a media/CWD DLL search path. All-user installs still prepare per-user runtime caches; no elevated shared-writable decoder cache.

Preparation runs in the background with a process-safe identity lock, unique same-volume staging, bounded extraction, complete verification and atomic publication. Reject absolute/traversal paths, alternate stream names, duplicate/case-colliding entries, links/reparse redirection and files beyond manifest limits. Restrict the owned tree to the current user and necessary system principals using the existing platform security model; never weaken inherited permissions for convenience. A completion marker alone is insufficient to trust a reused executable tree.

Revalidate the finished closure before load, bind search paths to that closure and ensure locked/leased runtime files cannot be replaced by cooperative cleanup while active. Same-user malicious process compromise is outside the cache integrity threat model. Interrupted publication, lock-owner exit, cancellation, low disk and antivirus removal leave no loadable partial runtime; retries rebuild from embedded verified bytes without network access. Loading failures stay nonfatal to the file manager.

Immutable versions coexist. Cleanup uses active leases and validated owned paths; do not recursively remove an arbitrary user-selected or reparse-point directory. An older signed EXE must reconstruct its own payload offline, so rollback must not depend on retaining a cache. All-user uninstall must not enumerate/delete other users' profile data; current-user owned-cache cleanup is bounded and must preserve in-use versions.

## Updates, Rollback and Licensing

Existing `update.rs:561-597` rolls back a failed EXE replacement and deletes `.old` on startup; it is not a durable version history. This plan preserves failure rollback and tests explicit restoration/reinstallation of a retained previous signed artifact, not a new rollback UI or indefinite `.old` retention.

Coordinate host launch with update replacement: quiesce active playback before swap/restart, prevent new launches during replacement, and validate the host handshake. Replacement failure re-enables the original build; a surviving old process must never drive an incompatible new host. Immutable cache identity prevents plugin mixtures across versions. Preserve current preferences/resume files and existing signed asset name/version checks.

Audit the actual dependency closure of the selected output/codec/subtitle modules, including transitive DLLs, build options, notices, source availability and any redistribution obligations. Rust `cargo-about` output alone is insufficient. Hash-locked runtime loading must be reconciled with applicable LGPL replacement/relinking rights before sealing the design; dynamic loading or process separation is not a legal-compliance conclusion. Produce an explicit component-scoped proposal before changing any license policy, allowlist or distribution obligations. Do not disable checks.

## Validation and Rollback Shape

The PRD owns the matrix and candidate thresholds. Child 01 defines a valid measurement method; child 04 repeats it on the exact release-mode distributables. Instrumentation must connect source PTS/frame identity to final visible presentation and audible synchronization, not only callback/decode counts. Record inability to measure rather than declaring a pass.

Use isolated APPDATA/LOCALAPPDATA, generated/permitted media and independent app instances with `ARKE_NO_FOLDER_HANDLER=1` and `--no-resident`. Native desktop interaction is required; browser or fake-shell checks do not substitute for the Arke window. Preserve unrelated working-tree changes and user app state. Failed prototypes remain isolated/revertible experiments; no release, push or broad revert is part of this planning approval.
