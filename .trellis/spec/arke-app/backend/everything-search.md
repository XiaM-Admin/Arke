# Everything as the Whole-PC Search Backend

How `Scope::Computer` search uses voidtools Everything over its native Win32 IPC2 protocol
(`crates/app/src/everything.rs`, `crates/app/src/everything_query.rs`,
`crates/app/src/global_search.rs`), and the contracts a change must keep.

---

## Scenario: Everything answers "This PC"

### 1. Scope / Trigger

- Trigger: any change to whole-PC search backends, the Everything IPC client, the
  `GlobalSearch` state machine, or the settings that feed them.
- Non-goals: no third-party DLLs, no `es.exe` child process, no HTTP; only the documented
  `WM_COPYDATA` IPC2 and the Windows service database. `content:` stays unsupported on this
  path (`iq::without_content` drops it before translation).

### 2. Signatures

```rust
// everything.rs — one trait, two implementations (WinEverything, fake::FakeEverything)
pub(crate) trait Backend: Send + Sync {
    fn probe(&self) -> Probe;                                              // quick, never starts anything
    fn launch(&self, variant: EverythingVariant) -> Result<(), LaunchError>;
    fn query(&self, request: &QueryRequest) -> Result<Vec<EverythingItem>, QueryError>;
}

// everything_query.rs — the pure pipeline GlobalSearch::search runs on a worker thread
pub(crate) fn search(
    backend: &dyn Backend, live: LiveIpc, query: &str, limit: usize, similar: bool,
    rules: &Rules, history: Option<&FrecencySnapshot>, signals: &RankSignals,
    fs: &dyn Fs, clock: Clock, cancel: &AtomicBool,
) -> Option<SearchFound>;   // None = cancelled OR backend failed (never blocks the fallback)

// global_search.rs — state exposed to the UI
impl GlobalSearch {
    pub(crate) fn enabled(&self) -> bool;            // builtin_on || using_everything()
    pub(crate) fn using_everything(&self) -> bool;   // settings && allowed && state active
    pub(crate) fn everything_state(&self) -> EverythingState;
    pub(crate) fn everything_revision(&self) -> u32; // bumped on every state transition
}
```

- `EverythingState`: `Unavailable | InstalledOffline | Starting | LoadingDb | Ready |
  FailedCooldown`. `using_everything()` is true for `InstalledOffline..=Ready` only — never
  `Unavailable`/`FailedCooldown`, which fall back to the built-in index or the off state.
- Settings: `search_use_everything: bool` (default `true`) prefers Everything; it bypasses the
  `global_search` switch for `Scope::Computer` (Everything has its own index). With it off, the
  old `global_search` + `IndexService` behavior is untouched.
- While `using_everything()`, the built-in whole-PC `IndexService` is dropped
  (`sync_service`/`builtin_wanted`) — Arke must not walk the drives again. `local_service()`
  is then `None`; folder sizes/Properties disk-walk fallback is accepted.
- Tests inject a backend: `GlobalSearch::init_with_backend(fs, shell, roots, cache, Arc<dyn
  Backend>, cx)` (`#[cfg(test)]`) with `fake::FakeEverything`; call
  `cx.executor().allow_parking()` because the fake answers from real threads.

### 3. Contracts

IPC2 wire (all `#pragma pack(1)`; decoded with bounds-checked little-endian reads, no unsafe):

| Piece | Value |
|---|---|
| Probe | `SendMessageTimeoutW(window, WM_USER=0x0400, wParam=401 /*IS_DB_LOADED*/, …)`; non-zero return = live client; reply value 0 = database loading |
| Query send | `WM_COPYDATA` to the client window, `dwData = 18 /*QUERY2W*/` |
| QUERY2 header | 7 × `u32` = 28 B: `reply_hwnd, reply_copydata_message, search_flags=0, offset=0, max_results, request_flags, sort`; then UTF-16 NUL search text |
| `request_flags` | `FULL_PATH_AND_NAME(0x4) | SIZE(0x10) | DATE_MODIFIED(0x40) | ATTRIBUTES(0x100)` |
| LIST2 reply | 5 × `u32`: `totitems, numitems, offset, request_flags, sort`; then `numitems` × `(flags, data_offset)`; payloads in request-flag bit order |
| Item flags | `EVERYTHING_IPC_FOLDER = 0x1`; hidden attribute `0x2` inside the attributes field |
| Dates | `FILETIME` u64 (100 ns since 1601); `0`/`u64::MAX` = unknown → `modified: None` |
| Variants | V14: window class `EVERYTHING_TASKBAR_NOTIFICATION`, service `Everything`; V15a: `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)`, service `Everything (1.5a)` — probe V14 first |
| Sorts | `NAME_ASCENDING = 1`, `DATE_MODIFIED_DESCENDING = 14` (filters-only queries use 14) |

Lifecycle contracts:

- **Reply delivery**: Everything answers with `WM_COPYDATA(reply_copydata_message)` to the
  caller's message-only reply window, on the caller's thread. The reply is only handed to the
  window procedure while that thread **pumps its queue** (`PeekMessageW` + `DispatchMessageW` +
  `MsgWaitForMultipleObjects` loop). A plain sleep/poll never sees it. Timeout
  `QUERY_TIMEOUT_MS = 5000`; probe timeout `PROBE_TIMEOUT_MS = 500`.
- **Launch**: parse the exe from the service's `lpBinaryPathName`, run
  `CreateProcessW(<exe> [-instance "1.5a"] -startup, SW_HIDE | CREATE_NO_WINDOW)` — silent,
  no GUI, no UAC. `ERROR_ELEVATION_REQUIRED (740)` is reported, never worked around.
  `LAUNCH_COOLDOWN = 60 s` per variant; on failure the next variant is tried (V14 → V15a),
  each at most once per cooldown; `QueryFailed` resets the tracker and enters
  `FailedCooldown` (manual retry allowed after cooldown).
- **Readiness**: `InstalledOffline` starts on the first search (`TryStart`); `Starting` polls
  the IPC window every 100 ms up to 5 s; `LoadingDb` polls `IS_DB_LOADED` every 200 ms up to
  30 s, then leaves the answer to the next query. Every transition bumps `everything_revision`;
  `Explorer::watch_global` re-runs the pending query when `total_count()` **or**
  `everything_revision()` differs from what the last `run_global` saw.
- **UIPI**: an unelevated Arke cannot message an elevated Everything. The failed send is an
  `IpcFailed` (PRD R2: never work around it) and ends in `FailedCooldown`.
- **Query translation** (`translate`/`search_text` in `everything_query.rs`): Arke syntax is
  translated, never the other way; quoted unknown `xxx:` tokens survive as literals; types and
  extensions collapse into one deduped `ext:` term; `^foo`/`foo$` → `startwith:`/`endwith:`.
  Exclusions go out as `!"<path>\"` pre-filters **and** are re-enforced in the Rust post-pass
  (authoritative: skipped drives, excluded folders, `is_skipped_dir`, `is_named_build_dir`
  when `search_skip_build_dirs`, hidden unless shown).
- **`dm:` dates (gotcha)**: Everything 1.4 does **not** filter with FILETIME-number bounds —
  live check 2026-12-02 on 1.4.1.1015: `dm:132539424000000000..133000000000000000` → 0 items,
  `dm:2021-01-01..2022-06-18` → 22468. Emit local ISO `dm:>=YYYY-MM-DDThh:mm:ss
  dm:<YYYY-MM-DDThh:mm:ss` computed from `parsed.modified` `[lo, hi)` + `Clock::utc_offset`
  (`everything_query::local_stamp`). `hi` stays exclusive via `dm:<`.
- **Ranking & caps**: Everything returns candidates unsorted (name or date order); the Rust
  side maps them through `IndexHit::new`, `PathMatcher` (same exact/similar semantics as the
  index), adds frecent visits, and re-ranks via `rank::merge`. Caps: `MAX_RESULTS = 2500`
  (asked of Everything) and `MAX_COMPUTER_HITS = 1000` (listed; the bar then says "top hits").
  Network shares merge through the same `NetIndex` path, deduplicated case-insensitively.
- **UI**: status text `search.everything_ready/starting/loading/standby`; `index_controls`
  empty while Everything answers; Settings › Search keeps skip-build/ranking/scope active via
  `active = global_search || using_everything`, and dims the `arke-indexd` service card with
  `needs(global_search && !using_everything, …)`.

### 4. Validation & Error Matrix

| Condition | Result |
|---|---|
| No IPC window, no service | `Unavailable` → built-in fallback or "PC search is off" (per `global_search`) |
| Service installed, client not running | `InstalledOffline` → first search launches it once (`Starting`) |
| Launch needs elevation (740) | `LaunchError::ElevationRequired` → try other variant → `FailedCooldown` |
| Launch spawn error | `LaunchError::Spawn(code)` → same fallback chain |
| IPC window exists, DB loading | `LoadingDb`; searches wait (placeholder shows loading) and auto-retry on `Ready` |
| `SendMessageTimeoutW` fails (UIPI/gone) | `QueryError::IpcFailed` (timeout code only → `Timeout`) → `FailedCooldown` |
| Reply ignores/corrupts the layout | `QueryError::Decode` (bounds-checked; never panics) |
| Query cancelled or backend failed | `search(...) == None`; cancel is checked before and after the IPC call |
| `content:foo` typed | `content:` stripped for the Everything query; result area keeps the existing note |
| Everything turns off / setting off | `Unavailable`, revision bump, Explorer drops its results and falls back |

### 5. Good/Base/Bad Cases

- Good: Everything Ready on a stock PC — `global_search` off, Everything on: "This PC"
  searches answer without the "turn on PC search" gate, no walk, no service, results filtered
  and ranked like the built-in index.
- Base: Everything absent — everything behaves exactly as before the feature
  (`Unavailable`, built-in index honors `global_search`).
- Bad: bundling `Everything64.dll`/`es.exe`, lifting UAC, polling without pumping the reply
  queue, or trusting Everything's matching as the final filter.

### 6. Tests Required

Unit (`everything.rs`): `query_packet_follows_the_sdk_layout`,
`a_reply_is_picked_up_while_the_queue_runs` (pump), all `rejects_*` decode cases,
`launch_command_starts_a_hidden_client`, `launch_tracker_allows_one_attempt_per_window`,
`send_error` mappings in `errors_explain_themselves`, `the_real_backend_answers_without_starting_anything`
(hardware-optional smoke).

Unit (`everything_query.rs`): `translate_emits_modified_times_as_local_dates` (incl. exclusive
`hi`), `translate_keeps_arke_name_semantics`, `post_filter_*` (skipped/excluded/build/hidden),
`search_*` (limit, cancel, empty query, fallback).

GPUI, fake backend (never the real IPC): `global_search::tests::everything_*` (state machine)
and `tests_everything.rs` (`everything_answers_whole_pc_search_without_the_index_setting`,
`a_search_starts_everything_once_and_its_results_follow`, the loading→ready test,
`only_the_items_arke_would_list_come_from_everything`,
`the_bar_names_everything_and_offers_no_index_controls`,
`turning_the_setting_off_stops_asking_everything`, `everything_makes_search_settings_usable_without_the_switch`).
Assertion points: results' paths, caller-visible status text, `fake.launched()`/`fake.queries()`
counts, `using_everything()`/revision transitions.

### 7. Wrong vs Correct

#### Wrong — FILETIME-number `dm:` bounds

```rust
// Everything 1.4 silently filters everything out; the query returns 0 items.
terms.push(format!("dm:>={lo_ticks} dm:<{hi_ticks}"));
```

#### Correct — local ISO bounds from the parsed range

```rust
if let Some(stamp) = local_stamp(lo, utc_offset) { terms.push(format!("dm:>={stamp}")); }
if let Some(stamp) = local_stamp(hi, utc_offset) { terms.push(format!("dm:<{stamp}")); }
```

#### Wrong — waiting for the reply by sleeping on a shared slot

```rust
loop { if let Some(data) = reply.take() { return data; } std::thread::sleep(10ms); }
// The window procedure never runs: cross-thread sends need the queue pumped.
```

#### Correct — pump this thread's queue while waiting, bounded by the deadline

```rust
let queued = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool();
if queued { unsafe { DispatchMessageW(&message) }; }
if !queued { unsafe { MsgWaitForMultipleObjects(None, false, millis, QS_ALLINPUT) }; }
```
