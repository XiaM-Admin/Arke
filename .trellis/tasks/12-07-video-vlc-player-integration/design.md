# Player integration design

## Entry Contract

This design specifies stable boundaries, not an unproven renderer. Before implementation, incorporate child 01's exact surface/ownership/synchronization decision and child 02's runtime identity/loader API. Review material changes. The [parent design](../12-07-video-preview-vlc-alignment/design.md) remains the cross-child contract.

## Engine and Host

Retain `VideoPlayerHandle` as the control/lifecycle entry and `--video-host` as the decoder boundary. Introduce the libVLC backend using stable 3.0.24 bindings with explicit native object/event lifetime ownership. Do not load media codecs in the file manager or rely on a system VLC installation.

Validate the app/host/protocol/architecture/runtime handshake before opening media. Open paused, publish usable metadata, then follow existing Ready -> resume seek -> Play sequencing. Apply volume/mute/rate through engine APIs and retain engine-confirmed state. Cleanup detaches callbacks before releasing player/runtime resources and invalidates the session before late events can reach UI state.

Integrate the accepted presentation route without a fixed 1080p-area/33 ms clamp. Any buffer/window/GPU transport contract is supplied by child 01; a large constant change alone is not implementation of the output requirement. Preserve current file URL escaping/UNC semantics and extension entry gates unless a verified fixture requires a separately reviewed change.

## Track Protocol

Central definitions in `shell.rs` describe track kind, opaque engine ID, name/language/source, availability and confirmed selected IDs. The host wire decoder is the single validation owner; UI code consumes typed snapshots. Bound IPC payload size and sanitize control characters in labels without discarding legitimate Unicode names.

Commands select an audio ID, a subtitle ID/off, or attach a local/UNC subtitle. Include session generation and request/intent identity for asynchronous outcomes. ES add/delete/selected events trigger a fresh engine snapshot; list changes must not reinterpret an old index or overwrite explicit off. Setter failures return a nonfatal track error and the actual engine selection, not an optimistic checkmark.

If attachment/selection confirms later than the user's newer request, publish current facts but do not replay obsolete intent. On media change, discard all IDs, pending requests and discoveries from the previous generation.

## Subtitle Discovery and UI

Disable VLC's uncontrolled user configuration/broad auto-discovery. Enumerate only same-directory exact-stem `.ass`/`.srt` off the UI thread; UNC access can fail or take time without delaying close/switch. Apply the reviewed PRD default (ASS before SRT when both exist) only while no explicit newer subtitle choice/off exists. This precedence is proposed for final review, not independently user-approved.

The native file picker filters supported sidecars and accepts local/UNC files; cancellation is a no-op. Successful manual load selects the new track only if the request remains current. Failure leaves previous picture/sound/selection and shows a nonfatal localized message. Do not promise detecting all mojibake; validate the bounded fixture encoding set and observable parse failures.

Expose subtitle and audio entries using existing popup/control conventions rather than VLC controls. Menus show useful names/languages, one confirmed selection and subtitle Off; manual subtitle loading remains reachable with no existing track. Popup focus, dismiss/Esc, overlay fade suppression, dragging, portrait layout and fullscreen positioning follow current preview behavior. Explicitly test native-video overlap and file-picker focus return.

## Lifecycle and Failure

PreparingRuntime, Opening, Ready/Playing/Paused/Ended and Error are distinguishable phases without moving blocking work to the UI thread. Closing or switching first invalidates the generation/removes its surface and audio interest, then retires the host asynchronously with bounded termination. Kill/wait supervision remains effective even if libVLC stop/release hangs.

The private loader/protocol rejects mismatches during updates. Lost runtime files, device loss, bad media or rejected tracks produce appropriate fatal-to-session or nonfatal-to-track outcomes; they do not retry forever or fall back silently. Preserve existing resume deletion rules for short/nearly-ended/ended playback.

## Tests

Extend fake-shell tests for snapshots, engine-confirmed selection, reordered events, late discovery, manual-load cancellation/failure, off persistence and UI regression. Extend host tests for protocol validation, generation retirement, failure and termination. Real media/native UI tests separately prove codec, sound, subtitles, focus/surface behavior and output; mocks cannot establish those outcomes.
