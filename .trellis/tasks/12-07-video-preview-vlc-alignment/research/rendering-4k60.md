# Research: 4K/60 output with stable libVLC and Arke GPUI

- **Query**: Determine an evidence-backed rendering path for bundled libVLC 3.0.24 and actual 4K/60 output while preserving Arke Quick Look controls, clipping, input and decoder-process isolation; compare native HWND, a custom stable vout/shared-GPU integration, and CPU memory output; identify prototype order and proof gates.
- **Scope**: Mixed — local patched GPUI/Arke implementation and version-pinned VLC source plus official Microsoft API documentation. Rendering only; subtitle requirements and general distribution research remain with the main agent.
- **Date**: 2026-12-07
- **Status**: Planning only. `task.py current --source` returned none. The explicitly supplied planning directory is the output destination; no task was started.

## Findings

### Decision boundary and evidence labels

**Known:** There is no ready-to-use stable libVLC 3.x → shared GPU texture → Windows GPUI surface path in the inspected tree. Stable native HWND output exists; Windows GPU resource sharing exists; GPUI's superficially promising surface machinery is not implemented on Windows. Connecting these is architecture work, not changing a callback name.

**Important correction:** Native children do **not necessarily cover GPUI controls** here. This backend creates a **topmost DirectComposition visual tree**, which Microsoft explicitly places above child windows. This makes HWND video underneath an alpha aperture in GPUI a credible first investigation, not an established solution. The opaque image/background cannot simply remain unchanged, and visual ordering alone does not solve input.

**Inference:** A is the first bounded UI/composition feasibility probe; C is a useful parallel performance/control baseline; B is the larger single-scene GPU-integration candidate if needed. None is selected for production by this report. No source inspection proves 4K/60 impossible, nor proves any option meets the approved target.

Labels below: **K** = inspected capability/contract; **D** = proposed design inference; **P** = requires runtime proof. R3/R5/R6 and AC6 in `../prd.md:52–72` remain mandatory: no 1080p/30 intermediate disguised by 4K metadata, no silently discarded floating controls, and no in-process decoder substitution.

### Files found and exact local capabilities

For compact citations below, `G/` = `third_party/gpui-pre/src/`, `W/` = `third_party/gpui-pre-windows/src/`, and `A/` = `crates/app/src/`. These are repository-relative paths, not upstream GPUI master.

| File / lines | Evidence |
|---|---|
| `Cargo.toml:28–34,183–188` | Pins gpui-pre/platform/windows 0.3.11 and patches GPUI plus its Windows backend locally. |
| `G/elements/surface.rs:11–40,105–117` | `SurfaceSource` has only an Apple CVPixelBuffer variant; the `surface()` constructor is Apple-only; corner-radius support has a TODO. No Windows texture source. |
| `G/window.rs:5378–5398`; `G/scene.rs:768–774` | `paint_surface` is Apple-only; `PaintSurface` has order/bounds/content-mask but its image payload is Apple-only. |
| `W/directx_renderer.rs:543,989–994` | Windows dispatches surface batches to `draw_surfaces`, which returns `Ok(())` without drawing them. This is a stub, not an import hook. |
| `G/assets.rs:42–49`; `G/window.rs:5280–5314,5359–5374` | `RenderImage` stores CPU image frames; `paint_image` supplies `data.as_bytes(frame_index)` to the atlas and emits a clipped, rounded, opacity-aware sprite. |
| `G/platform.rs:1812–1834`; `W/directx_atlas.rs:75–99,184–215,279–310` | `PlatformAtlas` accepts `Cow<[u8]>`, not a texture/handle. Polychrome textures are BGRA8, `D3D11_USAGE_DEFAULT`, shader-resource bound, `MiscFlags: 0`; upload uses `UpdateSubresource`. |
| `W/directx_devices.rs:47–53,196–226,233–260` | Adapter/device/context are `pub(crate)`; enumerates adapters and chooses the first successful device, with BGRA support. Not an application-level GPU handle API. |
| `G/platform.rs:1254,1337–1339,1410`; `G/window.rs:1221,7841–7844`; `W/window.rs:679–685` | `PlatformWindow` exposes scene drawing/atlas and implements raw-window-handle; `Window` forwards the raw HWND trait, but its platform window field is crate-private. Raw HWND access is real; raw renderer/device access is not. |
| `W/directx_renderer.rs:40–68,996–1023`; `G/gpui.rs:344–353` | Renderer/device members are private or crate-private. Public `GpuSpecs` has names/driver/software status, not adapter LUID or D3D device. |
| `W/directx_renderer.rs:1257–1298,1590–1638` | Private DirectComposition target/visuals; `CreateTargetForHwnd(hwnd, true)`; premultiplied-alpha composition swapchain; alternate HWND swapchain path. No public visual-attachment API was found. |
| `W/window.rs:474–489,537–564,1789–1797`; `W/gpui_windows.rs:47–48` | Existing Arke `WindowKind::AnchoredPopup` backend: owned, non-activating popup, plus exported mouse-passthrough helper. Not a video surface or automatic overlay migration facility. |
| `A/explorer_preview.rs:4143–4232,4388–4856` | Image and floating/fading controls share one stage; portrait has a separate bottom strip. Stage owns click/double-click/right-click/drag behavior. |
| `A/explorer_preview.rs:1477–1493,1553–1624`; `A/shell.rs:805–866` | Session close clears interaction state and closes player; events are generation-filtered; existing frame/control boundary is CPU `RenderImage`, not GPU handles. |

### Code patterns: what a Windows surface actually does today

From `W/directx_renderer.rs:989–994`:

```rust
fn draw_surfaces(&mut self, surfaces: &[PaintSurface]) -> Result<()> {
    if surfaces.is_empty() {
        return Ok(());
    }
    Ok(())
}
```

**K:** Implementing `Element` or calling `canvas` cannot manufacture a GPU import API missing below it. The existing atlas is a CPU-byte interface. A Windows shared-texture element would require changes to the source/scene/window API **and** Windows rendering/resource ownership; adding a Windows enum variant alone would still draw nothing. The existing Apple surface also does not supply a ready-made rounded-corner contract.

**K:** UHD is not excluded by the atlas's declared 16384×16384 maximum (`W/directx_atlas.rs:168–174`), but texture allocation/feature-level support and sustainable upload throughput must be measured. An allocatable 4K image is not a 60fps player.

### A — stable native HWND output, retaining GPUI controls

**K — upstream path:** [VLC header:557–567][vlc-header] supplies `libvlc_media_player_set_hwnd` and requires `WS_CLIPCHILDREN` on the supplied drawable. [events.c:699–704,780–788,846–858][vlc-events] obtains the external parent and creates child/video windows; disabling both VLC mouse and keyboard handling adds `WS_DISABLED` to its parented output window. [direct3d11.c:1696–1738,1313–1324][vlc-d3d] creates an HWND swapchain and presents it; its subtitle GPU-blending option is registered at 69–72,97. This avoids Arke's CPU frame transport, but hardware decode and end-to-end zero-copy are not guaranteed for every media/GPU.

**K — airspace qualification:** `W/directx_renderer.rs:1269` literally calls `CreateTargetForHwnd(hwnd, true)`. [Microsoft's contract][ms-target] says TRUE places this visual tree **above child windows**; a lower tree would be clipped by them. The existing composition swapchain uses premultiplied alpha (`:1606`). Therefore generic “Win32 children always cover the controls” reasoning is wrong for this path. With `GPUI_DISABLE_DIRECT_COMPOSITION` and the HWND swapchain fallback (`:27,1047–1063`), that favorable layering cannot simply be assumed.

**D — first sub-route:** Keep VLC in the isolated host, give it a dedicated native video-container HWND at the stage's physical bounds, and retain Arke's controls in the upper GPUI composition. Expose video through a correctly clipped alpha aperture beneath those controls. This needs an explicit render/composition design: removing `img` or drawing a transparent div does not erase opaque ancestor pixels. A renderer-level aperture/mask or appropriately partitioned composition is additional work, not an existing exported GPUI video element. Do not attempt to bind another topmost DComp target over GPUI's occupied target; Microsoft permits only one target per HWND/layer, and the target HWND must belong to the calling process.

**D — overlay-window sub-route:** If the aperture approach fails, existing owned `AnchoredPopup` support is a concrete primitive for placing GPUI-rendered controls above a native video island. It could retain their appearance and commands, but relocating the controls changes window/input/lifecycle ownership and needs a deliberate design. Portrait's bottom strip can stay outside the island; landscape's draggable/fading bar, volume panel, rate menu, notices and future track popups must remain visible above it. A conventional VLC window with controls simply omitted is **not** an acceptable A implementation.

**P — geometry and clipping:** GPUI content masks, `overflow_hidden`, opacity and rounded cards do not automatically apply to a foreign HWND. Establish either a native window-region/container clip or a composition mask, including rounded edges without video bleeding, correct letterboxing and subtitles. Test moving/resizing, maximized/normal/theater/fullscreen transitions, per-monitor DPI changes, fractional scaling, negative desktop coordinates, minimize/restore, occlusion and menus crossing the card boundary. Synchronize native placement with committed GPUI layout to detect one-frame lag and resize flashes.

**P — input/z-order:** Visual DComp layering does not reroute mouse input. Validate both VLC input-disable flags, HWND enabled state, focus, pointer capture across the draggable bar/seek slider, double-click theater, right-click menu and shortcuts: Space opens/closes, P/K play. Existing popup passthrough is explicitly to windows on the same thread (`W/window.rs:1789–1791`, `W/events.rs:1180–1185`); it is not proof of cross-process click-through. Use owned, not globally topmost, controls; verify other applications, Alt-Tab, modal dialogs, tooltips and fullscreen ordering. Keep fullscreen managed by Arke, not an independent VLC window.

**D/P — process/lifecycle:** Select and document which process owns the container and each VLC child; use the existing raw HWND trait, not a private-device downcast. Cross-process child embedding is a separate risk from texture sharing: differing DPI-awareness contexts and any reparenting require testing ([SetParent contract][ms-parent]). Bind every attach/resize/close to a session generation and HWND lifetime, reject stale completion, hide output immediately on close/crash, stop/release off the UI thread, then destroy/recycle only after teardown or watchdog termination. A host that dies or hangs must not leave orphan windows, audio, focus capture or a stale child attached to a new item. HWND values alone are not durable session identities.

### B — custom version-pinned stable VLC vout plus a patched GPUI GPU renderer

**K:** The stable header explicitly recommends a **custom video-output display plugin** when window embedding is unsuitable ([380–408][vlc-header]). This is not `libvlc_video_set_output_callbacks`, which remains 4.x-only. The stable D3D11 plugin has `set_capability("vout display", 300)` and Open/Close registration (`direct3d11.c:90–113`), pool/prepare/display/control/manage callbacks (`:366–370`), and GPU-picture/SPU machinery. Its build recipe includes C/C++ shaders, conversion/scaling helpers and platform libraries ([Makefile.am:287–310][vlc-build]). A new export-oriented vout is custom native maintenance against the exact VLC source/runtime, not an off-the-shelf 3.x public API.

**K — apparent shortcuts are not the missing public bridge:** Stable `direct3d11.c:99–102,266–283,326–334` contains `winrt-d3dcontext`/`winrt-swapchain` integer options, consumed as in-process COM pointers; the inspected desktop Open path also tries them. `:1042–1048,1143–1150` uses shared resources internally. Neither is a public cross-process frame-export callback or a GPUI import interface. Do not mislabel these as nonexistent, Windows-Store-only, or a supported zero-copy Arke solution. COM pointer values cannot be sent to another process as usable interfaces.

**D — intended dataflow:** host/libVLC custom vout → versioned ring of shared SDR GPU textures containing the final video **and composited subtitles** → GPUI import/cache and draw within the normal scene → existing Arke controls above it. Preserve VLC's presentation clock: publish PTS/sequence when display is due, not merely when decode/prepare finishes. Exporting decoder YUV without VLC's subtitle composition would not meet parity. Prefer a negotiated final BGRA8 surface for the first SDR integration; YUV sampling/color conversion is a separate renderer/shader responsibility. GPU conversion or a GPU-to-GPU copy may still be necessary: “no CPU pixel round-trip” is the credible target, not a blanket literal-zero-copy promise.

**K/D — devices and adapter identity:** GPUI enumerates and takes its first working adapter (`W/directx_devices.rs:205–225`); stable VLC's helper calls `D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, ...)` ([d3d11_fmt.c:332–359][vlc-device]). Their independent defaults are not a handshake. Microsoft [GetSharedResourceAdapterLuid][ms-luid] explicitly says this sharing path cannot open resources across adapters. A patched GPUI API must expose adapter identity/device-generation and import on its existing device; the host/plugin must select/verify the same LUID. `GpuSpecs.device_name` is insufficient. LUID is local to one OS boot. Validate hybrid iGPU/dGPU, monitor moves, decoder-device versus vout-device compatibility, supported formats/bind flags and any GPU-copy stage; a mismatch cannot silently fall back to 1080p/30.

**K/D — process handles:** Use an actually shareable D3D11 resource with the agreed flags, such as `SHARED_NTHANDLE | SHARED_KEYEDMUTEX`; [CreateSharedHandle][ms-handle] and [OpenSharedResource1][ms-open] provide the Windows contract. Transfer NT handles through controlled inheritance or `DuplicateHandle` into the receiving process, not an arbitrary producer-local integer; validate descriptor dimensions/format and import failures. Close transferred handles and retain/release COM resources according to ownership. Cache imports per surface/device generation, not each frame. A named-handle alternative needs access control/collision handling; do not treat it as a free security boundary.

**K/D — synchronization and lifetime:** IPC “frame ready,” a CPU mutex, or VLC unlock alone does not fence GPU work. Specify producer/consumer keys or a supported GPU-fence protocol, command submission/completion, bounded backpressure and retirement acknowledgments for each slot. The UI must never wait indefinitely: [AcquireSync][ms-mutex] can stall; `WAIT_TIMEOUT` and `WAIT_ABANDONED` need explicit handling, and abandoned resources must be recreated. Keep imported textures alive through GPUI scene reuse and GPU consumption; old scenes must not reference overwritten slots. Resize/format change/seek/stop/crash must retire an entire generation safely. Recreate the bridge after device loss; process isolation does not prevent a GPU device reset affecting both processes.

**D — GPUI work boundary:** Add a real Windows `SurfaceSource`/scene payload, draw implementation with shader-resource views, ordering, fit, content mask, rounded clipping, opacity and color/alpha rules; add a narrow adapter/import/lifecycle interface through the platform layer. `W/directx_renderer.rs:40–68` and private DirectComposition state are patch locations, not callable app APIs. B requires at least local GPUI and Windows-backend patches plus host IPC changes, even if the native plugin is built out-of-tree rather than a complete VLC fork.

**Required build/license gate, not an audit:** Produce and test matching custom plugin/runtime artifacts for **native x64 and ARM64**. Availability of both upstream runtimes does not build or validate the custom plugin. Pin compiler/toolchain, VLC headers/internal ABI, dependencies, module discovery/cache and reproducible artifact/source manifests; revalidate on runtime and GPUI upgrades. `direct3d11.c:9–12` is LGPL-2.1-or-later, but copied helpers, linked dependencies and the full shipped closure need their own inventory/notices/source obligations. No license-policy change or blanket waiver is authorized here.

### C — stable CPU custom-memory output

**K:** [Header:386–408][vlc-header] warns of hardware-decode disablement **or** GPU readback, CPU subtitle blending/conversion and extra copying; [vmem.c:245–278][vlc-vmem] copies pixels before unlock and later invokes display. Hardware acceleration is neither universally absent nor assured. Current Arke adds a shared-memory write and `to_vec()` read (`A/video_host.rs:304–370`), `RenderImage`, and GPUI atlas upload (`G/window.rs:5304–5314`; `W/directx_atlas.rs:279–310`). This preserves same-scene controls and process isolation naturally but does not remove those costs.

**K — current hard blockers:** `A/video_host.rs:37–60,153–187` limits area to 1920×1080 and sides to 1920 with two CPU slots; `A/win_video.rs:43–46,412–474` imposes a 33ms minimum publication interval and D3D readback. The PRD already verifies these locators. Negotiated frame sizing, IPC capacity/validation, publication cadence and final physical viewport must all change for R6; source metadata and raising a single constant are insufficient.

**Arithmetic, not benchmark:** 3840×2160×4 = 33,177,600 bytes (~31.64 MiB) per BGRA frame; at 60fps that is **1,990,656,000 bytes/s (~1.85 GiB/s)** for each full-frame payload traversal. Two CPU shared slots alone require ~63.28 MiB, before decoder/reference images, UI copies, atlas and swapchains. A memory copy reads and writes data; this payload rate is not total memory-bus traffic. Integrated/shared-memory GPUs can change the cost profile but do not make the documented copies disappear.

**D/P:** Negotiate correct aligned buffers/stride/BGRA alpha; preserve 3840×2160 for matching fullscreen and reconfigure on size/DPI/mode changes. Drive presentation from playback/display timing, not a replacement magic sleep (16ms is not a 59.94/60fps contract). Instrument readback, conversion, subtitle blend, IPC copy/retry, allocation/atlas churn, upload, UI render and final present separately. Measure bounded queueing, dropped/replaced frames and A/V sync under active controls. A faster ring/reused upload texture might be justified by measurements, but that is implementation work and not evidence of current throughput. If this path passes the full gate on the recorded capable configurations it remains valid; source warnings alone cannot rule out 4K/60.

### Recommended research/prototype order — only after separate approval

1. **Freeze the measurement contract:** use PRD R6/AC6: UHD SDR 3840×2160 at 59.94 and 60fps, a real matching 4K/60Hz-or-higher display and explicitly recorded capable machines; compare the same fixtures against standalone VLC 3.0.24. Include subtitles and controls from the beginning, not after a decoder-only success. Define numeric drop/A-V/latency budgets and sampling windows before selecting a route.
2. **Probe A's hardest issue first:** stable libVLC in a child process + real GPUI native-child geometry + topmost DComp alpha/clipping/input. Prove overlapping draggable controls, portrait strip, one popup, and close/crash/resize before optimizing playback. Then prove full-resolution cadence. Test the backend's DComp-disabled fallback separately; if not supportable, that is an explicit design constraint, not silent UI loss. Evaluate owned control windows only if their required interaction contract can be retained.
3. **Measure C in parallel as the low-integration control case:** a future bounded 4K/60 CPU-output spike can establish the real copy/upload ceiling and compare subtitle/control costs. Headless callback throughput is diagnostic only. This can avoid unnecessary native-plugin work if it passes, or provide concrete evidence when it does not.
4. **If needed, de-risk B in two stages:** first a future same-adapter cross-process shared-texture producer/importer through the patched GPUI scene, including rounded clipping, mutex crash and device recreation; then the exact stable custom VLC vout with real decoder/subtitle timing and both architectures. Synthetic GPU success is not VLC playback acceptance. Complete the native build/license gate before committing to distribution.
5. **Promote only a route that passes both presentation and UI/lifecycle gates.** If A cannot preserve approved UI and C misses performance, B remains research—not permission to ship a reduced A or silently use VLC 4 preview. Bring measured architecture findings to design review; the user should not have to solve the renderer integration.

### Non-negotiable proof gates

- **Actual output:** capture negotiated decoder/vout/export/import texture dimensions and physical viewport. On matching fullscreen, demonstrate a real 3840×2160 image with no 1080p intermediate; verify orientation/aspect, SDR color/range, alpha and subtitle positioning. A screenshot can establish spatial correctness but cannot establish 60fps.
- **Actual cadence:** measure unique displayed frames, repeats/drops and presentation intervals at the final HWND/DWM/GPUI route, using correlated frame IDs/PTS and presentation tracing/observation. Decoder counts, callback counts, libVLC rendered counters or a monitor reporting 60Hz are insufficient alone. Exercise 59.94 versus 60Hz behavior and distinguish playback drops from expected refresh-rate cadence.
- **Sustained budget:** record startup/seek latency, A/V drift, CPU/GPU engines, copy/upload time, resident/shared GPU memory and handle counts during agreed sustained samples with subtitles on/off and active controls; compare against the pinned VLC baseline on identical hardware. Fix numerical pass thresholds and run duration in the acceptance matrix before declaring success; none has been measured here.
- **Approved interaction:** unchanged floating/draggable/fading bar, portrait strip, volume/rate/track popups, Space/P/K and other existing shortcuts, click/double-click, theater/fullscreen, rounded cards and focus. Include DPI/monitor moves, resize and occlusion. Native HWND chosen by sacrificing these is a scope change, not a successful prototype.
- **Failure/lifetime:** rapid cross-item switches, close during seek/reconfigure, killed/hung decoder, pending GPU ownership, minimized/hidden UI, device removal and reopen. UI stays closable, audio stops, old-generation images/windows do not reappear, and memory/handles remain bounded. No blocking cross-process call or indefinite keyed-mutex wait on the UI thread.
- **Shipped configuration:** repeat relevant proof on native x64 and ARM64 with the exact bundled plugin/runtime set and recorded OS/GPU/driver/DPI/DComp mode; include adapter mismatch handling for B. An x64 prototype or an upstream ARM64 download listing cannot establish ARM64 rendering performance. No silent lower-output fallback counts toward R6.

### External references

All VLC links below are tag 3.0.24; Microsoft pages describe OS contracts, not a measured Arke integration. Targeted public text was read in memory; no executable/archive/clone was downloaded.

[vlc-header]: https://github.com/videolan/vlc/blob/3.0.24/include/vlc/libvlc_media_player.h#L380-L408
[vlc-events]: https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/win32/events.c#L699-L858
[vlc-d3d]: https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/win32/direct3d11.c
[vlc-device]: https://github.com/videolan/vlc/blob/3.0.24/modules/video_chroma/d3d11_fmt.c#L298-L359
[vlc-build]: https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/Makefile.am#L287-L310
[vlc-vmem]: https://github.com/videolan/vlc/blob/3.0.24/modules/video_output/vmem.c#L245-L278
[ms-target]: https://learn.microsoft.com/en-us/windows/win32/api/dcomp/nf-dcomp-idcompositiondevice-createtargetforhwnd
[ms-parent]: https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setparent
[ms-luid]: https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgifactory2-getsharedresourceadapterluid
[ms-handle]: https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_2/nf-dxgi1_2-idxgiresource1-createsharedhandle
[ms-open]: https://learn.microsoft.com/en-us/windows/win32/api/d3d11_1/nf-d3d11_1-id3d11device1-opensharedresource1
[ms-mutex]: https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgikeyedmutex-acquiresync

### Related specs / planning inputs

- Read first: `.trellis/tasks/12-07-video-preview-vlc-alignment/prd.md` and `research/libvlc-embedding.md`; the latter supplies the already-established 4.x API boundary, memory-callback contracts and distribution facts.
- `.trellis/spec/` was not inspected or edited in this rendering-only pass; layer-specific implementation guidance must be loaded before any approved prototype/product changes.

## Caveats / not found

- No public Windows GPUI shared-texture/surface import, public D3D-device/LUID accessor, or stable libVLC public GPU-output callback bridge was found. Existing private DComp machinery and popup support are real but do not complete any of A/B.
- Alpha-aperture composition, cross-process HWND behavior, plugin ABI/build feasibility, native ARM64 GPU interop, exact hardware decoding and sustained final 4K/60 are **unverified**. These are prototype gates, not asserted failures or reasons to weaken R6.
- No product/config/policy code, other task files or active-task state was changed; no executable prototype, build, runtime benchmark, installation, full clone or git operation was performed. Only this research file was written.
