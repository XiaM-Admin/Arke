# Technical Design: Prefer Everything for PC-wide Search

## 1. Architecture & Boundaries

We introduce a dedicated Everything integration module (`crates/app/src/everything.rs`) and wire it cleanly behind `GlobalSearch` (`crates/app/src/global_search.rs`) so `Explorer` (`explorer_scope.rs`) continues to consume a unified `GlobalSearch` abstraction (`enabled`, `backend status`, `search -> Task<Found>`, `observe`) with minimal coupling.

```text
Explorer (explorer_scope.rs / explorer_filters.rs / explorer_view.rs)
   │  Scope::Computer -> GlobalSearch::global(cx)
   ▼
GlobalSearch (crates/app/src/global_search.rs)
   ├─ Mode decision: EverythingActive vs BuiltinIndex vs Off
   ├─ Builtin path (unchanged): IndexService (+ arke-indexd) + NetIndex
   └─ Everything path:
        ├─ Backend trait (EverythingClient: RealWin32 in prod, FakeEverything in tests)
        ├─ Probe / Auto-start thread (SCM + CreateProcessW -startup + IPC DB wait)
        └─ Search thread:
             iq::Query -> translate_to_everything_query()
             -> Everything IPC2 WM_COPYDATA (EVERYTHING_IPC_COPYDATA_QUERY2W)
             -> filter (exclusions, skip dirs, show_hidden, iq::Query::accepts, PathMatcher per NameMatch)
             -> score + highlights (PathMatcher) + merge frecent_hits (arke_core::rank::frecent_hits/merge)
             -> optional NetIndex merge -> Found { exact, similar }
```

### Key Boundary Rules

1. **No blocking Win32 calls on UI thread**: `FindWindowW`, `OpenSCManagerW`, `OpenServiceW`, `QueryServiceConfigW`, `CreateProcessW`, `SendMessageTimeoutW`, and reply message loops all execute strictly on background worker threads spawned via `crate::explorer::spawn_thread`.
2. **Testable abstraction**: `EverythingClient` trait (matching `Fs` / `Shell` / `Registry` patterns across the repo) isolates Win32 IPC/SCM/process launch from query translation, exclusions, highlighting, ranking, fallback logic, and `GlobalSearch` / `Explorer` state transitions so all behaviors are unit- and GPUI-tested without requiring Everything on CI.
3. **Zero external binaries/DLLs**: Communicate with Everything directly via Windows `WM_COPYDATA` IPC2 (`Win32_System_DataExchange`, `Win32_UI_WindowsAndMessaging`) and SCM (`Win32_System_Services`).

---

## 2. Everything Detection, Auto-Start, and IPC Protocol (`crates/app/src/everything.rs`)

### 2.1 Instance & Service Discovery

Support both standard Everything 1.4 and Everything 1.5 / 1.5a side-by-side:

| Variant | IPC Window Class | Windows Service Name | Startup Args (if auto-launched) |
|---|---|---|---|
| Everything 1.4 / 1.5 unnamed | `EVERYTHING_TASKBAR_NOTIFICATION` | `Everything` | `-startup` |
| Everything 1.5 alpha named | `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)` | `Everything (1.5a)` | `-instance "1.5a" -startup` (unless `-instance` already present) |

**Probe order**:
1. **Live IPC check**: Check `FindWindowW` for `EVERYTHING_TASKBAR_NOTIFICATION` and `EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)`. If found, check `SendMessageTimeoutW(hwnd, EVERYTHING_WM_IPC, EVERYTHING_IPC_IS_DB_LOADED, 0, SMTO_ABORTIFHUNG, 500, ...)` to determine whether IPC is responsive and DB is loaded (`Ready` vs `LoadingDb`).
   - Also treat IPC as usable only if a probe query succeeds or DB is loaded/loading.
2. **SCM service check** (when no IPC window is found):
   - Open SCM (`SC_MANAGER_CONNECT`) and probe `Everything`, then `Everything (1.5a)` with `SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG`.
   - Read `QueryServiceConfigW` -> `lpBinaryPathName` -> parse executable path (reuse quote/argv0 extraction logic; verify exe exists on disk).
   - Read `QueryServiceStatusEx` (`SERVICE_RUNNING` vs stopped).
   - If a valid installed service is found: report `InstalledService { exe, instance, running }` so `GlobalSearch` knows Everything is installed on the machine.

**Priority when both variants are installed**: the first live IPC window in the order above (1.4 class, then 1.5a) answers queries. When no IPC is live, `launch_background` tries the installed services in the same order, at most one launch attempt per variant per cooldown window; the first variant that reaches IPC wins and the other is left alone.

### 2.2 Silent Background Auto-Start (Decision 2 — Option B)

When a search runs (or `GlobalSearch` prepares Everything) and IPC is not yet active while an Everything service is installed:
1. **Anti-loop guard**: Maintain an in-memory attempt state (`launch_attempted_at: Option<Instant>`, cooldown e.g. 60 seconds, or reset when IPC disappears after previously succeeding) so typing multiple characters or failing launch never spawns repeated processes.
2. **Non-elevated silent spawn**:
   - Build command line from the service executable path + `[-instance "<name>"] -startup`.
   - Call `CreateProcessW` with `CREATE_NO_WINDOW` / `STARTF_USESHOWWINDOW` (`SW_HIDE`) and working directory = exe parent directory. Never call `ShellExecuteW("runas")` (never trigger a UAC prompt).
   - If `CreateProcessW` fails (e.g., `ERROR_ELEVATION_REQUIRED` when the service is stopped and Everything requires admin, or missing exe), log `log::warn!`, mark launch as failed for the cooldown window, and transition cleanly to fallback (`Unavailable`).
3. **Wait for IPC & DB**:
   - Poll (checking cancellation) up to e.g. 5 seconds at short intervals (e.g. 50–100ms) for the IPC window (`FindWindowW`) to appear, updating `GlobalSearch` status (`Starting` -> `LoadingDb` -> `Ready`) via notification callback so UI displays progress and auto-fires the pending query once `Ready`.
   - If IPC does not appear within timeout, mark launch failed for the cooldown window and fall back to Arke's built-in flow.

### 2.3 `WM_COPYDATA` IPC2 Query Execution

- **Temporary message-only reply window**: On the query thread (or per-query worker), register/create a hidden `HWND_MESSAGE` window, call `ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None)` on it (harmless; same pattern as `es.exe`), and destroy it cleanly on drop (RAII guard). UIPI note: it blocks sends from lower to higher integrity, i.e. an **unelevated Arke cannot deliver `WM_COPYDATA` to an Everything client running elevated**; the reply direction (elevated → unelevated) is never blocked, so the filter call does not help that case. A window that exists but cannot be messaged (`SendMessageTimeoutW` fails or times out) is an IPC failure → `FailedCooldown` → fallback, nothing else. Only an Everything client running with the Everything service (the normal setup) is reachable.
- **Packet layout (`everything_ipc.h` IPC2)** — *must be cross-checked against official SDK definitions during implementation and unit-tested for byte alignment/parsing*:
  - Request: `EVERYTHING_IPC_QUERY2` header (`reply_hwnd: u32`, `reply_copydata_message: u32`, `search_flags: u32`, `offset: u32`, `max_results: u32`, `request_flags: u32`, `sort_type: u32`) followed immediately by UTF-16 NUL-terminated query string (`WCHAR`). Sent via `SendMessageTimeoutW(everything_hwnd, WM_COPYDATA, reply_hwnd, &cds, SMTO_ABORTIFHUNG, timeout, ...)` while pumping the reply window's message queue (`PeekMessageW` / `GetMessageW` / `MsgWaitForMultipleObjects` with cancel/timeout check).
  - `search_flags = 0` always (no match-case, no whole-word, no path matching): the IPC flags take precedence over what the user set in Everything's own Search menu, so Arke's results never change with those options. `reply_copydata_message` is a per-query counter, so a late reply to a cancelled query is dropped.
  - Request flags: `FULL_PATH_AND_NAME` (`0x0000_0004`) | `SIZE` (`0x0000_0010`) | `DATE_MODIFIED` (`0x0000_0040`).
  - Sort order: `EVERYTHING_IPC_SORT_DATE_MODIFIED_DESCENDING` (`14`) when the query has filters only (no name text, matching `crates/core/src/index_query.rs` "With filters but no name, results are listed newest first"), or `EVERYTHING_IPC_SORT_NAME_ASCENDING` / default relevance-friendly fetch with generous `max_results` (e.g. `2_500`, then filtered & reranked down to `MAX_COMPUTER_HITS = 1_000`).
  - Reply: Parse `EVERYTHING_IPC_LIST2` (`totitems`, `numitems`, `offset`, `request_flags`, `sort_type`), followed by `numitems` `EVERYTHING_IPC_ITEM2` (`flags`, `data_offset`), verifying every offset/slice against `cbData` bounds (no unchecked pointer dereferences). Convert `FILETIME` (100ns ticks since 1601-01-01, handling `u64::MAX` / `0` unknown timestamps) to `SystemTime`, `u64` size (0 for folders), and `is_dir` from `EVERYTHING_IPC_FOLDER` flag.

---

## 3. Query Translation, Filtering, Exclusions, and Ranking (`crates/app/src/everything_query.rs` or within `everything.rs`)

Because `iq::Query` and Everything syntax overlap heavily yet differ in subtle areas (`type:`, localized `dm:` keywords like `本周`, `size:1mb..10mb`, `SearchHistory`, Arke exclusions), we use a **two-stage pipeline** (translate + verify/rerank):

### 3.1 Query Translation (`iq::Query` + raw input -> Everything search string)

1. Strip `content:` via `iq::without_content`.
2. Parse `let parsed = iq::Query::parse(&cleaned, clock);`
3. Build Everything query terms:
   - **Kind (`file:` / `folder:`)**: emit `file:` or `folder:`.
   - **Extensions (`ext:` / `*.ext`)**: emit `ext:<e1>;<e2>;...`.
   - **Type filters (`type:`)**:
     - `TypeFilter::Folder` -> `folder:`
     - Other `TypeFilter` variants -> share/export extension list from `arke_core::filetype` (avoid duplicating extension lists! Extract a `TypeFilter::extensions()` or `FileKind::extensions()` helper in `crates/core/src/filetype.rs` / `index_query.rs` so `kind_for_extension` and Everything translation share one single source of truth!) and emit `ext:...` (joined with `<...>` or `;` across selected `TypeFilter`s).
   - **Size (`size:`)**: emit `size:<lo>..<hi>` (e.g. `size:0` for `(0, 0)`, `size:>=<lo>` if `hi == u64::MAX`, `size:<=<hi>` if `lo == 0`, else `size:<lo>..<hi>`).
   - **Modified date (`dm:`)**: `parsed.modified` is `[lo, hi)` in Unix seconds. Emit local ISO8601 bounds `dm:>=<YYYY-MM-DDThh:mm:ss> dm:<<YYYY-MM-DDThh:mm:ss>` (`hi` exclusive), computed from `lo`/`hi` + `Clock::utc_offset` — `dm:` is read in local time, and `civil_from_days` stays private (`everything_query::local_stamp` formats the dates). **Live check 2026-12-02 (Everything 1.4.1.1015): FILETIME-number bounds do not filter** — `dm:132539424000000000..133000000000000000` returned 0 items while the same range as ISO dates returned 22468 — so the earlier FILETIME plan is out. Localized words (`本周`, `昨天`, `這週`) resolve through Arke's own parser.
   - **Exclusions from Arke settings**:
     - Pass `!d:` (documented drive exclusion) or `!"<excluded_folder>\"` (quoted, trailing backslash) in the Everything query when non-empty (capped/safe count) as a pre-filter, and named build folders the same way (`!node_modules\`) when `search_skip_build_dirs` is on. Always enforce exclusion filtering in the Rust post-pass (guaranteed exact even with many exclusions or `subst` drives).
   - **Name / path text (`parsed.text`)**:
     - Split tokens respecting quotes; for each token:
       - Strip Arke's leading `'` (exact marker — Everything already matches substrings literally unless wildcard/path) and pass `^prefix` / `suffix$` / `!exclusion` cleanly (translating `^` -> `startwith:` or `*`? Note: Everything 1.4/1.5 supports `startwith:` / `endwith:` or `name:`/`path:`, whereas `'`/`^`/`$` in Everything 1.4 mean literal characters unless modifiers are used — so translate `'foo` -> `foo`, `^foo` -> `startwith:foo` or `foo*`, `foo$` -> `endwith:foo` or `*foo`; and for `dir\name` tokens containing `\`, keep `dir\name` in Everything which enables path matching automatically in Everything!).
       - Note for `show_hidden == false`: Everything indexes hidden/system files too; check file attributes (or post-filter / request `EVERYTHING_IPC_QUERY2_REQUEST_ATTRIBUTES` `0x0000_0100` so we can skip `FILE_ATTRIBUTE_HIDDEN` without extra disk `stat` calls when `!show_hidden`!). **That avoids touching disk at all!** Let's include `ATTRIBUTES` (`0x0000_0100`) in `request_flags`!

### 3.2 Post-Filtering, Highlights, and Ranking

1. **Path & attribute filtering** (all on the returned path and attributes, no disk access):
   - Drop items in `search_skipped_drives` or `search_excluded` (using `same_path` / `is_within`).
   - Drop items with any path component where `arke_core::index::is_skipped_dir` (`index.rs:77`) holds (`$RECYCLE.BIN`, `System Volume Information`, `$Windows.~BT`, ...): Arke's index never enters those, Everything does.
   - If `search_skip_build_dirs` is true, also drop items with a component where `arke_core::index::is_named_build_dir` (`index.rs:141`) holds (`node_modules`, `.git`, ... by name alone). The sibling-dependent part of `is_build_dir` (`target` next to `Cargo.toml`, `index.rs:127`) is not reproduced: it would mean listing a parent directory per hit; document that difference instead.
   - Filter hidden items when `!show_hidden` using the returned attributes (and dot-prefix rule if matching `IndexService`).
   - Verify `parsed.accepts(name, is_dir, size, modified_secs)` when `parsed.has_filters()`.
   - FILETIME → `SystemTime` through `arke_core::time::system_time_from_filetime` (`time.rs:48`, already `pub`, already handles unknown timestamps); size 0 and `modified = None` for folders.
2. **Name match: filter, highlights & score**:
   - `PathMatcher` (`arke_core::index`, `pub(crate)` at `index.rs:406` → expose it or add `pub fn match_hit(query, names, path) -> Option<(u32, Vec<Range<usize>>)>`) is built once per pass from the parsed query with `names = NameMatch::Exact` (and `Similar` for the similar pass) and applied to **every** returned item: `None` drops the item, `Some((score, highlights))` keeps it. Everything's own matching only narrows the candidate set; Arke's matcher decides what "as typed", `'`, `^`/`$`, `!` and `folder\name` mean, so the exact/similar split and the highlights are identical to the built-in index.
   - `IndexHit::new` is `pub(crate)` (`index.rs:385`) and `score` is private: expose a public constructor (`pub const fn new` or `from_parts`) in `arke-core`, otherwise `arke-app` cannot build hits for `rank::merge` / `Found`.
3. **Frecency & Reranking**:
   - `IndexService::frecent_hits` isn't available (no service in this mode); use the public free function `arke_core::rank::frecent_hits(snapshot, &parsed, show_hidden, FRECENT_MAX, covers, stat)` (`rank.rs:231`) with the `SearchHistory` snapshot, `covers` = the exclusion rules from step 1 and `stat` = the injected `Fs`. Then `arke_core::rank::merge(hits, extra, &parsed, &signals, limit)`.
   - Also merge `NetIndex` hits (if `settings.global_search` is true and network shares are configured), deduplicated case-insensitively by path.
4. **Similar results (`SimilarRow`)**:
   - For Everything exact queries (`!similar`), return `Found { exact, similar: None }`.
   - When `similar` is requested or `exact` is empty and `iq::has_similar(&parsed.text)`:
     - Check `frecent_hits` with `NameMatch::Similar` and/or broad Everything wildcard query (e.g. `a*b*c` for short ASCII or subsequence fallback) if appropriate, or keep `similar` powered by `frecent_hits` + Everything wildcard expansion (`foo` -> `*f*o*o*` filtered through `PathMatcher` `NameMatch::Similar`) so fuzzy fallback (`rprt` -> `report`) also works with Everything! (Cap wildcard length >= 3 chars to avoid overly broad Everything queries, e.g. only when `iq::has_similar` holds).

---

## 4. `GlobalSearch`, `Explorer`, and `Settings` State Machine

### 4.1 `GlobalSearch` State (`crates/app/src/global_search.rs`)

Track Everything state explicitly alongside `IndexService`:
- `use_everything: bool` (synced from `settings.search_use_everything`).
- `everything: EverythingState`:
  - `Unavailable` (neither IPC nor installed service)
  - `InstalledOffline` (service installed, not yet started; will auto-start when searched or initialized)
  - `Starting` (background `-startup` launched, waiting for IPC)
  - `LoadingDb` (IPC window exists, `IS_DB_LOADED == 0`)
  - `Ready` (IPC active and DB loaded)
  - `FailedCooldown` (launch/IPC failed; falls back to Arke built-in logic until cooldown expires or manual retry)
- **Active backend rule**:
  - `using_everything(&self) -> bool`: `self.use_everything && matches!(self.everything, InstalledOffline | Starting | LoadingDb | Ready)` (in `LocalDrives` mode only; `Roots::Fixed` test setups keep `IndexService` unless injected with a fake `EverythingClient`!).
  - When `using_everything()` is `true`:
    - `GlobalSearch::enabled(&self)` returns `true` (Decision 1: bypasses `尚未开启整台电脑搜索` even if `settings.global_search == false`).
    - `GlobalSearch::sync` does **not** start `self.service` (`IndexService`), and clears any existing `self.service` if switching into Everything mode. Accepted consequence (PRD R1 / Out of Scope): `GlobalSearch::local_service(cx)` is `None` while Everything is active, so folder sizes (`explorer_sizes.rs:517`) and the Properties dialog (`properties.rs:450`) fall back to walking; `self.status` stays `IndexStatus::default()` (`count: None`), which the `index_incomplete` rule in §4.2 accounts for.
    - Re-query on readiness: `watch_global` (`explorer_scope.rs:604-621`) today re-runs `run_global` only when `total_count()` changes, and `total_count()` never changes without a local index, so `Starting → LoadingDb → Ready` would never re-query. Decision: add `pub(crate) fn everything_state(&self) -> EverythingState` plus a `state_revision: u32` bumped on every transition; the observer stores what the last `run_global` saw (`global_count` gets a sibling `global_everything_state`) and re-runs `run_global` when `total_count()` **or** `everything_state()` differs. `run_global` stays the single entry point.
  - When `using_everything()` becomes `false` (Everything disabled in settings, not installed, or launch failed):
    - Falls back seamlessly to `settings.global_search` + `IndexService` (if `settings.global_search == true`, starts `self.service`; if `false`, `enabled()` returns `false` and `computer_off_state` appears).

### 4.2 `Explorer` & `Settings` UI Changes

- **`crates/app/src/explorer_scope.rs`**:
  - `computer_placeholder`:
    - If `GlobalSearch::everything_busy(cx)` (`Starting` or `LoadingDb`) and no results yet (and query non-empty): show `empty_state` with Everything status (`正在启动 Everything…` / `正在加载 Everything 索引…`).
    - `index_incomplete(cx)` (`explorer_scope.rs:1169`) is `enabled() && status.count.is_none()`; with Everything active `status.count` stays `None` forever, so unchanged it would be `true` always: every empty result would show the "still indexing" state, `computer_info` would always append `scope.results_incomplete`, and `index_status_text` would read "indexing 0 items". Target: `index_incomplete` is `true` only while Everything is `Starting`/`LoadingDb` (plus the existing built-in rule) and `false` once `Ready`, so an empty result reads as "no matches" and `results_incomplete` is not claimed. `shows_building_state` then follows without further changes; `computer_placeholder` shows the Everything status (`正在启动 Everything…` / `正在加载 Everything 索引…`) in that window.
    - `index_status_text(cx)`: when Everything is the active backend, return Everything status (`search.everything_ready`, `search.everything_starting`, `search.everything_loading`, `search.everything_standby`, plus optional network items summary if `NetIndex` has items).
    - `index_controls(cursor, cx)`: return empty `Vec` when Everything is active (do not show `arke-indexd` bolt or Arke local index rebuild icon).
- **`crates/app/src/workspace_settings.rs`**:
  - In `search_page`:
    - Add a card right below the `global_search` card inside the always-active `main` group: `settings.search_use_everything` ("优先使用 Everything 搜索整台电脑" + description explaining Everything usage & fallback).
    - Let `active = on || using_everything;`
    - `search_skip_build_dirs` is honored in the Everything post-pass (§3.2), so it stays interactive: `needs(active, skip_build_card)`. Only the `arke-indexd` service card is specific to the built-in index: `needs(on && !using_everything, service_card)` (not shown while Everything is active). `ranking` (`search_history`) and `scope` (`search_skipped_drives`, `search_excluded`) use `needs(active, ...)`; `network` stays `needs(on, network)` since `NetIndex` belongs to `global_search`.
- **`crates/app/src/global_search.rs` (`local_search_state`)**:
  - Change the signature to `local_search_state(st, path, pc_search_on: bool)`: `None` when `!pc_search_on` or a network path, otherwise the exclusion state as today (the `st.global_search` check inside moves out). The caller (`explorer_menu.rs:1727`, which has `cx`) passes `GlobalSearch::global(cx).is_some_and(|g| g.read(cx).enabled())`, the same predicate as `Explorer::computer_enabled`, so the item shows with either backend and stays hidden when Everything isn't installed and `global_search` is off. Gating on settings alone (`st.search_use_everything`) would show "Exclude from this PC search" on every PC without Everything, since the toggle defaults to on. Tests pass the flag explicitly.
- **`crates/app/src/settings.rs`**:
  - Add `pub(crate) search_use_everything: bool` next to `global_search` (`settings.rs:596`) and `search_use_everything: true` in `impl Default for Settings` (`settings.rs:840`, same as `search_history: true` at `:864`). No field attribute is needed: `Settings` already has struct-level `#[serde(default)]` (`settings.rs:560`), so a `settings.json` written before this field existed deserializes with `true`. There is no `default_true` helper in this file. Per `.trellis/spec/arke-app/backend/settings-json.md` this is the "Base" case (brand-new bool): round-trip and missing-key tests, no migration.

---

## 5. Compatibility, Lint, and Safety Considerations

- **No `std::sync::Mutex` / `RwLock` / `Condvar`**: Use `parking_lot` / atomics / `flume`.
- **Workspace lints (`Cargo.toml`)**:
  - `unsafe_op_in_unsafe_fn = "deny"`, `missing_safety_doc = "deny"`, `undocumented_unsafe_blocks = "deny"`: every Win32 IPC/SCM/process call must be in `unsafe` block with `// SAFETY:` comments, bounded slice reads for `WM_COPYDATA` reply buffers, and RAII `Drop` wrappers for `HWND`, `SC_HANDLE`, and `HANDLE`.
  - `missing_docs = "warn"`, `unwrap_used = "warn"`, `expect_used = "warn"`, `redundant_clone = "warn"`, `clone_on_ref_ptr = "warn"`: no `.unwrap()`/`.expect()` in production code; use `Arc::clone(&x)`.
- **No hardcoded CJK strings**: All UI text in `crates/app/locales/app.yml` (all 7 languages).
- **Zero-cost on non-Everything PCs**: Quick `FindWindowW` + SCM `OpenServiceW` check on background thread takes < 1ms and does not spawn anything or touch disk if Everything isn't installed.
