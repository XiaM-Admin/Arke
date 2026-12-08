# Integrated verification design

## Evidence Model

Use the parent's media/performance acceptance as the source of truth. Each result identifies requirement/case, build commit plus dirty-diff identity if applicable, EXE/setup hash, architecture, runtime manifest hash, fixture hash, environment, command/action, timestamps, measurement tool/version and evidence location. Status is pass, fail or pending with a reason; absence of a crash is not a compatibility pass.

Do not claim reproducible release identity from a dirty build without recording its exact source state. Fixture manifests include container, codec/profile/bit depth, dimensions/cadence, audio/subtitle tracks, expected text/sound/selection and provenance. Keep private user media out of reports unless explicitly supplied for that purpose.

## Test Layers

| Layer | Establishes | Does not establish |
| --- | --- | --- |
| Unit/fake shell/protocol | State, validation, event ordering, failure handling and UI contracts | Actual codec/subtitle/presentation performance |
| Isolated real host | Real open/decode/audio/track events and bounded process behavior | GPUI overlay correctness or final displayed cadence |
| Native Arke window | Actual interaction, subtitle/audio selection, composition/focus/lifecycle | Distribution correctness on another architecture/setup |
| Final presentation instrumentation | Source-frame-to-visible-output pacing, resolution and synchronized A/V | Broad all-hardware performance guarantees |
| Clean offline install/update test | Payload completeness, matching loader/runtime, extraction and recovery | Legal compliance without component/source audit |

## Performance Method

Reuse the measurement method validated by child 01; if it cannot observe the final shipped route, revise/review the method before claiming a result. Begin warm-up at first actual presentation, measure 120 seconds after three seconds, and retain separate opening/seek/mode-transition results. Expected distinct source frames are the dropped-frame denominator; normal 59.94-to-60Hz refresh repeats are not drops.

Record fullscreen physical 3840×2160 output and verify no 1080p intermediate. Compare standalone VLC 3.0.24 and Arke with identical media, hardware, display, subtitle state and comparable decode conditions. Measure observer overhead and uncertainty, especially for visible-frame identity and the proposed 80 ms A/V limit. A screenshot, decoder frame counter or Present call count by itself is insufficient.

Measure 20 predetermined local seeks and define target-frame/audio-restored endpoints and timestamp tolerance before execution. Record local open <=5 seconds and UNC <=8 seconds only under qualifying fixed conditions after runtime readiness; additionally report total first-use time including extraction. Use a known server/link/cache setup for UNC cases and report outages separately. Long-run tests include at least 10 minutes of continuous playback and 100 controlled close/switch/reopen cycles, sampled for memory/handles/audio/window leaks.

## Fault and Delivery Matrix

- Real host crash/hang/EOF and close while preparing/opening; late frames/track events must not reach a new generation.
- Subtitle malformed/missing/quarantined cases, both sidecars, manual cancellation/failure, forced/default tracks and explicit off against late discovery.
- Runtime absent/corrupt/mismatched, concurrent extraction, interrupted publication, lock-owner exit, insufficient disk and antivirus removal using disposable test environments.
- Pre-runtime -> new build and A -> B update, failed replacement, surviving old main versus new host, retained signed A artifact restore with A cache both present and absent.
- Portable and current-user/all-user setup boundaries, invoking-user cache cleanup, active runtime leases and multiple users without cross-profile deletion.

Use exact final x64/ARM64 EXEs and setup assets on clean native systems. Cross-build success or emulation can be supplemental functional evidence, not native ARM64 4K60 acceptance.

## Isolation and Reporting

All destructive/fault tests target disposable profiles/VMs, temporary runtime roots and dedicated media only. Use isolated APPDATA/LOCALAPPDATA, `ARKE_NO_FOLDER_HANDLER=1` and `--no-resident`; do not interrupt the user's active Arke or system services. Capture stdout/stderr to files and keep host stdin open while observing playback.

Report a requirement-to-evidence table, quantitative samples/distributions, deviations and environment limitations. Baseline-check unrelated suite failures on unchanged source in the same environment. A missing GPU, ARM64 machine, physical display, measurement resolution or compliance artifact leaves acceptance pending. Final review is a readiness report, not authorization to sign/publish a release.
