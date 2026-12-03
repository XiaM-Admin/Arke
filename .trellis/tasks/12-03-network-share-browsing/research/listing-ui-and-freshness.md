# Directory Listing UI and Freshness Evidence

## Scope and Status

Read-only investigation for the planning task. The user reports at least five seconds for 7,000+ immediate entries over a UNC share. No benchmark against that share has been run; the exact runtime bottleneck is not proven. The separate Windows-adapter/storage investigation owns enumeration API internals and storage integration candidates.

## Confirmed Data Flow

1. `crates/app/src/explorer.rs:1738-1805`: `go_to` wakes an applicable global network search index, requests `DirService::navigate`, and records pending navigation. A delayed loading indicator is cancelled when the first snapshot commits navigation.
2. `crates/core/src/service.rs:200-213,237-277`: each new `DirService` starts with its own memory `NetCache`; each navigation increments a generation and spawns independent background listing work. A hung older network call does not serialize later navigation behind it.
3. `crates/core/src/service.rs:139-184`: the memory cache retains up to 32 directory keys, admits listings of at most 50,000 visible entries, and requires the same hidden-entry setting and hiding-rule version. Keys lower-case the request path and trim trailing backslashes. Eviction follows insertion/refresh order, not a get-updated LRU.
4. `crates/core/src/service.rs:400-452,480-513`: cached entries are sent as `cached: true, complete: false` before reconnect/enumeration; cached order is adjusted to the requested sort if necessary. Network probe and watch registration are background operations. Network folders ARE watched when `opts.watch` is set; only the server-level share list disables watches. Do not repeat the inaccurate preliminary search summary saying SMB folders have no watcher.
5. `crates/core/src/service.rs:521-556`: without a cache hit, elapsed time is checked after each visible entry and partial snapshots are sent at a nominal 200 ms interval. Each snapshot clones and sorts all entries accumulated so far. The 512-entry modulus is a cancellation check, NOT a snapshot batch size. A blocked initial `read_dir` or iterator `next` cannot publish a snapshot while blocked.
6. `crates/core/src/service.rs:532-586`: cache hits deliberately suppress partial fresh snapshots to prevent a full cached list shrinking and growing again. The final sorted live snapshot replaces the cache view. Existing enumeration timing includes intermediate snapshot preparation/sorting/publication; the final `sort` timing alone does not isolate all sorting cost.
7. `crates/app/src/explorer.rs:2407-2485,2716-2777`: the first accepted snapshot, even cached or incomplete, commits navigation and updates the model. Only matching generations are accepted. Completion records timing and drops nonexistent selections; all snapshots trigger sort/filter/cursor maintenance.
8. `crates/core/src/model.rs:81-137`: watch deltas queue while a snapshot is incomplete, then apply after the final snapshot. Persistence must not label cached data complete or bypass this invariant.

## Current Freshness and Search UX

- `crates/app/src/explorer_view.rs:935-966` already distinguishes cached-refreshing and cached-offline listings in the information bar.
- `crates/app/locales/app.yml:7814-7829` already provides all seven locale variants for those states, including Chinese text meaning "showing previous contents, updating" and "showing previous contents, server unreachable".
- `crates/app/src/explorer.rs:2626-2669` retains a displayed model on listing failure and offers retry/login as appropriate.
- `crates/app/src/explorer.rs:2968-3030` filters the current model, including incomplete/cached snapshots, without requiring a complete listing; larger filters run on the background executor with version checks. Content queries use a separate content-reading path.
- `crates/app/src/explorer.rs:3168-3199` routes subfolder search through a separate search walk; it is not equivalent to filtering the current folder. Improving listing-cache availability is not a promise to accelerate all recursive/content search.
- `crates/core/src/service.rs:636-739` arms a focus/request-driven network recheck up to 10,000 visible entries, with no periodic polling; rechecks publish differences. The memory cache is updated in `remember_network` after full listing, not by the shown recheck delta publication. A durable cache needs a clear freshness contract rather than being treated as live truth.

## Secondary Work and Measurements

- `crates/app/src/tests.rs:6228-6263` covers default suppression of network thumbnails/system icons and their opt-in setting. Do not assume thumbnails explain the user's wait without checking the actual setting and runtime evidence.
- `crates/app/src/global_search.rs:749-803,835-863` can wake an index for a configured network location when a directory opens. This is separate from the browsing cache and can introduce concurrent network work. In the implementation the index refresh interval is 24 hours, despite an older comment saying weekly. This is an investigation candidate, not a measured cause.
- `crates/app/src/bench.rs:1-10,79-99` has startup/scroll benchmarks. Startup waits for a fully listed directory, so a durable-cache improvement requires a separately observed first-useful-cache-display metric; existing full-list timing alone cannot demonstrate it.
- `crates/core/src/service.rs:1050-1095` tests memory-cache-first behavior, including server hang/offline. `:1097-1139` tests explicit recheck/no polling. `:1141` onward tests slow partial snapshots. These are useful baseline contracts for later regression work.

## Planning Implications

- Do not propose "add streaming" as if it were absent. Inspect Windows enumeration costs and measure cold enumeration separately from warm/restart display.
- A durable directory snapshot could reuse existing cached/incomplete event and information-bar behavior, but the user must decide whether previous contents may be visible while refreshed after restart.
- A directory snapshot is browsing metadata, not file contents and not an authority for filesystem operation success or access permissions. Persistence lifetime, access-denied handling, mapped-drive identity, failure completeness, and atomic publication need design attention after the freshness decision.
- Subsequent user decisions: stale-first restart display is accepted; "find" means numeric type-to-select in the focused file list, not search-box filtering or recursive/content search. See the current PRD and `type-to-select-during-loading.md`. No implementation approval has been given.
