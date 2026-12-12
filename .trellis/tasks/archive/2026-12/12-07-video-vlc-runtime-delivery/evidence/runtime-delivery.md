# Runtime delivery — results (2026-12-08)

How the private libVLC runtime is built, embedded, unpacked and trusted, what was measured, and what
is still open.

## Independent acceptance correction and remediation

The original delivery report below is retained as historical evidence, not an accepted contract. Independent acceptance on 2026-12-08 disproved per-load/retry, concurrent-start, OS-lease, runtime-identity and blanket native-license claims. The former test spawned children serially; the PID marker held no OS lease; Open ignored both supplied runtime identities. Publication occurred before hash verification. The final independently tested EXE hash was `574a9fb07e4b46383f0d4b7499a97ba74c1ec0e34e4f835a8612ee3b29294d68`, not the older hash quoted below.

Inno Setup 7 is available; an x64 installer was compiled during acceptance without installing it or replacing the user's app. Native ARM64, offline install/update/rollback and compliance closure are still pending. Both recorded payload hashes still match, and PE inspection found 239 x64 DLLs (machine 0x8664) and 228 ARM64 DLLs (0xaa64). This is architecture-header evidence, not native playback evidence. Both include FAAD; `COPYING.txt` contains GPLv2, not LGPL. `THIRD_PARTY_NOTICES.md` now records the discrepancy and unresolved component/source/build audit.

The user approved remediation. A standalone harness compiled the actual `crates/app/build.rs` and passed six runtime-presence gate cases: missing payload remains permitted for debug/dev only; release/stable/rc missing and nightly empty fail at the runtime gate; nonempty input proceeds to resource processing. The fixture intentionally lacks `arke.rc`, so downstream resource failure is expected and is not a successful complete build. Source hash and per-case stdout/stderr are in `C:/Users/14244/AppData/Local/Temp/arke-vlc-lab/build-gate-regression-20261208-1/results.json`. This gate does not yet certify complete payload integrity or licensing.

Further repairs landed the same day: the payload tools now require `libvlc.dll`/`libvlccore.dll`/`COPYING.txt` and verify each DLL's PE machine type for the requested architecture; both payloads were regenerated after restoring the `libtransform`/`librotate` video-filter modules that display-matrix streams need (x64 245 files, SHA-256 `ad8f399f47b584c1f0d3c55b9e171c1219e1bca6fe1e5f1985623fffa26672c1`; ARM64 234 files, SHA-256 `3c8afaf581fe15c98c7278f147b4b45310c28faafdc74badbc04231585a62eba`). The app now sends the prepared `libvlc.dll` SHA-256 + pinned version in `Open`, the host hashes the configured DLL before opening media and the engine compares the loaded version prefix (wrong manifest/version rejected, verified natively); user-supplied runtimes are hashed but never loaded in the app process; `prepare()` retries failures instead of caching them. Still open: OS-held leases/GC, loader search restriction, and the native component/source/license closure (FAAD/GPL evidence stands; no policy exception taken).

## Native license inventory — machine-generated (2026-12-08)

`native-license-inventory.md` / `.json` in this directory, produced by
`release-20261208/native-license-inventory.py` from the exact payloads embedded in the release
EXE:

- x64: 245 files, 241 DLLs (all `0x8664`); ARM64: 234 files, 230 DLLs (`0xaa64`).
- Both `COPYING.txt` files are the **GPLv2** text (verified by content, not name).
- `plugins/codec/libfaad_plugin.dll` ships in both architectures (GPL-2.0-or-later via FAAD2);
  the older blanket-LGPL wording is removed from `THIRD_PARTY_NOTICES.md`, which now records the
  discrepancy and the pending FFmpeg/font/subtitle component audit.
- The skipped-folder/module lists in `tools/xtask/src/main.rs` are the source of truth for what
  is not shipped; the trimmed set is exercised by the media matrix rather than assumed.
- Distribution still requires the exact component/source/build audit, corresponding-source and
  replacement route; this inventory does not certify compliance.
- The release's `dist/THIRD_PARTY_LICENSES.md` is byte-identical to the repository copy
  (SHA-256 checked during this run).

## Shipping shape (original delivery report)

The runtime is **inside the same signed executable** as before, so the existing asset names, the
updater's signature/version check, the portable single-EXE download and the installer's contract are
unchanged. Each architecture embeds its own payload:

| Architecture | Payload | Files | Extracted | Compressed | SHA-256 of `payload.zip` |
| --- | --- | --- | --- | --- | --- |
| x64 | `crates/app/assets/vlc/x64/payload.zip` | 243 | 78.7 MB | 36.7 MB | `fa2f7a84e293cf627ebb3a9a0700121a60df438abeb54cdd481d61afa9b21e53` |
| ARM64 | `crates/app/assets/vlc/arm64/payload.zip` | 232 | 67.4 MB | 33.9 MB | `7a7842f4ad3693d5c9341a0e0263a53eaa0e2677997d5d56b08260c92d4c59fa` |

The release EXE grew from 60.1 MB to **85.6 MB** (x64, `dist/arke-0.27.0.exe`,
SHA-256 `e6f393905ee026056da9fcf69f7d32a2735138c31faeee9d81d17431808908d5`) — the payload's 36.7 MB
plus the new engine code, minus compression differences.

`payload.zip` holds `manifest.json` first, then every file. The manifest records the pinned upstream
identity, the architecture, the provenance URL, the native license inventory and — per file — the
relative path, size and SHA-256. `tools/xtask` writes it (`cargo xtask vlc-payload`), and both the
application and the tool derive the cache identity from it.

## Build-time inputs (pinned, verified by hand)

| Artifact | Bytes | SHA-256 |
| --- | --- | --- |
| `vlc-3.0.24-win64.7z` (official) | 39,384,682 | `1ed59c09152e78aff84663fa76efab26057716576db74332858810e5ef54ae1f` |
| `vlc-3.0.24-winarm64.7z` (official) | 35,567,426 | `4c448ca4995bafc4954a4c929bc7dad756eb0a234afc9d58946ad05b8fe51389` |
| `vlc-3.0.24-winarm64.zip` (official; used because the only 7-Zip here is 9.10 and cannot read the ARM64 filters) | 76,738,526 | `f096226211f67f8e06e50cd0d6a948d842db128ff22a676dc1ca1cc6114baba5` |

Every hash was compared against the upstream `.sha256` file before unpacking. Nothing is fetched at
build time by the tool: it reads a directory the developer unpacked by hand, and fails loudly when a
file or the `libvlc.dll` is missing.

## The dependency closure, and how it was checked

`cargo xtask vlc-payload` keeps `libvlc.dll`, `libvlccore.dll`, the runtime's own notices and the
plugin folders the player uses; it drops the application-facing ones (`gui`, `lua`, `skins`,
`access_output`, `mux`, `stream_out`, `services_discovery`, …) and the encoder/network/visual-effect
plugins by name. The list is in `tools/xtask/src/main.rs` with a reason per entry.

The closure was **not** assumed from filenames: the trimmed tree was played through the fixture
matrix (see `../12-07-video-vlc-rendering-proof/evidence/rendering-proof.md`) and this caught one real
mistake — `plugins/video_filter` had been dropped as "visual effects", which silently removed
subtitle compositing (`libblend`). The folder is kept now and only the effect modules are excluded.

Native licenses and the LGPL replacement story are in `THIRD_PARTY_NOTICES.md` (a new section), and
the "Licenses" entry in Settings › About writes that summary after the generated crate texts, so the
native components reach users in the same file. `deny.toml`/`about.toml` are untouched: the video
engine is not a Cargo dependency, so no allowlist was widened.

## Preparation at first use

```
absent/invalid -> identity lock -> unique staging -> verify every file
               -> same-volume rename -> re-verify -> leased for this process
failed/cancelled -> nothing loadable -> retried from the embedded bytes, offline
```

- Root: `%LOCALAPPDATA%\Arke\runtimes\vlc\3.0.24\<arch>\<manifest hash>\` — per user, per identity,
  so two Arke versions can never mix decoders. The tree inherits the profile's user-only ACL.
- Paths are validated before any write: absolute, drive-qualified, UNC, backslashed, alternate-stream,
  traversing and root-escaping names are refused (`safe_relative`, unit-tested).
- The entry count must match the manifest, each entry's name and declared size must match, and the
  uncompressed bytes are hashed. A payload with an extra or missing file is rejected.
- Publication is a rename from `.staging-<pid>` on the same volume, under a per-identity file lock, so
  a second Arke waits and then verifies the winner's directory instead of unpacking a competitor.
- A cached identity is **re-hashed before every use** — no marker file is trusted. Measured cost:
  **0.28 s** for the x64 payload's 78.7 MB on this machine (cold file cache: 0.9 s), on the
  background thread that opens the player, never the UI thread.
- Cleanup only touches this version's and architecture's own identity directories, never the one in
  use, never one with a live lease (`inuse-<pid>.lock` whose process still exists), and never another
  user's profile.

## Measured behaviour

| Scenario | Command | Result |
| --- | --- | --- |
| First use, offline | isolated `LOCALAPPDATA`, no VLC installed | runtime unpacked from the EXE and playback started; no network call is made by construction (the bytes are in the image) |
| First-use latency | `dist/arke-0.27.0.exe`, cold profile | **243 files in 515 ms** (extraction + SHA-256 verification), then the first picture |
| Reuse | second start, same profile | **re-verified 78.7 MB in 92 ms**, no extraction |
| Two processes, one cold cache | four child processes of the test binary calling the real `publish` | exactly **one** reported `prepared=true`, **one** identity directory, no `.staging-*` left, one lease per process (unit test `two_processes_publish_one_runtime`) |
| Damaged cache | one byte overwritten in `plugins/codec/libavcodec_plugin.dll`, then relaunched | detected by the pre-use hash check, **rebuilt in place in 684 ms**, playback worked |
| No runtime at all (a checkout without the payload) | `cargo build` without `assets/vlc` | compiles; Quick Look reports "this build has no video engine; reinstall Arke from an official build" instead of pretending to play |
| Another Arke preparing | two starts at once | second waits on `.prepare.lock`, verifies the published tree, loads it |
| Old host / new build | protocol number in the first message | a host with a different `PROTOCOL` refuses the session ("the video host is a different version") |
| Runtime identity mismatch | version string in the environment and the first message | the host refuses to run against a different runtime version than the one the app prepared |
| User-supplied runtime | `ARKE_VLC_RUNTIME_DIR` | used as-is, logged as unofficial, never mixed with the bundled files (the LGPL replacement right) |

## Still open for this child

- **Installer.** Inno Setup is not installed on this machine (`ISCC` not found), so
  `dist/*-setup.exe` could not be produced or tested. The installer ships only the EXE today
  (`installer/arke.iss`), which is still correct because the runtime is embedded, but "setup
  installs and plays offline" is **pending** until it is built and run. Minimal next step: install
  Inno Setup 6, run `cargo xtask build stable --arch x64`, then install on a clean profile with the
  network off.
- **ARM64 executable.** The ARM64 payload exists and is verified, and the crate compiles for
  `aarch64-pc-windows-msvc`, but this machine has no ARM64 MSVC C runtime/compiler
  (`lib/arm64/msvcrt.lib` absent, `clang`/`cl.exe` for ARM64 unavailable), so the ARM64 EXE could
  not be linked here at all. ARM64 delivery and playback are **pending on an ARM64 build host**.
- **Upgrade/rollback on a real installed copy.** The portable swap path (replace the EXE, run again)
  is the existing updater contract and was exercised by rebuilding and relaunching the same folder;
  a signed A→B upgrade and an explicit restore of a retained A artifact need the release signing key
  and were **not** run.
- **Antivirus quarantine, disk-full and low-disk behaviour** are handled as preparation errors with a
  bounded message, but were not reproduced with a real antivirus or a full volume here.
