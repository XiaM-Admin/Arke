# Research: Stable Windows libVLC embedding for local video preview

- **Query**: Verify a released Windows libVLC 3.x baseline, SRT/ASS and audio-track APIs/modules, memory-output constraints, runtime distribution/architectures/sizes, licensing boundaries, and probes required before compatibility/performance promises. Explain bundled runtime versus user-installed VLC without selecting an approach.
- **Scope**: External — public VideoLAN upstream sources/docs only; Arke architecture facts below were supplied by the caller, not independently re-searched.
- **Date**: 2026-12-07

## Findings

### 1. Released baseline: VLC/libVLC 3.0.24

**Pin 3.0.24 for this planning comparison.** This is evidence of an available release, not an assertion that no newer release exists:

- The [official Windows download page](https://www.videolan.org/vlc/download-windows.html) currently offers version 3.0.24, including win64 and winarm64 installers and portable archives.
- The [versioned release index](https://download.videolan.org/pub/videolan/vlc/3.0.24/) contains the source archive, checksums/signature, and Windows platform directories. Windows archive entries are dated 2026-09-21; corresponding signatures are dated 2026-09-22, before the requested cutoff.
- [Tagged NEWS, lines 1–5](https://github.com/videolan/vlc/blob/3.0.24/NEWS#L1-L5) says `Changes between 3.0.23 and 3.0.24:`. Public API and implementation evidence below uses this same release tag.
- The [official libVLC page](https://www.videolan.org/vlc/libvlc.html) explicitly describes major version **3 as stable**, and **4 as preview/development**. The caller's immutable master revision [`3526ec09…/NEWS`](https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/NEWS#L1) says `4.0.0-dev`; it is not the stable baseline.

Source links below are release-tag/version-pinned; they are not an audited source-to-binary reproducibility proof. Only the explicitly identified master contrast uses an immutable commit URL.

### 2. User-visible decision — runtime supply is separate from video output

| Choice | What the user experiences | Planning consequences |
|---|---|---|
| Bundle a private, versioned libVLC runtime | Playback works without installing VLC separately; Arke retains its own Quick Look UI/shortcuts. App download/disk footprint grows. | Arke ships and updates the native runtime and plugins; needs an exact dependency/license inventory and architecture-specific artifacts. |
| Load a compatible user-installed VLC runtime | Smaller Arke download, but users must install/provide a compatible VLC before these capabilities work. Missing, wrong-architecture, moved, or upgraded installations can break availability. | Detect and validate the complete matching runtime, provide an understandable unavailable state, and constrain supported versions. Portable installations may require a user-selected directory. |

Both choices can use libVLC **inside Arke's playback host**. The second does **not** mean launching `vlc.exe` with its separate player UI. Neither choice decides CPU-memory versus native-window rendering. After this research, on 2026-12-07 the user selected a bundled fixed-version runtime and accepted package growth plus portable/setup/update/license-notice work; the PRD records that decision. Output integration and final implementation approval remain pending.

### Files Found — upstream source map

All paths in this table refer to upstream `videolan/vlc` tag `3.0.24`, not Arke files.

| File Path | Description |
|---|---|
| `include/vlc/libvlc_media_player.h` | Playback, track selection, memory callbacks, HWND embedding |
| `include/vlc/libvlc_media.h`, `libvlc_events.h` | External slave inputs, metadata parsing, track-change events |
| `modules/demux/subtitle.c`, `modules/demux/mkv/matroska_segment_parse.cpp` | External text subtitles and embedded Matroska tracks |
| `modules/codec/subsdec.c`, `libass.c`, `Makefile.am` | Text decoding, ASS rendering, module/dependency build targets |
| `modules/text_renderer/Makefile.am` | FreeType renderer and platform font dependencies |
| `modules/video_output/vmem.c`, `src/video_output/video_output.c` | Memory copying, callback lifecycle, output thread |
| `extras/package/win32/package.mak`, `NSIS/vlc.win32.nsi.in` | Windows package layout and installation registry |
| `src/modules/bank.c` | Plugin directory discovery/cache behavior |
| `COPYING.LIB`, `modules/codec/x264.c`, `modules/access/dvdnav.c` | Library license and concrete GPL/dependency boundaries |

### 3. Code patterns: subtitles, audio selection, controls

**Stable public APIs** ([media-player header](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h)):

| Capability | API and release-tag evidence |
|---|---|
| Enumerate/select embedded or loaded subtitle tracks | `libvlc_video_get_spu_count`, `get_spu_description`, `get_spu`, `set_spu`; [lines 1211–1244](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L1211-L1244). Selection uses description `i_id`, not list position. |
| Add an external subtitle during playback | `libvlc_media_player_add_slave(player, libvlc_media_slave_type_subtitle, uri, select)`; [lines 1001–1021](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L1001-L1021). It also updates the attached media's slave list. |
| Attach before parsing/playback | `libvlc_media_slaves_add`; [media header lines 825–847](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media.h#L825-L847) explicitly names `.srt` and requires calling before parsing or playing. Use a correctly encoded URI. |
| Subtitle timing | `libvlc_video_set_spu_delay`, in **microseconds**; [lines 1246–1268](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L1246-L1268). Delay does not persist to a new media. |
| Enumerate/select one audio track | `libvlc_audio_get_track_count`, `get_track_description`, `get_track`, `set_track`; [lines 1809–1842](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L1809-L1842). IDs are not array indices; setters can fail. This is selection, not simultaneous mixing. |
| Refresh track state | `libvlc_MediaPlayerESAdded`, `ESDeleted`, `ESSelected`; [event header lines 79–81](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_events.h#L79-L81). Release description lists with `libvlc_track_description_list_release`. |
| Existing playback controls | Play/pause/stop [lines 245–275](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L245-L275); time/position [lines 787–823](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L787-L823); rate [lines 917–925](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L917-L925). Seeking is format-dependent; successful `set_rate` does not guarantee the underlying input honors it. Resume persistence and Arke fullscreen/shortcuts remain application behavior. |

**Native subtitle pipeline, not merely API existence:**

- External SRT/SSA/ASS: [`subtitle.c:223–228`](https://github.com/videolan/vlc/blob/3.0.24/modules/demux/subtitle.c#L223-L228) registers `subrip`, `ssa1`, `ssa2-4`, `ass`; [lines 709–723](https://github.com/videolan/vlc/blob/3.0.24/modules/demux/subtitle.c#L709-L723) produce `VLC_CODEC_SSA` or `VLC_CODEC_SUBT`.
- Embedded example: the Matroska demuxer maps `S_TEXT/UTF8` to text and recognizes `S_TEXT/SSA`, `S_TEXT/ASS`, `S_SSA`, `S_ASS` at [lines 2125–2145](https://github.com/videolan/vlc/blob/3.0.24/modules/demux/mkv/matroska_segment_parse.cpp#L2125-L2145). This establishes MKV support paths, not every subtitle/container combination.
- SRT text goes through [`subsdec.c:181–196,228–235`](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/subsdec.c#L181-L196), including encoding configuration, then a text renderer. [`text_renderer/Makefile.am:6–50`](https://github.com/videolan/vlc/blob/3.0.24/modules/text_renderer/Makefile.am#L6-L50) builds FreeType with Windows/font/shaping dependencies.
- Styled ASS uses [`libass.c:62–69,141–145`](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/libass.c#L62-L69). It loads attached fonts at [169–212](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/libass.c#L169-L212) and calls `ass_render_frame` at [456–459](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/libass.c#L456-L459).
- [`codec/Makefile.am:181–190,223–224`](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/Makefile.am#L181-L190) identifies `liblibass_plugin`/`libsubsdec_plugin` targets and libass/FreeType linkage; [376–405](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/Makefile.am#L376-L405) defines the conditional avcodec audio/video decoder module. Container demuxers, decoders and audio output must accompany track-selection APIs.

Actual archive plugin inventory was not extracted. Styled ASS fidelity, Chinese encoding/font fallback and embedded-font behavior still need playback samples. `SRT` subtitle evidence here is the SubRip parser, **not** VLC's unrelated SRT network-transport feature.

### 4. Memory callbacks versus HWND output

The stable header's warning is explicit ([lines 380–408](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L380-L408)):

> “Rendering video into custom memory buffers is considerably less efficient than rendering in a custom window as normal.”

It documents all of these costs:

- Hardware decoding is either disabled **or** requires a relatively slow GPU/DSP-to-main-memory copy; it does not promise hardware decoding always works or is always disabled.
- Subtitles/OSD are blended by the CPU; conversion/scaling/cropping/reorientation may also run on the CPU.
- VLC reference pictures are copied into application buffers between lock and unlock. [`vmem.c:245–278`](https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/vmem.c#L245-L278) actually calls `picture_CopyPixels`, then unlock, then the separate display callback. This path is not zero-copy.

**Buffer/FFI contract:** [header lines 293–377](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L293-L377) require 32-byte-aligned plane addresses; per-plane pitches/line counts must cover the plane, with multiples of 32 recommended. Setup may change chroma, dimensions and `opaque`; zero buffers means failure. Unlock precedes presentation; display is scheduled by the playback clock. [Lines 424–457](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L424-L457) distinguish fixed format from setup/cleanup callbacks and warn that the fixed-format API assumes equal pitches across planes.

**Lifecycle/thread evidence:** [`vmem.c:123–172,224–233`](https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/vmem.c#L123-L172) stores callbacks/private data and runs cleanup during close. [`video_output.c:196–197`](https://github.com/videolan/vlc/blob/3.0.24/src/video_output/video_output.c#L196-L197) creates an output thread; [1784–1818](https://github.com/videolan/vlc/blob/3.0.24/src/video_output/video_output.c#L1784-L1818) runs its display loop. Reinitialization stops/restarts output at [1614–1644](https://github.com/videolan/vlc/blob/3.0.24/src/video_output/video_output.c#L1614-L1644).

Integration consequences to validate: callbacks are not UI-thread callbacks; keep function pointers/private state/buffers alive until output teardown completes; account for reconfiguration; do not treat unlock as proof an asynchronous UI reader has finished. Probe row padding, negotiated dimensions, channel/alpha layout rather than assuming `RV32` is already the application's premultiplied BGRA contract. Synchronization and rapid stop/reopen must be tested.

**Native HWND:** [`libvlc_media_player_set_hwnd`, lines 557–567](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L557-L567) embeds video into an application window and requires `WS_CLIPCHILDREN`. It does not require VLC player chrome. This is the upstream-recommended performance route, but GPUI overlay composition, native-child clipping/z-order, focus, DPI, resizing, fullscreen and shortcut routing are unproven. Key/mouse input handling can be disabled via [lines 1073–1100](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L1073-L1100); that alone does not prove correct Arke input routing.

**Do not substitute 4.x APIs:** immutable master [`libvlc_media_player.h:1233–1241,1380–1417`](https://github.com/videolan/vlc/blob/3526ec09fc2454559262b1ef906e9b9a784d059d/include/vlc/libvlc_media_player.h#L1380-L1417) exposes `libvlc_video_set_output_callbacks` and D3D11/OpenGL engines, explicitly marked **LibVLC 4.0.0 or later**. These are not 3.0.24's public GPU callback APIs. The 3.x warning instead mentions a custom VLC video-output plugin when window embedding is unsuitable; that is a different integration scope, not an existing stable equivalent API.

### 5. Runtime files, installation detection, architectures and size

A runtime is **not just `libvlc.dll`**. It needs matching `libvlccore.dll`, the required native plugin tree, and the DLL/data dependency closure for those modules. Keep version/architecture consistent across the set.

- Upstream [`package.mak:28–48`](https://github.com/videolan/vlc/blob/3.0.24/extras/package/win32/package.mak#L28-L48) names the two libraries/import libraries. [Lines 50–85](https://github.com/videolan/vlc/blob/3.0.24/extras/package/win32/package.mak#L50-L85) copy runtime libraries/executables, plugin subdirectories, notices, locale data and conditional/support resources such as Lua, skins, BD-J and HRTFs. This is the **full VLC package recipe**, not proof every resource is necessary for local preview; headers/import libraries are SDK material, not runtime substitutes.
- [`bank.c:509–555`](https://github.com/videolan/vlc/blob/3.0.24/src/modules/bank.c#L509-L555) discovers `<lib directory>/plugins`, uses a plugin cache, and adds `VLC_PLUGIN_PATH`. A plugin cache does not replace DLLs. A reduced bundle's exact required-file manifest remains **unverified**.
- The installer records `HKLM\Software\VideoLAN\VLC\InstallDir` and `Version`: [`vlc.win32.nsi.in:12,555,573–575,780–782`](https://github.com/videolan/vlc/blob/3.0.24/extras/package/win32/NSIS/vlc.win32.nsi.in#L778-L782). It explicitly handles registry bitness. This is an installation-location hint, not proof of compatible DLLs/plugins or coverage of portable installs.
- **Both native Windows x64 and ARM64 packages exist for 3.0.24**, confirmed by the versioned indexes below. Do not repeat the older assumption that stable 3.x has no Windows ARM64 release. The process loading the DLLs must match their architecture; x64 and ARM64 plugins cannot be mixed. A separate helper/emulation strategy, minimum ARM64 OS requirements, and hardware-decode parity were not validated here.

Official directory indexes expose exact byte counts **without downloading archives**:

| Official artifact | Bytes listed |
|---|---:|
| [win64 `vlc-3.0.24-win64.7z`](https://download.videolan.org/pub/videolan/vlc/3.0.24/win64/) | 39,384,682 |
| win64 `vlc-3.0.24-win64.zip` (same index) | 82,765,861 |
| [winarm64 `vlc-3.0.24-winarm64.7z`](https://download.videolan.org/pub/videolan/vlc/3.0.24/winarm64/) | 35,567,426 |
| winarm64 `vlc-3.0.24-winarm64.zip` (same index) | 76,738,526 |

These are compressed **full VLC distributions**, not a libVLC-only size estimate. **Trimmed runtime compressed size, extracted footprint, and Arke installer/download delta are unknown.** No binary archive, installer or executable was downloaded or inspected. Checksums/signatures are listed upstream; future artifact verification must actually check them.

### 6. Licensing/build-distribution checks — no legal conclusion

- The stable public header is **LGPL-2.1-or-later** ([lines 11–14](https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L11-L14)); the official libVLC page identifies LGPL 2.1. That does **not** characterize the complete VLC distribution or every plugin/dependency.
- Concrete GPL plugin example: [`modules/codec/x264.c:10–13,32`](https://github.com/videolan/vlc/blob/3.0.24/modules/codec/x264.c#L10-L32) declares GPL-2.0-or-later. This is an **encoder**, not evidence that H.264 playback requires x264.
- Concrete dependency boundary: [`modules/access/dvdnav.c:9–28`](https://github.com/videolan/vlc/blob/3.0.24/modules/access/dvdnav.c#L9-L28) has an LGPL source header but explicitly warns that linking its GPL dependency normally subjects the compiled module to GPL terms. Reviewing only the wrapper source license is insufficient.
- Upstream [`COPYING.LIB:231–309`](https://github.com/videolan/vlc/blob/3.0.24/COPYING.LIB#L231-L309) addresses source distribution, notices, modification/reverse engineering and shared-library/relinking arrangements. [VideoLAN legal guidance](https://www.videolan.org/legal.html) also calls out sources of included underlying libraries, trademarks and codec/patent issues; its jurisdiction-specific statements are not universal clearance.

Before choosing a distributable build, check: exact shipped DLL/plugin/dependency licenses and build flags; corresponding dependency sources/patches/build material; applicable notices/license texts and source-delivery arrangements; library replacement/relinking requirements; GPL component boundaries; applicable codec/patent and trademark obligations. A custom reduced build needs both license inventory and compatibility testing. Neither dynamic loading, an IPC boundary, nor detecting the user's installation is by itself a legal determination. No Arke policy was inspected or changed.

### 7. Technical probes before product promises

1. **Compatibility:** a bounded matrix of actual local containers, codec/profile/bit-depth combinations, malformed files and Unicode/long paths. A filename extension or available demuxer is not proof the decoder/profile works. Upstream itself says “most multimedia files” ([README:9–10](https://github.com/videolan/vlc/blob/3.0.24/README#L9-L10)), not all formats.
2. **Subtitles/audio:** embedded MKV SRT/ASS and external SRT/ASS; CJK encodings, attached/missing fonts, styles/position/karaoke, timing after seek/rate changes, subtitle off, track IDs/languages/default/forced tracks and audio switching/A-V sync. Validate against the actual distributed plugin set.
3. **Performance/output:** compare memory callbacks with native HWND using target GPUs on x64 and ARM64; log actual hardware-decode use, dropped frames, CPU/GPU load, upload/copy cost, seek/startup latency and A/V sync. A 3840×2160×4-byte×60 stream alone is 1,990,656,000 bytes/s before additional copies; this is arithmetic, not a benchmark.
4. **Existing pipeline boundary:** caller-verified Arke uses double-slot CPU BGRA frames, a 1080p-area cap and a 33 ms publication interval. Retaining those limits does not deliver original-resolution 4K/60 presentation, even if libVLC decodes a 4K/60 source. No application inspection was duplicated.
5. **HDR:** native stable D3D11 output contains HDR10 metadata handling ([`direct3d11.c:1223–1241`](https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/win32/direct3d11.c#L1223-L1241)); that is not proof the CPU-frame/GPUI route preserves HDR. Probe 10-bit precision, primaries/range/transfer function, HDR metadata, SDR tone mapping, OS HDR setting, display capability and final swapchain. The 3.x memory-format callback exposes chroma/dimensions/strides, not the 4.x HDR metadata callback contract. HDR10, HLG and Dolby Vision must not be conflated.
6. **Lifecycle/UI/deployment:** rapid open/close/reopen, teardown during callbacks, media reconfiguration, sleep/device loss, focus/shortcuts/overlays/fullscreen, missing plugins, installation upgrades, version mismatch and architecture mismatch. No performance or format-completeness promise is established by API inspection alone.

### External References

The versioned/immutable source links and official archive/doc links are attached directly to each finding above. No third-party package, wrapper documentation, API-rate-limit retry, or development-nightly binary was used as stable-release evidence.

### Related Specs

Not inspected: this assignment authorized upstream research only. Application packaging/spec/policy review remains with the main agent.

## Caveats / Not Found

- Planning only: bundled runtime supply is now selected, but output integration remains undecided; no implementation approval is implied.
- No installation, executable download, foreign-code execution, full-repository clone, application/config/license-policy edit, task activation or git operation was performed.
- Exact binary plugin/dependency inventory, minimal runtime size, ARM64 OS/hardware parity, real playback results, legal compatibility and 4K/60/HDR behavior are **not verified**.
