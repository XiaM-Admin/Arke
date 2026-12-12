# Bundle and maintain the private VLC runtime

## Goal and Parent Contract

Deliver version-pinned x64/ARM64 libVLC with Arke's portable EXEs, setup packages and updater, with offline preparation, coherent version identity and native license/source inventory. Owns parent R4/AC4; see the [parent PRD](../12-07-video-preview-vlc-alignment/prd.md).

## Background and Dependencies

Current releases and setup distribute a single EXE (`tools/xtask/src/main.rs:686-743`; `installer/arke.iss:123-124`); portable updates swap that EXE (`crates/app/src/update.rs:546-579`). Startup deletes `.old` (`crates/app/src/update.rs:588-597`), so durable rollback history does not already exist. Native plugins are not covered automatically by Rust-only license reports.

Audit can proceed using the proposed VLC 3.0.24 baseline before child 01 finishes. Final payload selection requires child 01's accepted output-module contract. Product changes require final-plan approval, activation and resolution of component-specific compliance gates; no blanket GPL/LGPL policy relaxation is approved.

## Requirements

- RD1: Each architecture's signed distributable is self-contained; no separately installed VLC, PATH/CWD/media-directory dependency or target-machine runtime download.
- RD2: Build-time payloads are pinned by upstream/build identity, architecture and complete hashed file manifest. Native dependency closure includes selected codecs, output, audio, subtitle/font and transitive components.
- RD3: Prepare runtime files off the UI thread with bounded, transactional, path-safe extraction and concurrency. Never load partial, mismatched, unverified or mixed-version closures.
- RD4: Retain coherent app/host/runtime identity during simultaneous instances, updates, replacement failure, explicit rollback and cache cleanup. Old signed artifacts can rebuild their own payload offline.
- RD5: Inventory native licenses, notices, sources and replacement/relinking obligations before production distribution. Record measured compressed/extracted sizes and architecture-specific differences. Existing checks stay enabled.
- RD6: Handle cancellation, lock-owner death, low disk, antivirus quarantine, interrupted extraction and missing/tampered cache as recoverable runtime-preparation failures without freezing the file manager.

## Acceptance

- [ ] Clean x64 and ARM64 Windows machines with network disabled and no VLC installation run portable/setup playback using their own embedded matching payload.
- [ ] Deterministic manifests and exact native source/license inventory are reviewed, including any narrowly approved policy change and applicable replacement/relinking mechanism. Unsatisfied obligations block distribution.
- [ ] Traversal/absolute/ADS/duplicate/case-collision/link/reparse/oversize payload tests reject unsafe entries without out-of-root writes or DLL loads.
- [ ] Concurrent first use and interrupted/failed extraction converge to one fully verified identity or a nonfatal retryable error; UI cancellation/close remains responsive.
- [ ] Upgrade from a pre-runtime build, A-to-B upgrade, swap failure and restoration/reinstallation of a retained signed A artifact work offline. Old-main/new-host mismatches are rejected; active playback is coordinated with replacement.
- [ ] Cache reuse is verified rather than trusting a marker. Cleanup does not delete active leases or other users' profiles; all-user setup and current-user cleanup boundaries are tested.
- [ ] Report artifact hashes, payload/runtime/plugin versions, compressed/extracted size deltas, first-use extraction latency and recovery results. No production release is published by this task.

## Non-goals

A new update protocol/server, rollback-history UI, zero-disk-write portable mode, automatic system VLC installation, unrelated installer/CI changes and blanket native-license exceptions.
