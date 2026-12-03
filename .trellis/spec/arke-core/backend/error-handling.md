# Error Handling

## 1. Scope / Trigger

Directory-listing failures cross the filesystem, service, snapshot store and UI boundaries. These contracts apply to `crates/core/src/service.rs`, `service/watch_hub.rs` and `network_cache.rs`; they do not define every core error policy.

## 2. Signatures

```rust
IoEvent::ListFailed { generation: Gen, path: PathBuf, error: String,
                      kind: FailKind, cache: CacheDisposition }
CacheDisposition::{Retain, Discard}
NetworkCache::put(&self, key: &str, entries: Arc<Vec<Entry>>,
                  started: SystemTime, still_current: impl FnOnce() -> bool)
NetworkCache::invalidate(&self, key: &str, started: SystemTime,
                         still_current: impl FnOnce() -> bool)
```

`DirService::with_cache(Arc<NetworkCache>)` injects a shared store. The default is isolated and memory-only.

## 3. Contracts

- A cached listing has `cached: true, complete: false`; only clean live EOF produces a successful final listing. Iterator errors are terminal even after a partial snapshot.
- `FailKind` selects user-facing recovery; `CacheDisposition` separately decides whether previous contents remain usable. Classify before localization and normalize Windows HRESULT error codes to their low word.
- Failed/cancelled rechecks must not infer removed entries. Stop the failed request's watches and suppress subsequent listing/delta/rescan events.
- Resolve mapped paths with `NetProbe::unc`; use lexical UNC directory identity, not the drive letter. Revalidate mapping before admission and during rechecks. Changed mapping requests a rescan instead of invalidating the old target.
- Both `put` and `invalidate` evaluate `still_current` under the admission lock. A caller-side generation check alone does not close the cancellation race.
- Cache lookup may read disk and belongs on a listing worker. Send live-final before admission; production UI never calls `flush`. Construction, admission and Drop do not wait for disk writes.
- Persist only raw complete hidden-inclusive entries; restore with current hidden/sort rules. Version 1 records retain name/kind/link-directory identity/size/modified/created/attributes, not contents, credentials, input or runtime decorations.
- Bounds: 32 memory keys, 50,000 aggregate retained/queued/active entries; 32 disk records, 128 MiB total, 16 MiB per record. Exceeding a cache budget never truncates the live listing.
- Cross-process `try_lock`, unique `create_new` temporary files and atomic same-directory replacement protect publication. Lock contention skips a cache update. Stamps/tombstones are bounded best-effort ordering, not authorization or a transactional freshness guarantee.

## 4. Validation & Error Matrix

| Condition | Service/cache result |
| --- | --- |
| Offline or transport interruption | Retain previous complete snapshot; report failure |
| Definite missing path, denied access, authentication failure | Discard matching snapshot using guarded invalidation |
| Other iterator/refresh error | Retain previous complete snapshot; no final success or truncated admission |
| Recheck fails midway | No inferred removals or replacement snapshot |
| Mapping changes before/during recheck | NeedsRescan; do not compare targets or invalidate the previous target |
| Stale generation at admission | No put or invalidation mutation |
| Malformed, incompatible, oversized or wrong-key disk record | Cache miss; continue live enumeration |
| Storage unavailable or publication lock busy | Best-effort miss/skipped update; navigation remains functional |

## 5. Good / Base / Bad Cases

- Good: reopen a temporary store with empty memory, publish previous contents, then replace them after a gated successful live enumeration.
- Base: no cache entry; emit ordinary partial snapshots and a complete live list.
- Bad: an iterator yields several entries then errors; treating that prefix as complete would persist missing rows and may delete valid UI entries.

## 6. Tests Required

- `network_cache::tests`: metadata round-trip, malformed records, bounded retention, concurrent publication, reopen, and admission-lock cancellation for both put and invalidation.
- `service::tests::an_iterator_failure_after_a_partial_snapshot_is_terminal`: a failure follows a partial snapshot without final success.
- `an_interrupted_refresh_keeps_the_last_complete_snapshot` and `an_interrupted_recheck_never_infers_removals`: prior complete contents survive truncation.
- `definite_denials_invalidate_but_transport_failures_keep_previous_contents`: test both Win32 and HRESULT forms.
- `a_remapped_recheck_rescans_without_invalidating_either_target`: remap before and during an interrupted read; both target records remain intact.
- `a_restarted_service_shows_raw_cached_entries_before_live_completion`: restored entries use current hiding rules and precede the delayed live result.

Use fake filesystems and temporary stores; never run the mutating `--bench list` harness on a working share.

## 7. Wrong vs Correct

Wrong: `if current() { cache.invalidate(key, stamp); }` permits cancellation while waiting for the cache lock.

Correct: `cache.invalidate(key, stamp, || current());` evaluates ownership while holding the admission lock. The same requirement applies to successful snapshot admission.
