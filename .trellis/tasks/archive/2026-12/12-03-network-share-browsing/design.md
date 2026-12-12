# Design: Network Directory Snapshots and Deferred Type-to-Select

## 1. Selected Approach

Use the existing asynchronous listing/snapshot pipeline rather than replacing the Windows enumerator or adding a recursive index. Add a bounded, shared, optionally persistent cache of complete network-directory records, and fix the file-list keyboard path so a still-current unmatched prefix can be retried as entries arrive.

The primary observable improvement is time to useful numeric selection, especially after restart. The existing LARGE_FETCH adapter and metadata-only entry construction remain unchanged in this scope; the actual five-second throughput bottleneck requires measurement.

## 2. Boundaries and Ownership

| Component | Responsibility |
| --- | --- |
| `crates/core/src/network_cache.rs` (new focused module) | Typed raw snapshots, identity/DTO validation, memory budgets, optional disk reader/writer, eviction and invalidation ordering. No GPUI or app-profile knowledge. |
| `crates/core/src/service.rs` | Resolve network identity off the UI thread, restore/filter/sort cached records, enumerate authoritative live data, admit only complete/current snapshots and classify failure retention. |
| `crates/core/src/typeahead.rs` | Existing keystroke grouping and matching rules, plus immutable retry matching without synthesizing input. No filesystem calls. |
| `crates/app/src/network_cache.rs` (new focused module) | One shared production cache accessor; isolated memory-only/test-injected stores. Avoid extending every existing `Services` literal just for this feature. |
| `crates/app/src/paths.rs` | Pure path helper for `%LOCALAPPDATA%\Arke\network-dirs`; no directory creation or disk access. |
| Explorer and its tree/column services | Share the same cache Arc, apply snapshot freshness states, own generation-bound pending keyboard intent and its cancellation. |

Expose the core module through the existing core exports. The app accessor supplies a process-wide production Arc. An Explorer retains its Arc and passes it to its primary service (`explorer.rs:1529-1537`), parent-column services (`explorer_columns.rs:170-192`), and expanded-tree services (`explorer_tree.rs:317-348`). Ordinary tests use independent memory-only stores; explicit cache integration tests can inject a shared temporary store before the first navigation. Keep that injection local to construction rather than introducing a process-global mutable test override.

`DirService::new` remains memory-only by default and gains a store builder. Do not turn `RealFs::read_dir` into a cache: filesystem operations, indexers and recursive search must continue receiving live data.

## 3. Snapshot Identity and Representation

### Network identity

Use `NetProbe::unc()` in the listing worker. Normalize the resolved UNC directory lexically: ordinary/verbatim UNC prefix, separator/trailing-slash handling and case folding. Never perform `canonicalize`, child metadata requests or network existence checks just to form a key.

A drive-letter request is keyed by its resolved share plus relative directory, not by `Y:` alone. If the mapping cannot be established, skip durable lookup/admission instead of guessing from previous data. Resolve the target again before durable admission for mapped paths; a changed target cannot admit that capture. Every UI event retains the user's requested path, not the canonical cache key.

Server-only share enumeration keeps its existing memory-only behavior and is not stored as a durable directory snapshot. SFTP/WebDAV and local directories do not acquire network-directory persistence.

### Disk DTO

Use existing serde/serde_json, with an explicit format version and a dedicated DTO, not serialization derives on runtime `Entry`.

A record carries the full normalized key, a request-start/capture stamp, and either a completed snapshot or an invalidation marker. Each child contains only its name, kind (including directory-link identity), size, modified time, created time and attributes. Encode optional timestamps with signed pre/post-epoch information and checked seconds/nanoseconds so pre-1970 Windows times survive. Reconstruct `Entry` through its constructors.

Do not persist collation bytes, lowercased/display-name caches, localized labels, sort sections, selection, a typed prefix, credentials or file contents. Runtime locale/hidden/sort settings remain authoritative.

The raw snapshot contains hidden entries too. Filter with the CURRENT hiding rules and requested `show_hidden` on every restoration, then sort for the current request and compute hidden counts. The process-local hiding-rule counter is never used as a durable settings identity.

### Validation and resource limits

- At most 32 retained directory keys and 50,000 aggregate raw entries in the shared memory cache. Pending writer captures share this budget; coalesce newer records for the same key rather than accumulating all visits. An individual directory exceeding 50,000 raw entries is not admitted.
- Disk storage: at most 32 owned published records, 128 MiB total and 16 MiB per record. Invalidation markers count as records. Oldest records are evicted when necessary; no new settings UI or time-based expiry policy is required.
- Crossing a cache budget stops cache capture/retention, NEVER authoritative enumeration or displayed entry count.
- Bound bytes before parsing and while serializing. Validate format, embedded full key, child count, timestamp arithmetic, immediate-child names (not empty, dot entries, absolute paths, separators, NUL or alternate-stream forms), and duplicate names. Do not claim raw-UTF16 fidelity beyond the current Entry representation.
- Use a stable key hash for filenames but compare the embedded full key; collision, corruption, incompatible version, truncation or an unavailable profile path is a cache miss. Enumerate/prune only this store's recognized record/temp naming scheme.

## 4. Persistence and Concurrency

Disk lookup runs in the existing listing worker before reconnect/enumeration; it does not compete as a second event producer. Clone shared-memory records under short locks, then release locks before filtering, sorting or disk reads. If another worker fills memory during a disk read, do not overwrite its newer record with the disk result.

A single bounded/coalescing writer per shared store handles puts and invalidations. Assign store-local per-key revisions independently from each DirService's generation. A stale job must pass cancellation/target checks before memory admission and durable scheduling; invalidation supersedes older queued puts. Never rely only on `Job::send()` suppressing stale UI events.

Send the final live event before queueing durable serialization/pruning. The UI and listing-result path never wait for disk flush or writer shutdown. A process exit can lose a not-yet-written snapshot; it must not leave a partially published record. Tests needing durability explicitly drain/wait for the writer rather than sleeping arbitrarily.

For independent processes, use an OS-backed nonblocking cache-directory `File::try_lock()` during publication/invalidation/pruning, not existence of a `.lock` file as ownership. Use `create_new` temporary names containing PID plus a unique per-process sequence, write/flush on the worker, then replace in the same directory without deleting the destination first. Readers observe a complete old or new file. Lock contention or write failure is a skipped cache update, not a navigation failure.

Compare retained publication stamps under the lock and store bounded invalidation markers so an older queued capture cannot replace a known newer record/invalidation while that record is retained. Across processes and clock changes this is best-effort ordering of previous contents, not transactional freshness or an authorization guarantee. Fresh live enumeration is always required, and record eviction can remove history. Do not build an unbounded journal, distributed lock system or database for this cache.

## 5. Directory-Service Data Flow

1. Navigation creates a generation and resets prior watching/intent according to existing rules.
2. Resolve network identity; look for a compatible memory/disk snapshot.
3. On hit, apply current hiding/sort rules and send the existing `cached: true, complete: false` listing. The UI can select from it immediately.
4. Probe/reconnect and run authoritative `Fs::read_dir` with existing independent background work. Keep the current watch-start ordering and no-periodic-polling rule.
5. Without a cache hit, keep approximately 200 ms partial snapshots. With a hit, retain the complete cached view until live completion rather than shrinking it to a partial fresh list.
6. Collect a bounded raw snapshot before hiding filters while building the visible live list. Successful, current, clean EOF permits a final live snapshot and cache admission; budget overflow only disables retention.
7. Send the final sorted live event, apply queued watch deltas as today, then schedule persistence. Restoration and persistence are not authoritative sources for copy/delete/rename/open success.

**Important limitation:** if a target was created after the cached snapshot, cache-hit partial suppression means it becomes selectable when the final fresh snapshot is published, not immediately when the iterator first encounters it. Preserve the typed intent until then. On a cold/no-cache visit it may become selectable in a partial snapshot. Neither path promises discovery before the server returns the target.

### Complete enumeration and failures

`service.rs:525` currently skips iterator errors, and `fail()` only accepts `OUTCOME_PENDING` even after listing has claimed `OUTCOME_LISTED`. Add a listing-owner terminal-error path that works after streaming begins, stops that request's watcher/recheck state, emits one failure and never emits a successful final event or persists a truncated snapshot. Keep probe failures from overriding an already proven responsive listing.

`recheck_dir()` must also stop on incomplete/error enumeration rather than `filter_map(Result::ok)` producing false removals. Only a clean full recheck can derive removals; no error/cancelled recheck becomes a durable snapshot. A fully successful recheck may refresh the raw cache within the same budget/revision rules, without recursively arming another recheck worker. Watch deltas need not cause immediate disk rewrites; snapshots are always presented as previous contents.

Classify retention before errors are localized. Carry an explicit keep/discard disposition through `IoEvent::ListFailed` rather than treating every `FailKind::Other` alike:

- Offline/unreachable/temporary transport failure: retain previous contents, visibly stale; existing retry/login actions remain applicable.
- Explicit access denial/authentication failure or definitive missing directory: invalidate the matching memory/disk key and discard the matching displayed cached view. Never clear an unrelated old/current folder.
- Other refresh failures: retain a previous complete cache, but label it as previous contents whose update failed, not categorically "server unreachable."

Adjust the app cache-status representation enough to distinguish refreshing, offline and other refresh failure. Reuse existing strings for refreshing/offline; if a generic refresh-failed label is needed, add it in all seven locales. Clearing invalidated rows must preserve an actionable failure page/path, not pretend an empty directory loaded successfully.

## 6. Deferred Type-to-Select Contract

Keep the existing one-second input grouping and prefix/cycling semantics. Add an immutable matching operation so retry does not update `last_input`, append characters or cycle again. Freeze a retry's search anchor by entry name rather than a row index that changes during sorting.

Explorer owns at most one pending intent: target generation/path, current prefix/match semantics and a stable-name anchor. Superseding actions synchronously clear/replace this owned state; retry has no asynchronous callback, so a separate revision counter is unnecessary. No typed text is persisted to disk or logged.

### Input and retry

- Continue honoring list focus, modifier filtering, rename/search exclusions, space preview and media shortcuts.
- Accept printable typing even before the target model exists. Use an empty list for a pending different-folder navigation; never match `view()` from the previous folder.
- Match immediately against the correct current-generation displayed list. On success, reuse `select_index` for selection, collapsed-section reveal and scrolling.
- If unresolved while initial/live refresh is pending, retain the intent. After an accepted snapshot has committed navigation and run normal content maintenance, retry against the current displayed entries.
- Success clears only deferred intent, not the normal grouped input buffer. A later actual key can continue its prefix normally.
- A final live snapshot gets one final retry before clearing a no-match; failure clears deferred intent. Cached/incomplete snapshots do not end it.

### Superseding actions

Cancel deferred selection at user-action entry points, including arrows/Home/End/page selection, row/blank clicks or marquee start, Escape, rename, search/filter/path input, explicit navigation/refresh, externally requested selection, and teardown. Cancel even if that action selects no row. A new prefix replaces the previous intent. Do not hide this logic in unconditional resets inside `select_index`, which is also used by automatic retry.

An automatic same-target rescan may transfer a still-owned intent to its replacement generation; explicit navigation or F5 supersedes it. Cached-to-live replacement and background sorting preserve an existing selected name rather than choosing again or stealing a newer manual selection.

## 7. Measurement and Validation

Use at least 7,001 mixed fake entries and the numeric examples, with gated initial/partial/final delivery. Prove ordering rather than fragile wall-clock thresholds: selection must happen before releasing the delayed live completion when the target is already visible, and must happen after later target publication without a new key.

Record first useful list, numeric selection, live completion, initial open wait, cumulative partial-snapshot work and final sorting separately. Existing enumeration timing includes partial work, so do not compare its `sort` field alone as all sorting cost. Use baseline and candidate runs in the same environment; distinguish empty app cache from truly cold Windows/server caches.

Native GPUI verification uses an isolated profile and real blank-area keyboard input, selection highlighting, scrolling, refresh and restart. A local/synthetic pass does not establish SMB throughput. If the actual mapped share is unavailable, state the missing verification. Never point the mutating `--bench list` harness at the working share.

## 8. Compatibility, Rollback and Review Gates

- No settings migration, new dependency, server modification, registration change, service install or search-index conversion is required.
- The new disposable cache format is versioned and isolated. Older builds ignore it; newer incompatible versions treat it as a miss. Rollback does not require restoring profile settings or touching the share.
- Core cache/store/service tests and UI input tests are separate review slices, followed by integrated restart/cache-selection tests.
- Files most sensitive to regression are `service.rs` (complete/error/watch sequencing), `explorer.rs` (navigation/focus/selection), and the three cache injection sites. Review every stale generation, hidden-rule and incomplete enumeration boundary.
- The remaining technical unknown is measured cold SMB throughput: the working Y: mapping is unavailable in the implementation session. The user approved implementation with "开始" on 2026-12-03; commit/release/push remain unauthorized.
