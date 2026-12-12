# Private runtime delivery design

## Contract and Build Inputs

Follow the [parent design](../12-07-video-preview-vlc-alignment/design.md) runtime/update contract. The proposed release shape embeds one architecture's compressed runtime and manifest in its Arke EXE, preserving existing signed EXE/setup names and updater trust boundaries. A developer acquisition step may fetch verified upstream inputs; target-machine first use never fetches anything.

`xtask` prepares a deterministic file set from pinned verified inputs. The manifest includes version/build/architecture, path/hash/size entries, source provenance, plugin/dependency relationships and license/source inventory. Build failures identify missing or mismatched input; do not silently fall back to an arbitrary installed VLC. Keep native notices alongside existing Rust notices and include any required source/relinking materials according to the approved audit result.

Do not decide the trimmed module set solely from filenames. Child 01's selected output route and child 03's required matrix determine the closure; audit transitive DLL dependencies and actual codec/subtitle/font behavior on both architectures. Full archive size is not the trimmed payload size.

## Preparation State Machine

```text
Absent/invalid -> identity lock -> unique staging -> full validation
              -> same-volume atomic publication -> verified Ready -> leased use
Cancelled/failed -> no loadable partial result -> later offline retry
```

Root: `%LOCALAPPDATA%/Arke/runtimes/vlc/<version>/<arch>/<manifest-hash>/`. Serialize publication by identity, not a global UI-blocking mutex. A competing preparer validates the published result after the winner completes. Lock-owner exit and cancellation must release handles/staging ownership without accepting an incomplete directory.

Validate every archive entry against manifest limits and normalized relative paths before creating it. Reject traversal, absolute/drive/UNC paths, alternate streams, duplicate/case-colliding names, links/reparse redirection and unexpected files. Verify hashes/sizes before publication and revalidate a cached executable closure before load. Use owned restricted directories and safe open/rename semantics; do not rely on a completion marker, canonicalization alone or unsafe follow-then-delete recursion.

No loading from the extraction staging area. Start the decoder watchdog only after runtime preparation succeeds. Preparation errors carry bounded actionable UI messages; diagnostics separate phase, identity and cause without exposing unnecessary user-media details. Closing the preview cancels its interest and never waits synchronously for extraction.

## Loader, Leases and Cleanup

Use absolute owned paths and constrained DLL/plugin search, without VLC user config, CWD, media directories or ambient plugin environment. Check version/architecture/manifest identity before accepting the host handshake. Runtime integrity is not protection against an already compromised same-user process and is not a substitute for a sandbox.

Hold a per-runtime usage lease for each active host; cleanup only touches verified owned inactive identities. Multiple application versions coexist; avoid mutating the active closure. Rebuild corrupt inactive identities transactionally; a quarantined active file causes a controlled host failure/restart, not an in-place mixture.

All-user install continues to use per-user caches. Uninstall may clean the invoking user's verified inactive owned caches, but must not walk other user profiles or delete in-use runtime trees. Leaving an inactive cache for later bounded cleanup is safer than deleting unknown files. A restored older EXE can reconstruct its runtime even if its old cache has been removed.

## Update Compatibility and Rollback

Coordinate host creation with the existing replacement/restart flow. Stop/quiesce playback and prevent new media-host launches during replacement; reject incompatible host handshakes even if a stale process launches the new `current_exe()`. On swap failure, restore original launch state. Do not accept commands across protocol/build/architecture/runtime mismatches.

Preserve existing replacement-failure rollback and signed-download verification. Test explicit recovery using a retained prior signed EXE/installer; do not advertise permanent `.old` retention or a rollback UI. Keep preferences/resume format unchanged, and never downgrade an active runtime directory in place.

## Compliance Gate

The audit must reconcile immutable/hash-verified default runtime loading with LGPL replacement/relinking obligations where applicable; the mechanism is not assumed solved. Before final payload sealing, document the exact obligation and compliant build/distribution/replacement route. If it requires policy or packaging changes beyond the approved design, return for a scoped review. Neither LGPL headers nor IPC/dynamic loading establish the license status of all plugins/dependencies.

## Approved Repair — 2026-12-08

The parent remediation authorizes repairing the failed delivery, not sealing or shipping its unaudited payload. Implement in bounded slices: first normalized manifest/archive validation, exact cached inventory and fully validated unique staging before publication; then retryable owned preparation, OS-held leases and synchronized mutation/GC; finally private loader, verified identities and update quiescence. Each slice must preserve the other worker's file ownership and expose unfinished lifecycle gates rather than claiming the runtime accepted.

A user replacement runtime must never be loaded into the file-manager process merely to query its version. Probe/version validation belongs in the isolated host. Hold a lease across verification, spawn and the entire host lifetime; drop it only after the child is reaped. No permanent cached failure or forever-trusted successful path. Reparse checks must cover opened objects and ancestors, not only lexical path strings. Unknown/active cache trees are retained, not recursively deleted to make preparation succeed.

## Failure Evidence

Unit tests cover transaction/path/manifest/lock behavior. Native fault injection covers interrupted publication, concurrent startup, quarantine/missing files, disk-full behavior, update replacement races and active-cache cleanup. Verify on a clean account/offline environment using exact x64/ARM64 EXEs and setup outputs; mocked extraction alone is not delivery acceptance.
