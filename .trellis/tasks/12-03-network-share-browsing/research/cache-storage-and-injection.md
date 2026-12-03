# Research: Cache storage patterns and directory-service injection

- **Query**: Identify existing app cache/storage paths, serializers and snapshot formats, atomic-write and multi-process patterns, and actual DirService/NetCache ownership and injection sites. Establish constraints for repeat UNC browsing after restart without broad service/UI review.
- **Scope**: Internal. `service.rs` inspection limited to ownership, constructor, cache-key and stored-data shape; listing orchestration remains with the main agent.
- **Date**: 2026-12-03
- **Repository root**: `C:/Users/14244/Desktop/Code/Arke`

## Findings

### Files Found

| File Path | Description |
|---|---|
| `crates/app/src/paths.rs:1-97` | Centralized roaming/local/temp path policy and existing names. |
| `crates/core/src/fs.rs:206-217` | Durable temporary-write/flush/rename helper. |
| `crates/core/src/thumb_cache.rs:29-71,172-238,310-404` | Optional memory/disk cache, version marker, stable keys, error-as-miss behavior. |
| `crates/app/src/media.rs:59-65` | Process-static shared cache, disk disabled in tests. |
| `crates/app/src/search_history.rs:63-77,143-159,168-225,287-320` | JSON DTO, app-wide store, background initialization and serialized/coalesced writer. |
| `crates/app/src/settings.rs:1360-1414,1517-1523` | Ordered writes within one process and durable JSON replacement. |
| `crates/core/src/index.rs:2474-2562,2997-3082` | Versioned binary, memory-mappable search-index format and bounded layout checks. |
| `crates/core/src/index_service.rs:1015-1068,2163-2227` | Saved-index selection, alternate-file handling and writes. |
| `crates/app/src/global_search.rs:749-803,1294-1317` | Existing persistent network indexes and mapped-target-aware names. |
| `crates/core/src/service.rs:123-183,200-229` | Per-service NetCache; no injected persistent store. |
| `crates/app/src/explorer.rs:305-312,1250-1258,1522-1545` | Shared Services versus per-Explorer directory/search service construction. |
| `crates/app/src/explorer_columns.rs:170-192` | Additional directory service for each parent-column listing. |
| `crates/app/src/explorer_tree.rs:317-348` | Additional directory service for each expanded tree node. |
| `crates/app/src/instance.rs:258-305` | Resident ownership through first named-pipe instance, not a disk-cache lock. |

### Code Patterns

#### 1. NetCache is per DirService, not process-wide

The exact ownership (`service.rs:123-128,200-209`):

```rust
pub struct DirService {
    fs: Arc<dyn Fs>,
    current: Arc<AtomicU64>,
    sink: Sink,
    probe: Option<Arc<dyn NetProbe>>,
    cache: Arc<Mutex<NetCache>>,
```

```rust
pub fn new(fs: Arc<dyn Fs>, sink: Sink) -> Self {
    Self {
        fs,
        current: Arc::new(AtomicU64::new(0)),
        sink,
        probe: None,
        cache: Arc::default(),
```

Every constructor allocates a new cache. The Arc shares that cache with the service's jobs (`service.rs:240-247`); it is **not** a global singleton and is not shared just because `Services.fs` is shared.

Production scope:

1. `main.rs:710-720` builds one cloneable `Services` bundle containing shared `fs`, `shell`, `remotes` (`explorer.rs:305-312`). There is no directory-cache member.
2. `Workspace::make_pane` clones this bundle and creates a new Explorer (`workspace.rs:1421-1438`). A tab has one or two panes (`203-208`).
3. `Explorer::new` calls `start_services` (`explorer.rs:1250-1258`), which constructs a new `DirService` and attaches the shell NetProbe (`1529-1537`). Thus the main cache is **per Explorer pane**, not merely per process or strictly per tab.
4. Parent-column listings and expanded tree nodes each construct another `DirService` (`explorer_columns.rs:170-192`; `explorer_tree.rs:317-348`). Parent replacement drops its prior service (`explorer_columns.rs:162-167`).

The three app constructor sites above are the concrete places any directory-store injection must cover. `with_probe` (`service.rs:224-229`) is an existing optional-builder precedent, but no `with_cache`/persistent-store hook currently exists.

#### 2. Existing cached data is a view snapshot, not a portable serialized record

The inspected cache shape (`service.rs:138-170`) retains `Arc<Vec<Entry>>`, `SortSpec`, `show_hidden`, `hidden_rules_version`, and `hidden_count`. Its key helper performs only lowercase lossy text conversion and trimming trailing backslashes (`162-164`). That helper alone does not resolve mapped drives, unify verbatim/ordinary UNC, or encode server identity.

Consequences grounded in the existing types:

- `Entry` and `EntryKind` do **not** derive Serialize/Deserialize (`entry.rs:6-43`). They contain `Arc<str>` names and sort keys, `Option<SystemTime>`, attributes, a `OnceLock<Arc<[u8]>>` collation cache, and optional localized display names.
- `Entry::new` reconstructs the lowercase key and resets collation/display name; `with_created` supplies creation time (`entry.rs:127-153,194-198`). These are usable reconstruction primitives, not a current disk format.
- Collation bytes are explicitly memory-only because Windows updates can change them (`collate.rs:7-13`); a disk representation cannot safely treat these bytes as durable ordering keys.
- Hiding-rule generation is a **process-local counter initialized to zero**, bumped when settings change (`entry.rs:47-66`). Persisting that number alone would not identify the same hiding rules in another process/restart. The existing cache also depends on `show_hidden` (`service.rs:167-170`).
- Names in current Entries are already lossy UTF-8 from Win32 names (`winfs.rs:1048-1052`); exact raw-UTF-16 round-tripping is not guaranteed by the current Entry model. A new storage contract should not claim more fidelity than its source supplies.
- `SystemTime` here can represent pre-1970 Windows timestamps (`time.rs:45-72`). A serializer that only keeps unsigned Unix seconds would not automatically preserve all existing values.

No persistent immediate-directory listing DTO or reusable generic listing-disk-cache abstraction was found. There are useful specific cache/store precedents below, not a ready-made NetCache serializer.

#### 3. Storage paths and dependency availability

`paths.rs` distinguishes:

| Root | Current examples | Evidence |
|---|---|---|
| `%APPDATA%\Arke` | settings, folder views, workspaces, shelf, search history, known_hosts | `paths.rs:4-5,33-46,53-60` |
| `%LOCALAPPDATA%\Arke` | index, menu icons, thumbnails, updates, recycle-bin records | `paths.rs:6-7,38-50,63-90` |
| `%TEMP%\Arke\remote` | Remote downloaded files | `paths.rs:8,93-97` |

The helpers read environment variables on every call, never touch disk, and return `None` when the profile variable is absent (`paths.rs:10-14`). This allows isolated test profiles. `CONTRIBUTING.md:63-65` requires temporary test data, these centralized app paths, and English code/docs.

`serde` with `derive` and `serde_json` are already workspace dependencies (`Cargo.toml:95-97`) and directly available in `arke-core` (`crates/core/Cargo.toml:39-40`). `memmap2`, hashing and synchronization dependencies already exist too. The declared serde features do not include `rc`; direct serialization of Arc-heavy Entry is not currently enabled by its type/declaration. No need for a new database/serialization dependency is established by the existing patterns.

The local-cache category is an existing home for **rebuildable machine-specific state**, but there is currently no network-directory-cache path function. This is a path/injection seam, not approval to add a setting or storage feature.

#### 4. Existing concrete persistence patterns

**A. Durable replacement helper** (`core/fs.rs:206-217`):

```rust
let mut file = std::fs::File::create(tmp)?;
file.write_all(bytes.as_ref())?;
file.sync_all()?;
drop(file);
std::fs::rename(tmp, path)
```

Callers create the parent directory and choose the temp path. Settings, folder views, workspaces, shelf and search history use this. It provides complete-file replacement and a data flush; it is **not** a lock, merge protocol, exclusive temp-name allocator, or multi-process ordering mechanism.

**B. JSON app-wide stores.** SearchHistory is a GPUI global entity with `Option<PathBuf>` and background load (`search_history.rs:168-225`). `None` means memory-only for tests/benchmarks (`187-201`). It serializes dedicated `StoredVisit`/`StoredFile` types rather than runtime data (`63-77`), waits for load before writing (`298-305`), and uses one writer thread with queue draining so only the latest queued snapshot is written (`307-320`). Its JSON save uses a fixed `.json.tmp` plus `replace_file` (`143-154`). Folder views have the same writer pattern (`folder_views.rs:514-538`). These are per-process stores, not a generic interprocess database.

Settings instead attach a monotonically increasing change number to snapshots and hold a `parking_lot::Mutex<u64>` across `save_change`; an older snapshot is skipped (`settings.rs:1403-1414`). Its fixed temp name and lock also only establish same-process ordering (`1517-1523`).

**C. Thumbnail cache.** `ThumbCache::new(memory_budget, Option<(PathBuf, cap)>)` supports memory-only operation (`thumb_cache.rs:310-336`); the app shares one static instance across windows and disables disk in tests (`media.rs:59-65`). Disk entries:

- Version `ARKT1` (`thumb_cache.rs:29-30`), stable FNV-1a filename, full key stored and compared to detect hash collisions (`49-71,183-200`).
- Key contains path, modified timestamp, size, decoded pixel size (`36-63`). A read of malformed/wrong-key data is a miss.
- Write temp + rename, but **no `sync_all`**; cache data is rebuildable (`217-238`). Temp suffix is thread ID, without a PID, so this pattern alone does not demonstrate cross-process uniqueness.
- Disk cap is tracked and trimming scans/removes oldest files (`285-306`), distinct from the in-memory budget. App limits are 48 MiB compressed memory / 256 MiB disk (`media.rs:47-50`).
- Clear moves the cache directory aside with PID + timestamp, then manages leftovers (`thumb_cache.rs:257-282`). This is a naming precedent, not a directory-listing store.

**D. Recycle-bin cache.** `win_bin_usage.rs:488-524` loads remembered records before the first scan and saves via temp+rename; `546-591` encodes `ARKEBIN1`, the bin path, name, creation/length stamp, and record fields. The decoder verifies the embedded bin path, not just the filename. This is a small versioned binary record cache with a live revalidation boundary, but specific to recycle-bin `$I` records.

**E. Search index and checkpoints.** `Index::write_to` writes `ARKEIDX7` (`index.rs:162,2474-2485`), roots/options/build time/journal positions and aligned column arrays. `Layout::parse` validates lengths, checked arithmetic, magic and exact file length (`2997-3082`). `IndexService` chooses the newest compatible header, validates/memory-maps the chosen file, and falls back to the older candidate when damaged (`index_service.rs:1015-1068,2187-2211`). Saves alternate `index.bin`/`index.alt.bin` because a mapped file cannot be overwritten (`2174-2185`). Writes use a buffered temp + rename, intentionally without a data sync (`2214-2227`). Checkpoints use `ARKECKP1`, build identity and journal cursors; they are separately versioned and matched (`1325-1350,1365-1412`). These formats are not generic Entry snapshots.

#### 5. Persistent network search indexes already exist, but do not solve browsing-cache persistence

It would be inaccurate to say Arke has no persistent network cache of any kind:

- `GlobalSearch::start_net` derives the cache directory from its index path and creates `index-net-<stable hash>.bin` (`global_search.rs:749-803,1294-1317`). In the normal path this lives beside `%LOCALAPPDATA%\Arke\index.bin` (`paths.rs:68-71`; `global_search.rs:1545-1547`). Persistence is optional when no cache path is supplied.
- The name incorporates a mapped drive's UNC target, avoiding reuse after remapping a drive letter (`global_search.rs:773-780,1294-1306`). A test covers remapping and case folding (`1623-1633`). This is an important identity precedent.
- Network indexes can load cache-only while a NAS is not opened/reachable (`749-794`), have an item cap, and use background incremental walks. The actual `refresh_after` value is 24 hours (`790`); the nearby older comment mentions weekly, so code is the authoritative value here.
- Recursive subfolder search calls `indexed_tree` (`global_search.rs:141-151`), but `IndexService::items_under` refuses passive, not-current, or capped indexes (`index_service.rs:876-897`). It is not an unconditional stale-disk fast path.
- The search index only reconstructs **Hidden** among the original attribute bits, and has no creation timestamp in `IndexedItem::new` (`index.rs:594-626`). It cannot be assumed to preserve a complete browsing Entry. Its skipped folders and freshness rules also differ from an immediate-directory snapshot.

Consequently the network search cache is a real source of key/version/currentness patterns, **not** a drop-in persistent NetCache or proof that a fresh Explorer pane can already show cached directory contents.

#### 6. Process scope and concurrent writers

The resident is elected by owning `FILE_FLAG_FIRST_PIPE_INSTANCE` (`instance.rs:258-305`). That governs IPC residence, not ownership of files in `%LOCALAPPDATA%\Arke`.

`main.rs:566-621` permits standalone handling, including fallback when residency cannot be used; `634-646` distinguishes standalone and resident. The application cannot universally assume there is exactly one process using a profile. Existing storage code inspected above has process-local locks, fixed/per-thread temp names, and no cross-process lock around those writes. No general-purpose multi-process cache writer abstraction was found in these persistence modules.

Atomic destination replacement and ordering are separate concerns: a complete old/new file does not by itself prevent a slower/older writer from replacing a newer snapshot, nor collisions on a shared temp name. No simultaneous-process correctness tests for a persistent directory cache were found.

### Architectural constraints and smallest existing seams

These are compatibility boundaries exposed by the code, not a chosen design or implementation proposal:

1. **Optional storage injection**: process/app composition is `main.rs:710-720` / `Services`; the consumer boundary is each of the three `DirService::new` sites. A shared filesystem Arc alone does not share NetCache. Memory-only operation for tests/benchmarks has established precedents in `ThumbCache` and app stores.
2. **Storage representation**: any disk layer needs a stable data representation distinct from runtime collation/Arc/OnceLock state, a format identity, completeness/error handling, bounds, and a path identity that accounts for mapped targets. Present cache filter generations are not durable settings identities.
3. **I/O scheduling**: app paths are cheap string helpers, while disk reads/writes belong on workers. Reusing `replace_file` does not exempt a new disk reader from the no-I/O-on-UI contract.
4. **Correctness boundaries**: restart-loaded data and verified live data are different states; the existing index enforces that distinction. The user subsequently accepted explicitly labeled stale-first browsing; see the current PRD for the authoritative decision. Optional stale display is not authorization to replace authoritative filesystem reads for other callers.
5. **Writer ownership**: per-process serialization, unique temporary files across writers, and interprocess stale/new ordering are distinct requirements. Existing helpers cover only portions; there is no verified reusable complete multi-process solution here.
6. **Scope separation**: no code path shown requires a new always-on service, recursive index build, new database, or changes to Explorer rendering merely to locate a storage injection seam. Exact feature selection remains with the main agent and user.

### External References

None required or fetched. Findings are from current source; no generic database guidance is substituted for the actual cache implementations.

### Related Specs

- `CONTRIBUTING.md:42-65` — background filesystem work, isolated tests, centralized app storage paths.
- `.trellis/spec/arke-app/backend/settings-json.md:39-66` — defaults, forward-compatible enums, explicit migration contracts if a user setting is later chosen. This does not itself specify a listing cache format.
- `.trellis/spec/arke-app/backend/everything-search.md:48-56,109` — existing search backend/index separation, injected test backend, network NetIndex path.
- `.trellis/spec/arke-core/backend/database-guidelines.md:19-51` and `.trellis/spec/arke-app/backend/database-guidelines.md:19-51` — placeholders, not implemented database/storage policy.
- `.trellis/tasks/12-03-network-share-browsing/prd.md:12-13,19-21,25-29,37-41` — planning only, no measurements, freshness not agreed, no stale data presented as verified live.

## Caveats / Not Found

- No persistent immediate-listing format/store, generic multi-process cache abstraction, or cache-injection constructor currently found.
- NetCache ownership is verified to be per service/pane; the caller's phrase "in-process cache" should not be interpreted as process-wide sharing.
- Persistent network search indexes exist but are optional, lossy relative to browsing Entries, and subject to currentness gates.
- No disk contents, personal profile data, real network paths, credentials, or live cache files were inspected. Tests/benchmarks were not run; no new product code or configuration was written.
- Filtering/publication/refresh behavior beyond the small ownership/data-shape slice of `service.rs` is intentionally left to the main agent.
